//! Resumable query ownership and reply delivery on the database thread.
use super::query_dispatch::QueryCommand;
use quartz_data::query::{QueryJob, QueryResponse, RunQueryError};
use quartz_data::store::Store;
use quartz_protocol::{ErrorKind, ProtocolError};

#[derive(Default)]
pub struct QueryRunner {
    active: Option<ActiveJob>,
}
enum ActiveJob {
    Query(RunningQuery),
    Focus(Box<RunningFocus>),
    Policy(Box<RunningPolicy>),
}
type FinishPolicy = Box<
    dyn Fn(
            Vec<quartz_data::query::selfreg::Suggestion>,
        ) -> Result<quartz_protocol::selfreg::PolicyEvaluateResponse, ProtocolError>
        + Send,
>;
struct RunningPolicy {
    job: quartz_data::query::selfreg::PolicyCheckJob,
    finish: FinishPolicy,
    reply: tokio::sync::oneshot::Sender<
        Result<quartz_protocol::selfreg::PolicyEvaluateResponse, ProtocolError>,
    >,
}
struct RunningFocus {
    job: quartz_data::query::selfreg_preview::Job,
    reply: tokio::sync::oneshot::Sender<
        Result<quartz_protocol::selfreg::FocusPreviewAllowResponse, ProtocolError>,
    >,
}
struct RunningQuery {
    job: RunningJob,
    reply: tokio::sync::oneshot::Sender<Result<QueryResponse, ProtocolError>>,
}
struct StartedQuery {
    result: Result<RunningJob, RunQueryError>,
    reply: tokio::sync::oneshot::Sender<Result<QueryResponse, ProtocolError>>,
}
enum RunningJob {
    Query(Box<QueryJob>),
    Preview(Box<quartz_data::query::preview::PreviewJob>),
}
impl RunningJob {
    fn advance(&mut self) -> Result<Option<QueryResponse>, RunQueryError> {
        match self {
            Self::Query(job) => job.advance(),
            Self::Preview(job) => job.advance(),
        }
    }
    fn finish(self) -> Result<quartz_data::store::ReadOnlyStore, RunQueryError> {
        match self {
            Self::Query(job) => job.finish(),
            Self::Preview(job) => job.finish(),
        }
    }
}
impl QueryRunner {
    pub fn is_running(&self) -> bool {
        self.active.is_some()
    }
    pub fn start_policy_job(
        &mut self,
        job: quartz_data::query::selfreg::PolicyCheckJob,
        finish: impl Fn(
            Vec<quartz_data::query::selfreg::Suggestion>,
        )
            -> Result<quartz_protocol::selfreg::PolicyEvaluateResponse, ProtocolError>
        + Send
        + 'static,
        reply: tokio::sync::oneshot::Sender<
            Result<quartz_protocol::selfreg::PolicyEvaluateResponse, ProtocolError>,
        >,
    ) {
        self.active = Some(ActiveJob::Policy(Box::new(RunningPolicy {
            job,
            finish: Box::new(finish),
            reply,
        })));
    }
    pub fn start_focus(
        &mut self,
        store: &mut Store,
        input: quartz_data::query::selfreg_preview::Input,
        reply: tokio::sync::oneshot::Sender<
            Result<quartz_protocol::selfreg::FocusPreviewAllowResponse, ProtocolError>,
        >,
    ) -> Result<(), RunQueryError> {
        if self.is_running() {
            let _ = reply.send(Err(ProtocolError::new(ErrorKind::Busy)));
            return Ok(());
        }
        let mut reader = store.take_query_reader();
        match quartz_data::query::selfreg_preview::Job::start(&mut reader, input) {
            Ok(job) => {
                self.active = Some(ActiveJob::Focus(Box::new(RunningFocus { job, reply })));
            }
            Err(error) => {
                if let Some(reader) = reader {
                    store.return_query_reader(reader);
                }
                let kind = error.kind();
                let _ = reply.send(Err(ProtocolError::new(kind)));
                if matches!(
                    error,
                    RunQueryError::Cleanup { .. } | RunQueryError::ReaderUnavailable
                ) {
                    return Err(error.recover_reader(store));
                }
            }
        }
        Ok(())
    }
    pub fn start(
        &mut self,
        store: &mut Store,
        command: QueryCommand,
        registry: &quartz_data::rules::registry::RegistryShell,
        read_first_weekday: impl FnOnce() -> Result<quartz_protocol::state::Weekday, ()>,
    ) -> Result<(), RunQueryError> {
        if command.reply_is_closed() {
            return Ok(());
        }
        let command = match command {
            QueryCommand::Read {
                request,
                settings,
                reply,
            } => {
                let _ = reply.send(request.execute(store, registry, settings));
                return Ok(());
            }
            command => command,
        };
        let rules = registry.snapshots().load();
        let mut reader = store.take_query_reader();
        let StartedQuery { result, reply } = match command {
            QueryCommand::Selfreg { reply, .. } => {
                if let Some(reader) = reader {
                    store.return_query_reader(reader);
                }
                let _ = reply.send(Err(ProtocolError::new(ErrorKind::Internal)));
                return Ok(());
            }
            QueryCommand::Read { .. } => unreachable!("small reads complete before query startup"),
            QueryCommand::RuleInputs { reply } => {
                if let Some(reader) = reader {
                    store.return_query_reader(reader);
                }
                let result = store
                    .rule_read_metadata()
                    .map(|metadata_version| quartz_data::rules::read::ReadInputs {
                        snapshot: rules,
                        metadata_version,
                    })
                    .map_err(|_| ProtocolError::new(ErrorKind::Internal));
                let _ = reply.send(result);
                return Ok(());
            }
            QueryCommand::Query {
                request,
                reply,
                mut progress,
            } => {
                progress.mark_started();
                let result = QueryJob::start(&mut reader, request, rules, read_first_weekday)
                    .map(|job| RunningJob::Query(Box::new(job.with_progress(progress))));
                StartedQuery { result, reply }
            }
            QueryCommand::Preview {
                request,
                reply,
                mut progress,
            } => {
                progress.mark_started();
                let result =
                    quartz_data::query::preview::PreviewJob::start(&mut reader, request, registry)
                        .map(|job| RunningJob::Preview(Box::new(job.with_progress(progress))));
                StartedQuery { result, reply }
            }
        };
        match result {
            Ok(job) => self.active = Some(ActiveJob::Query(RunningQuery { job, reply })),
            Err(error) => {
                if let Some(reader) = reader {
                    store.return_query_reader(reader);
                }
                let _ = reply.send(Err(ProtocolError::new(error.kind())));
                match error {
                    RunQueryError::Cleanup { .. } => return Err(error.recover_reader(store)),
                    RunQueryError::ReaderUnavailable => return Err(error),
                    _ => {}
                }
            }
        }
        Ok(())
    }
    pub fn step(&mut self, store: &mut Store) -> Result<(), RunQueryError> {
        let Some(active) = self.active.take() else {
            return Ok(());
        };
        match active {
            ActiveJob::Policy(mut policy) => {
                let result = if policy.reply.is_closed() {
                    Some(Err(ProtocolError::new(ErrorKind::Internal)))
                } else {
                    match policy.job.advance() {
                        Ok(Some(suggestions)) => Some((policy.finish)(suggestions)),
                        Ok(None) => None,
                        Err(error) => Some(Err(ProtocolError::new(error.kind()))),
                    }
                };
                if let Some(result) = result {
                    match policy.job.finish() {
                        Ok(reader) => store.return_query_reader(reader),
                        Err(error) => {
                            let _ = policy
                                .reply
                                .send(Err(ProtocolError::new(ErrorKind::Internal)));
                            return Err(error.recover_reader(store));
                        }
                    }
                    let _ = policy.reply.send(result);
                } else {
                    self.active = Some(ActiveJob::Policy(policy));
                }
                Ok(())
            }
            ActiveJob::Focus(mut focus) => {
                let result = if focus.reply.is_closed() {
                    Some(Err(ProtocolError::new(ErrorKind::Internal)))
                } else {
                    match focus.job.advance() {
                        Ok(Some(response)) => Some(Ok(response)),
                        Ok(None) => None,
                        Err(error) => Some(Err(ProtocolError::new(error.kind()))),
                    }
                };
                if let Some(result) = result {
                    let ready = focus.job.ready();
                    match focus.job.finish() {
                        Ok(reader) => store.return_query_reader(reader),
                        Err(error) => {
                            let _ = focus
                                .reply
                                .send(Err(ProtocolError::new(ErrorKind::Internal)));
                            return Err(error.recover_reader(store));
                        }
                    }
                    if result.is_ok() {
                        ready.store(true, std::sync::atomic::Ordering::Release);
                    }
                    let _ = focus.reply.send(result);
                } else {
                    self.active = Some(ActiveJob::Focus(focus));
                }
                Ok(())
            }
            ActiveJob::Query(mut active) => {
                let result = if active.reply.is_closed() {
                    Some(Err(ProtocolError::new(ErrorKind::Internal)))
                } else {
                    match active.job.advance() {
                        Ok(Some(response)) => Some(Ok(response)),
                        Ok(None) => None,
                        Err(error) => {
                            tracing::warn!(%error, "could not compute query");
                            Some(Err(ProtocolError::new(error.kind())))
                        }
                    }
                };
                if let Some(result) = result {
                    match active.job.finish() {
                        Ok(reader) => store.return_query_reader(reader),
                        Err(source) => {
                            let _ = active
                                .reply
                                .send(Err(ProtocolError::new(ErrorKind::Internal)));
                            return Err(source.recover_reader(store));
                        }
                    }
                    let _ = active.reply.send(result);
                } else {
                    self.active = Some(ActiveJob::Query(active));
                }
                Ok(())
            }
        }
    }
}

#[cfg(any(windows, test, feature = "test-support"))]
impl std::fmt::Debug for QueryRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueryRunner").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::query_dispatch::QueryChannel;
    use quartz_data::{
        query::QueryRequest, rules::registry::RegistryShell,
        store::test_support::query::QueryFixture,
    };

    #[test]
    fn rejected_preparation_replies_and_leaves_reader_usable() {
        let mut fixture = QueryFixture::new(1);
        let registry = RegistryShell::open(
            &mut fixture.store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("registry");
        let channel = QueryChannel::new();
        let mut runner = QueryRunner::default();
        for (start, end, valid) in [(1, 0, false), (fixture.start, fixture.start + 1000, true)] {
            let mut reply = channel
                .port
                .submit(QueryRequest::Annotations(
                    quartz_protocol::annotations::QueryAnnotationsRequest {
                        start_utc_ms: start,
                        end_utc_ms: end,
                    },
                ))
                .expect("query admitted");
            runner
                .start(
                    &mut fixture.store,
                    channel.receiver.try_recv().expect("queued query"),
                    &registry,
                    || Ok(quartz_protocol::state::Weekday::Monday),
                )
                .expect("query startup");
            while runner.is_running() {
                runner.step(&mut fixture.store).expect("query step");
            }
            let response = reply.try_recv().expect("completed reply");
            if valid {
                assert!(matches!(response, Ok(QueryResponse::Annotations(_))));
            } else {
                assert_eq!(
                    response.expect_err("invalid range").kind,
                    ErrorKind::InvalidRange
                );
            }
            let reader = fixture
                .store
                .take_query_reader()
                .expect("resident reader returned");
            fixture.store.return_query_reader(reader);
        }
    }

    #[test]
    fn cancelled_query_is_skipped_before_reader_acquisition() {
        let mut fixture = QueryFixture::new(0);
        let registry = RegistryShell::open(
            &mut fixture.store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("registry");
        let channel = QueryChannel::new();
        let reply = channel
            .port
            .submit(fixture.request_day())
            .expect("query admitted");
        drop(reply);
        let reader = fixture.store.take_query_reader().expect("resident reader");
        let mut runner = QueryRunner::default();
        runner
            .start(
                &mut fixture.store,
                channel.receiver.try_recv().expect("queued query"),
                &registry,
                || panic!("cancelled query must not prepare a calendar"),
            )
            .expect("cancelled query skipped");
        assert!(!runner.is_running());
        fixture.store.return_query_reader(reader);
    }
}
