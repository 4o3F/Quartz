use crate::ipc::{outbox::QueueFrameError, selfreg::PendingCall, session::Action};
use quartz_protocol::{ErrorKind, ProtocolError, RequestId, Response};
use serde::Serialize;
use std::io;
use tokio::sync::oneshot;

pub(super) enum PendingReply<'connection> {
    BrowserHosts(crate::core::browser_hosts::BrowserHostsStatusFuture<'connection>),
    Icon(oneshot::Receiver<quartz_schema::app_icon::AppIconResponse>),
    Selfreg(PendingCall),
    Read(oneshot::Receiver<Result<quartz_data::query::read::ReadResponse, ProtocolError>>),
    Write(oneshot::Receiver<Result<crate::persistence::dispatch::WriteResponse, ProtocolError>>),
    Query(oneshot::Receiver<Result<quartz_data::query::QueryResponse, ProtocolError>>),
    Rules(crate::persistence::query_dispatch::RuleReadReply),
    Subscribe(oneshot::Receiver<Result<(), QueueFrameError>>),
    Unsubscribe(oneshot::Receiver<()>),
}

impl PendingReply<'_> {
    pub(super) async fn receive(self, id: RequestId) -> io::Result<Option<Response>> {
        let response = match self {
            Self::BrowserHosts(received) => Some(match received.await {
                Ok(response) => Action::respond::<
                    quartz_schema::browser_hosts::BrowserHostsStatusRequest,
                >(id, response),
                Err(error) => {
                    tracing::error!(%error, "could not handle browser_hosts.status request");
                    Action::error_response(Some(id), ProtocolError::new(ErrorKind::Internal))
                }
            }),
            Self::Icon(received) => {
                Some(Action::respond::<quartz_schema::app_icon::AppIconRequest>(
                    id,
                    received
                        .await
                        .unwrap_or(quartz_schema::app_icon::AppIconResponse { png: None }),
                ))
            }
            Self::Selfreg(call) => Some(call.receive(id).await),
            Self::Read(received) => Some(receive_response(id, received).await),
            Self::Write(received) => Some(receive_response(id, received).await),
            Self::Query(received) => Some(receive_response(id, received).await),
            Self::Rules(received) => Some(result_response(id, received.receive().await)),
            Self::Subscribe(received) => {
                received
                    .await
                    .map_err(io::Error::other)?
                    .map_err(io::Error::other)?;
                None
            }
            Self::Unsubscribe(received) => {
                received.await.map_err(io::Error::other)?;
                Some(Action::respond::<quartz_schema::topic::Unsubscribe>(
                    id,
                    quartz_schema::topic::SubscribeResponse {},
                ))
            }
        };
        Ok(response)
    }
}

async fn receive_response<T: Serialize>(
    id: RequestId,
    received: oneshot::Receiver<Result<T, ProtocolError>>,
) -> Response {
    let result = received
        .await
        .unwrap_or_else(|_| Err(ProtocolError::new(ErrorKind::Internal)));
    result_response(id, result)
}

fn result_response(id: RequestId, result: Result<impl Serialize, ProtocolError>) -> Response {
    match result {
        Ok(body) => Action::success_response(id, body),
        Err(error) => Action::error_response(Some(id), error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::query_dispatch::{QueryChannel, QueryCommand, QueryWork};
    use quartz_protocol::{Envelope, RequestId};

    async fn assert_wire(reply: PendingReply<'_>, expected: &[u8]) {
        let response = reply
            .receive(RequestId(7))
            .await
            .expect("receive reply")
            .expect("response");
        // Body object key order follows serde_json's `preserve_order` feature, which
        // workspace feature unification may toggle; compare the decoded JSON instead.
        let actual =
            quartz_protocol::encode_json(&Envelope::Response(response)).expect("response bytes");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&actual).expect("actual json"),
            serde_json::from_slice::<serde_json::Value>(expected).expect("expected json"),
        );
    }

    fn rule_reply(
        result: Option<Result<quartz_data::rules::read::ReadInputs, ProtocolError>>,
    ) -> PendingReply<'static> {
        let channel = QueryChannel::new();
        let received = channel
            .port
            .submit_rule_read(quartz_data::rules::read::ReadRequest::Export(
                quartz_schema::rules::RulesTextExportRequest {
                    key: "user.test".into(),
                },
            ))
            .expect("admit rule read");
        let QueryCommand::Run(QueryWork::RuleInputs { reply }) =
            channel.receiver.try_recv().expect("rule command")
        else {
            panic!("rule inputs command");
        };
        if let Some(result) = result {
            reply.send(result).expect("rule result");
        }
        PendingReply::Rules(received)
    }

    #[tokio::test]
    async fn typed_channel_successes_preserve_wire_bytes() {
        let (send, received) = oneshot::channel();
        send.send(Ok(quartz_data::query::read::ReadResponse::Categories(
            quartz_schema::categories::CategoriesListResponse {
                entities: Vec::new(),
                versions: quartz_schema::query::QueryVersions("v1".into()),
                truncated: false,
            },
        )))
        .expect("read result");
        assert_wire(
            PendingReply::Read(received),
            br#"{"t":"res","id":7,"ok":true,"body":{"entities":[],"truncated":false,"versions":"v1"}}"#,
        )
        .await;

        let (send, received) = oneshot::channel();
        send.send(Ok(crate::persistence::dispatch::WriteResponse::Accepted(
            quartz_schema::status::AcceptedBody,
        )))
        .expect("write result");
        assert_wire(
            PendingReply::Write(received),
            br#"{"t":"res","id":7,"ok":true,"body":{"accepted":true}}"#,
        )
        .await;

        let (send, received) = oneshot::channel();
        send.send(Ok(quartz_data::query::QueryResponse::PendingAway(
            quartz_schema::query::QueryPendingAwayResponse {
                ranges: Vec::new(),
                versions: quartz_schema::query::QueryVersions("v1".into()),
                truncated: false,
            },
        )))
        .expect("query result");
        assert_wire(
            PendingReply::Query(received),
            br#"{"t":"res","id":7,"ok":true,"body":{"ranges":[],"truncated":false,"versions":"v1"}}"#,
        )
        .await;
    }

    #[tokio::test]
    async fn rules_keep_the_original_response_bytes() {
        let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
        let request = quartz_data::rules::read::ReadRequest::Tree(
            quartz_schema::rules::RuleSetsTreeRequest {
                kind: quartz_schema::rules::AuthoredRuleKind::Privacy,
            },
        );
        let body = database
            .port
            .read_rules(request.clone())
            .await
            .expect("rule body");
        let expected = quartz_protocol::encode_json(&Envelope::Response(Action::success_response(
            RequestId(7),
            body,
        )))
        .expect("original rule response bytes");
        assert_wire(
            PendingReply::Rules(database.port.submit_rule_read(request).expect("rule read")),
            &expected,
        )
        .await;
    }

    #[tokio::test]
    async fn selfreg_keeps_its_typed_response_and_cancellation() {
        let (send, received) = oneshot::channel();
        send.send(Ok(quartz_schema::status::AcceptedBody))
            .expect("toast result");
        assert_wire(
            PendingReply::Selfreg(crate::ipc::selfreg::PendingCall::Toast(received)),
            br#"{"t":"res","id":7,"ok":true,"body":{"accepted":true}}"#,
        )
        .await;
        let (send, received) = oneshot::channel();
        drop(send);
        assert_wire(
            PendingReply::Selfreg(crate::ipc::selfreg::PendingCall::Toast(received)),
            br#"{"t":"res","id":7,"ok":false,"err":{"code":"internal"}}"#,
        )
        .await;
    }

    #[tokio::test]
    async fn typed_reply_errors_preserve_structured_fields_and_diagnostics() {
        let error = ProtocolError {
            kind: ErrorKind::RuleSetStale {
                key: "user.test".into(),
                current_version: quartz_schema::RuleSetVersion(3),
            },
            msg: Some("test diagnostic".into()),
        };
        let (read, read_reply) = oneshot::channel();
        let (write, write_reply) = oneshot::channel();
        let (query, query_reply) = oneshot::channel();
        read.send(Err(error.clone())).expect("read error");
        write.send(Err(error.clone())).expect("write error");
        query.send(Err(error.clone())).expect("query error");
        for reply in [
            PendingReply::Read(read_reply),
            PendingReply::Write(write_reply),
            PendingReply::Query(query_reply),
            rule_reply(Some(Err(error))),
        ] {
            assert_wire(
                reply,
                br#"{"t":"res","id":7,"ok":false,"err":{"code":"rule_set_stale","key":"user.test","current_version":3,"msg":"test diagnostic"}}"#,
            )
            .await;
        }
    }

    #[tokio::test]
    async fn dropped_typed_reply_senders_return_internal() {
        let (read, read_reply) = oneshot::channel();
        let (write, write_reply) = oneshot::channel();
        let (query, query_reply) = oneshot::channel();
        drop((read, write, query));
        for reply in [
            PendingReply::Read(read_reply),
            PendingReply::Write(write_reply),
            PendingReply::Query(query_reply),
            rule_reply(None),
        ] {
            assert_wire(
                reply,
                br#"{"t":"res","id":7,"ok":false,"err":{"code":"internal"}}"#,
            )
            .await;
        }
    }

    #[tokio::test]
    async fn icon_and_browser_hosts_keep_their_fallbacks() {
        let (send, received) = oneshot::channel();
        drop(send);
        assert_wire(
            PendingReply::Icon(received),
            br#"{"t":"res","id":7,"ok":true,"body":{"png":null}}"#,
        )
        .await;
        assert_wire(
            PendingReply::BrowserHosts(Box::pin(async {
                Err(crate::core::browser_hosts::ManageBrowserHostsError::StatusUnavailable)
            })),
            br#"{"t":"res","id":7,"ok":false,"err":{"code":"internal"}}"#,
        )
        .await;
        assert_wire(
            PendingReply::BrowserHosts(Box::pin(async {
                Ok(quartz_schema::browser_hosts::BrowserHostsStatusResponse { hosts: Vec::new() })
            })),
            br#"{"t":"res","id":7,"ok":true,"body":{"hosts":[]}}"#,
        )
        .await;
    }

    #[tokio::test]
    async fn subscriptions_keep_completion_and_io_error_semantics() {
        let (send, received) = oneshot::channel();
        send.send(Ok(())).expect("subscribe result");
        assert!(
            PendingReply::Subscribe(received)
                .receive(RequestId(7))
                .await
                .expect("subscription completed")
                .is_none()
        );
        let (send, received) = oneshot::channel();
        send.send(()).expect("unsubscribe result");
        assert_wire(
            PendingReply::Unsubscribe(received),
            br#"{"t":"res","id":7,"ok":true,"body":{}}"#,
        )
        .await;
        for error in [
            crate::ipc::outbox::QueueFrameError::Budget,
            crate::ipc::outbox::QueueFrameError::Closed,
        ] {
            let (send, received) = oneshot::channel();
            send.send(Err(error)).expect("subscribe error");
            assert_eq!(
                PendingReply::Subscribe(received)
                    .receive(RequestId(7))
                    .await
                    .expect_err("subscribe I/O error")
                    .kind(),
                io::ErrorKind::Other
            );
        }
        let (subscribe, subscribe_reply) = oneshot::channel();
        let (unsubscribe, unsubscribe_reply) = oneshot::channel();
        drop((subscribe, unsubscribe));
        for reply in [
            PendingReply::Subscribe(subscribe_reply),
            PendingReply::Unsubscribe(unsubscribe_reply),
        ] {
            assert_eq!(
                reply
                    .receive(RequestId(7))
                    .await
                    .expect_err("closed subscription channel")
                    .kind(),
                io::ErrorKind::Other
            );
        }
    }
}
