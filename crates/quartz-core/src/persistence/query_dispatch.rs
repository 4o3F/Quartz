//! Non-blocking I/O-to-database query admission with asynchronous replies.

mod decode;
pub(crate) use decode::{
    decode_preview, decode_query, decode_read, decode_rule_read, decode_selfreg_read,
};

use crossbeam_channel::{Receiver, Sender, bounded};
use quartz_data::query::{QueryRequest, QueryResponse, progress::ProgressSink};
use quartz_protocol::{ErrorKind, ProtocolError};
use tokio::sync::oneshot;

/// Limits queued queries independently of the capture write queue (01 §6).
pub(crate) const QUERY_CHANNEL_CAPACITY: usize = 8;
#[derive(Debug)]
pub enum QueryCommand {
    Selfreg {
        request: quartz_data::query::selfreg_reads::ReadRequest,
        reply:
            oneshot::Sender<Result<quartz_data::query::selfreg_reads::ReadResponse, ProtocolError>>,
    },
    Read {
        request: quartz_data::query::read::ReadRequest,
        settings: Option<quartz_data::query::read::SettingsReadContext>,
        reply: oneshot::Sender<Result<quartz_data::query::read::ReadResponse, ProtocolError>>,
    },
    Preview {
        request: quartz_data::query::preview::PreviewRequest,
        reply: oneshot::Sender<Result<QueryResponse, ProtocolError>>,
        progress: ProgressSink,
    },
    Query {
        request: QueryRequest,
        reply: oneshot::Sender<Result<QueryResponse, ProtocolError>>,
        progress: ProgressSink,
    },
    RuleInputs {
        reply: oneshot::Sender<Result<quartz_data::rules::read::ReadInputs, ProtocolError>>,
    },
}
impl QueryCommand {
    pub(super) fn reply_is_closed(&self) -> bool {
        match self {
            Self::Query { reply, .. } | Self::Preview { reply, .. } => reply.is_closed(),
            Self::RuleInputs { reply } => reply.is_closed(),
            Self::Read { reply, .. } => reply.is_closed(),
            Self::Selfreg { reply, .. } => reply.is_closed(),
        }
    }
}
type SettingsReader = std::sync::Arc<
    dyn Fn() -> Result<quartz_data::query::read::SettingsReadContext, ProtocolError> + Send + Sync,
>;
#[derive(Clone)]
pub struct QueryPort {
    sender: Sender<QueryCommand>,
    settings: Option<SettingsReader>,
}
#[derive(Debug)]
pub struct QueryChannel {
    pub port: QueryPort,
    pub receiver: Receiver<QueryCommand>,
}
impl QueryChannel {
    pub fn new() -> Self {
        let (sender, receiver) = bounded(QUERY_CHANNEL_CAPACITY);
        Self {
            port: QueryPort {
                sender,
                settings: None,
            },
            receiver,
        }
    }
}
#[derive(Debug)]
pub struct RuleReadReply {
    request: quartz_data::rules::read::ReadRequest,
    received: oneshot::Receiver<Result<quartz_data::rules::read::ReadInputs, ProtocolError>>,
}
impl RuleReadReply {
    pub async fn receive(self) -> Result<quartz_data::rules::read::ReadResponse, ProtocolError> {
        let inputs = self
            .received
            .await
            .map_err(|_| ProtocolError::new(ErrorKind::Internal))??;
        tokio::task::spawn_blocking(move || self.request.execute(inputs))
            .await
            .map_err(|_| ProtocolError::new(ErrorKind::Internal))?
    }
}
impl std::fmt::Debug for QueryPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueryPort")
            .field("sender", &self.sender)
            .finish_non_exhaustive()
    }
}
impl QueryPort {
    /// Supplies platform values for settings reads without adding a platform dependency.
    pub fn with_settings_reader(
        mut self,
        read: impl Fn() -> Result<quartz_data::query::read::SettingsReadContext, ProtocolError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.settings = Some(std::sync::Arc::new(read));
        self
    }

    pub fn submit_selfreg(
        &self,
        request: quartz_data::query::selfreg_reads::ReadRequest,
    ) -> Result<
        oneshot::Receiver<Result<quartz_data::query::selfreg_reads::ReadResponse, ProtocolError>>,
        ProtocolError,
    > {
        let (reply, received) = oneshot::channel();
        self.send(QueryCommand::Selfreg { request, reply })?;
        Ok(received)
    }
    /// Admits small read-only operations without consuming a write-channel slot.
    pub fn submit_read(
        &self,
        request: quartz_data::query::read::ReadRequest,
    ) -> Result<
        oneshot::Receiver<Result<quartz_data::query::read::ReadResponse, ProtocolError>>,
        ProtocolError,
    > {
        let (reply, received) = oneshot::channel();
        let settings = if matches!(request, quartz_data::query::read::ReadRequest::SettingsGet) {
            if self.sender.is_full() {
                return Err(ProtocolError::new(ErrorKind::Busy));
            }
            let read = self
                .settings
                .as_ref()
                .ok_or_else(|| ProtocolError::new(ErrorKind::Internal))?;
            Some(read()?)
        } else {
            None
        };
        self.send(QueryCommand::Read {
            request,
            settings,
            reply,
        })?;
        Ok(received)
    }

    pub fn submit_preview(
        &self,
        request: quartz_data::query::preview::PreviewRequest,
        progress: ProgressSink,
    ) -> Result<oneshot::Receiver<Result<QueryResponse, ProtocolError>>, ProtocolError> {
        let (reply, received) = oneshot::channel();
        self.send(QueryCommand::Preview {
            request,
            reply,
            progress,
        })?;
        Ok(received)
    }
    fn send(&self, command: QueryCommand) -> Result<(), ProtocolError> {
        self.sender.try_send(command).map_err(|error| {
            ProtocolError::new(match error {
                crossbeam_channel::TrySendError::Full(_) => ErrorKind::Busy,
                crossbeam_channel::TrySendError::Disconnected(_) => ErrorKind::Internal,
            })
        })
    }

    /// Admits the input read before any asynchronous reply wait.
    pub fn submit_rule_read(
        &self,
        request: quartz_data::rules::read::ReadRequest,
    ) -> Result<RuleReadReply, ProtocolError> {
        let (reply, received) = oneshot::channel();
        self.sender
            .try_send(QueryCommand::RuleInputs { reply })
            .map_err(|error| {
                ProtocolError::new(match error {
                    crossbeam_channel::TrySendError::Full(_) => ErrorKind::Busy,
                    crossbeam_channel::TrySendError::Disconnected(_) => ErrorKind::Internal,
                })
            })?;
        Ok(RuleReadReply { request, received })
    }
    #[cfg(any(test, feature = "test-support"))]
    pub async fn read_rules(
        &self,
        request: quartz_data::rules::read::ReadRequest,
    ) -> Result<quartz_data::rules::read::ReadResponse, ProtocolError> {
        self.submit_rule_read(request)?.receive().await
    }

    pub async fn call(&self, request: QueryRequest) -> Result<QueryResponse, ProtocolError> {
        self.submit(request)?
            .await
            .map_err(|_| ProtocolError::new(ErrorKind::Internal))?
    }
    pub fn submit(
        &self,
        request: QueryRequest,
    ) -> Result<oneshot::Receiver<Result<QueryResponse, ProtocolError>>, ProtocolError> {
        self.submit_with_progress(request, ProgressSink::disabled())
    }
    pub fn submit_with_progress(
        &self,
        request: QueryRequest,
        progress: ProgressSink,
    ) -> Result<oneshot::Receiver<Result<QueryResponse, ProtocolError>>, ProtocolError> {
        let (reply, received) = oneshot::channel();
        self.send(QueryCommand::Query {
            request,
            reply,
            progress,
        })?;
        Ok(received)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
impl Default for QueryChannel {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detail_queries_round_trip_through_database_dispatch() {
        let fixture = quartz_data::store::test_support::query::QueryFixture::new(4);
        let start = fixture.start;
        let database = test_support::TestDatabase::with_fixture(fixture);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let response = database.port.call(QueryRequest::Annotations(quartz_protocol::annotations::QueryAnnotationsRequest {
                start_utc_ms: start, end_utc_ms: start + 4000,
            })).await.expect("annotation dispatcher response");
            assert!(matches!(response, QueryResponse::Annotations(page) if page.entities.is_empty() && !page.truncated));
            let response = database.port.call(QueryRequest::Range(quartz_protocol::query::QueryRangeRequest {
                start_date: quartz_data::store::test_support::query::FIXTURE_DATE.parse().expect("date"), end_date: "2025-01-03".parse().expect("date"),
                bucket: quartz_protocol::query::RangeBucket::Day, dimensions: vec![quartz_protocol::query::RangeDimension::Category],
            })).await.expect("range dispatcher response");
            assert!(matches!(response, QueryResponse::Range(page) if page.buckets.len() == 1 && page.buckets.first().expect("one bucket").active_ms == 4000));
            let response = database.port.call(QueryRequest::Unclassified(quartz_protocol::query::QueryUnclassifiedRequest {
                start_date: quartz_data::store::test_support::query::FIXTURE_DATE.parse().expect("date"),
                end_date: "2025-01-03".parse().expect("date"),
                group_by: quartz_protocol::query::UnclassifiedGroupBy::App,
                search: None,
            })).await.expect("unclassified dispatcher response");
            assert!(matches!(response, QueryResponse::Unclassified(page) if page.items.len() == 4));
            let response = database.port.call(QueryRequest::SegmentDetail(quartz_protocol::query::QuerySegmentDetailRequest {
                start_utc_ms: start, end_utc_ms: start + 4000, app: None, window_instance: None,
            })).await.expect("segment dispatcher response");
            assert!(matches!(response, QueryResponse::SegmentDetail(page) if page.intervals.len() == 4));
            let response = database.port.call(QueryRequest::EntityDetail(quartz_protocol::query::QueryEntityDetailRequest {
                reference_range: None,
                entity: quartz_protocol::query::DetailEntity::App { id: quartz_protocol::query::ApplicationId(1) },
                local_date: quartz_data::store::test_support::query::FIXTURE_DATE.parse().expect("date"),
            })).await.expect("entity dispatcher response");
            assert!(matches!(response, QueryResponse::EntityDetail(page) if page.daily.len() == quartz_protocol::query::ENTITY_DETAIL_DAYS));
        });
    }
    #[test]
    fn full_query_channel_reports_busy_without_waiting_for_database() {
        let channel = QueryChannel::new();
        let request = QueryRequest::Day(quartz_protocol::query::QueryDayRequest {
            local_date: "2025-01-02".parse().expect("date"),
        });
        channel.saturate(request.clone());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        assert_eq!(
            runtime
                .block_on(channel.port.call(request))
                .expect_err("full channel")
                .kind,
            ErrorKind::Busy
        );
    }
}
