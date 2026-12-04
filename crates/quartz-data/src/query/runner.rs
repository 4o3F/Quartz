//! Resumable query ownership and reply delivery on the database thread.
use super::{QueryJob, QueryResponse, RunQueryError, dispatch::QueryCommand};
use crate::store::Store;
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
            Vec<super::selfreg::Suggestion>,
        ) -> Result<quartz_protocol::selfreg::PolicyEvaluateResponse, ProtocolError>
        + Send,
>;
struct RunningPolicy {
    job: super::selfreg::PolicyCheckJob,
    finish: FinishPolicy,
    reply: tokio::sync::oneshot::Sender<
        Result<quartz_protocol::selfreg::PolicyEvaluateResponse, ProtocolError>,
    >,
}
struct RunningFocus {
    job: super::selfreg_preview::Job,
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
    Preview(Box<super::preview::PreviewJob>),
}
impl RunningJob {
    fn advance(&mut self) -> Result<Option<QueryResponse>, RunQueryError> {
        match self {
            Self::Query(job) => job.advance(),
            Self::Preview(job) => job.advance(),
        }
    }
    fn finish(self) -> Result<crate::store::ReadOnlyStore, RunQueryError> {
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
        job: super::selfreg::PolicyCheckJob,
        finish: impl Fn(
            Vec<super::selfreg::Suggestion>,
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
        input: super::selfreg_preview::Input,
        reply: tokio::sync::oneshot::Sender<
            Result<quartz_protocol::selfreg::FocusPreviewAllowResponse, ProtocolError>,
        >,
    ) -> Result<(), RunQueryError> {
        if self.is_running() {
            let _ = reply.send(Err(ProtocolError::new(ErrorKind::Busy)));
            return Ok(());
        }
        let mut reader = store.take_query_reader();
        match super::selfreg_preview::Job::start(&mut reader, input) {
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
        registry: &crate::rules::registry::RegistryShell,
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
                    .map(|metadata_version| crate::rules::read::ReadInputs {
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
                let result = super::preview::PreviewJob::start(&mut reader, request, registry)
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

impl RunQueryError {
    pub fn recover_reader(self, store: &mut Store) -> Self {
        match store.reopen_query_reader() {
            Ok(()) => self,
            Err(source) => Self::RecoverReader {
                source,
                cleanup: Box::new(self),
            },
        }
    }
}

#[cfg(any(windows, test, feature = "test-support"))]
impl std::fmt::Debug for QueryRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueryRunner").finish_non_exhaustive()
    }
}
