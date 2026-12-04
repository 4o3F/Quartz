use super::super::session::Action;
use crate::core::app::selfreg::{
    calls::{Reply, focus, signal},
    toast::ForwardRequest,
};
use quartz_data::query::selfreg_reads::ReadResponse;
use quartz_protocol::{ErrorKind, ProtocolError, RequestId, Response};
use quartz_schema::selfreg as wire;

/// Typed port receivers wrapped with the existing IPC response schemas.
pub(in crate::ipc) enum PendingCall {
    Read(Reply<ReadResponse>),
    Focus(Reply<focus::Response>),
    Policy(Reply<wire::SelfregReceipt>),
    External(Reply<signal::Response>),
    FocusPreview(Reply<wire::FocusPreviewAllowResponse>),
    PolicyEvaluate(Reply<wire::PolicyEvaluateResponse>),
    Toast(Reply<quartz_schema::status::AcceptedBody>),
}

impl PendingCall {
    pub(in crate::ipc) async fn receive(self, id: RequestId) -> Response {
        match self {
            Self::Read(reply) => match receive_result(reply).await {
                Ok(body) => match body {
                    ReadResponse::Page(body) => {
                        Action::respond::<wire::SelfregPageRequest>(id, *body)
                    }
                    ReadResponse::Chains(body) => {
                        Action::respond::<wire::FocusChainsRequest>(id, body)
                    }
                    ReadResponse::Get(body) => Action::respond::<wire::FocusGetRequest>(id, *body),
                    ReadResponse::History(body) => {
                        Action::respond::<wire::FocusHistoryRequest>(id, body)
                    }
                    ReadResponse::Library(body) => {
                        Action::respond::<wire::PolicyLibraryRequest>(id, body)
                    }
                    ReadResponse::Tree(body) => {
                        Action::respond::<wire::PolicyTreeRequest>(id, body)
                    }
                    ReadResponse::Review(body) => {
                        Action::respond::<wire::PolicyReviewRequest>(id, body)
                    }
                    ReadResponse::Preview(body) => {
                        Action::respond::<wire::PolicyPreviewExtinguishRequest>(id, body)
                    }
                    ReadResponse::Sources(body) => {
                        Action::respond::<wire::SignalSourcesListRequest>(id, body)
                    }
                    ReadResponse::Evidence(body) => {
                        Action::respond::<wire::FocusEvidenceRequest>(id, *body)
                    }
                    ReadResponse::Snapshot(_) => {
                        Action::error_response(Some(id), ProtocolError::new(ErrorKind::Internal))
                    }
                },
                Err(error) => Action::error_response(Some(id), error),
            },
            Self::Focus(reply) => match receive_result(reply).await {
                Ok(body) => match body {
                    focus::Response::Receipt(body) => {
                        Action::respond::<wire::FocusCreateRequest>(id, body)
                    }
                    focus::Response::Report(body) => {
                        Action::respond::<wire::FocusReportRequest>(id, body)
                    }
                },
                Err(error) => Action::error_response(Some(id), error),
            },
            Self::External(reply) => match receive_result(reply).await {
                Ok(body) => match body {
                    signal::Response::Receipt(body) => {
                        Action::respond::<wire::SignalStartRequest>(id, body)
                    }
                    signal::Response::Report(body) => {
                        Action::respond::<wire::SignalReportRequest>(id, body)
                    }
                    signal::Response::Secret(body) => {
                        Action::respond::<wire::SignalSourcesCreateRequest>(id, body)
                    }
                    signal::Response::Update(body) => {
                        Action::respond::<wire::SignalSourcesUpdateRequest>(id, body)
                    }
                },
                Err(error) => Action::error_response(Some(id), error),
            },
            Self::Policy(reply) => receive_response::<wire::PolicyCreateRequest>(id, reply).await,
            Self::FocusPreview(reply) => {
                receive_response::<wire::FocusPreviewAllowRequest>(id, reply).await
            }
            Self::PolicyEvaluate(reply) => {
                receive_response::<wire::PolicyEvaluateRequest>(id, reply).await
            }
            Self::Toast(reply) => receive_response::<ForwardRequest>(id, reply).await,
        }
    }
}

async fn receive_result<T>(reply: Reply<T>) -> Result<T, ProtocolError> {
    reply
        .await
        .unwrap_or_else(|_| Err(ProtocolError::new(ErrorKind::Internal)))
}

async fn receive_response<R: quartz_protocol::client_request::CoreRequest>(
    id: RequestId,
    reply: Reply<R::Response>,
) -> Response {
    match receive_result(reply).await {
        Ok(body) => Action::respond::<R>(id, body),
        Err(error) => Action::error_response(Some(id), error),
    }
}
