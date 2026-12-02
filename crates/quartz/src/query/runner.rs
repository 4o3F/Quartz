//! Resumable query ownership and reply delivery on the database thread.
use super::{QueryJob, QueryResponse, RunQueryError, dispatch::QueryCommand};
use crate::store::Store;
use quartz_protocol::{ErrorKind, ProtocolError};

#[derive(Default)]
pub(crate) struct QueryRunner {
    running: Option<RunningQuery>,
    focus: Option<RunningFocus>,
    policy: Option<RunningPolicy>,
}
struct RunningPolicy {
    job: super::selfreg::PolicyCheckJob,
    input: crate::core::app::selfreg::policy::EvaluationInput,
    reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, ProtocolError>>,
}
struct RunningFocus {
    job: super::selfreg_preview::Job,
    reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, ProtocolError>>,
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
    pub(crate) fn is_running(&self) -> bool {
        self.running.is_some() || self.focus.is_some() || self.policy.is_some()
    }
    pub(crate) fn start_policy(
        &mut self,
        store: &mut Store,
        service: &crate::core::app::selfreg::Selfreg,
        input: crate::core::app::selfreg::policy::EvaluationInput,
        rules: std::sync::Arc<quartz_domain::rules::registry::RuleSnapshot>,
        reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, ProtocolError>>,
    ) -> Result<(), RunQueryError> {
        if self.is_running() {
            let _ = reply.send(Err(ProtocolError::new(ErrorKind::Busy)));
            return Ok(());
        }
        let mut reader = store.take_query_reader();
        match service.begin_policy_checks(&mut reader, input.day.clone(), input.zone.clone(), rules)
        {
            Ok(job) => self.policy = Some(RunningPolicy { job, input, reply }),
            Err(error) => {
                if let Some(reader) = reader {
                    store.return_query_reader(reader);
                }
                let kind = match &error {
                    crate::core::app::selfreg::Error::PolicyQuery { source } => source.kind(),
                    _ => ErrorKind::Internal,
                };
                let _ = reply.send(Err(ProtocolError::new(kind)));
                if let crate::core::app::selfreg::Error::PolicyQuery { source } = error
                    && matches!(
                        source,
                        RunQueryError::Cleanup { .. } | RunQueryError::ReaderUnavailable
                    )
                {
                    return Err(source.recover_reader(store));
                }
            }
        }
        Ok(())
    }
    pub(crate) fn start_focus(
        &mut self,
        store: &mut Store,
        input: super::selfreg_preview::Input,
        reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, ProtocolError>>,
    ) -> Result<(), RunQueryError> {
        if self.is_running() {
            let _ = reply.send(Err(ProtocolError::new(ErrorKind::Busy)));
            return Ok(());
        }
        let mut reader = store.take_query_reader();
        match super::selfreg_preview::Job::start(&mut reader, input) {
            Ok(job) => self.focus = Some(RunningFocus { job, reply }),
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
    pub(crate) fn start(
        &mut self,
        store: &mut Store,
        command: QueryCommand,
        registry: &crate::rules::registry::RegistryShell,
        read_first_weekday: impl FnOnce() -> Result<quartz_protocol::Weekday, ()>,
    ) -> Result<(), RunQueryError> {
        if command.reply_is_closed() {
            return Ok(());
        }
        let rules = registry.snapshots().load();
        let mut reader = store.take_query_reader();
        let StartedQuery { result, reply } = match command {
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
            Ok(job) => self.running = Some(RunningQuery { job, reply }),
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
    pub(crate) fn step(&mut self, store: &mut Store) -> Result<(), RunQueryError> {
        if let Some(mut policy) = self.policy.take() {
            let result = if policy.reply.is_closed() {
                Some(Err(ProtocolError::new(ErrorKind::Internal)))
            } else {
                match policy.job.advance() {
                    Ok(Some(suggestions)) => {
                        Some(crate::core::app::selfreg::policy::evaluation_response(
                            &policy.input,
                            suggestions,
                        ))
                    }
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
                self.policy = Some(policy);
            }
            return Ok(());
        }
        if let Some(mut focus) = self.focus.take() {
            let result = if focus.reply.is_closed() {
                Some(Err(ProtocolError::new(ErrorKind::Internal)))
            } else {
                match focus.job.advance() {
                    Ok(Some(response)) => Some(
                        serde_json::to_value(response)
                            .map_err(|_| ProtocolError::new(ErrorKind::Internal)),
                    ),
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
                self.focus = Some(focus);
            }
            return Ok(());
        }
        let Some(mut active) = self.running.take() else {
            return Ok(());
        };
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
            self.running = Some(active);
        }
        Ok(())
    }
}

impl RunQueryError {
    fn recover_reader(self, store: &mut Store) -> Self {
        match store.reopen_query_reader() {
            Ok(()) => self,
            Err(source) => Self::RecoverReader {
                source,
                cleanup: Box::new(self),
            },
        }
    }
}
