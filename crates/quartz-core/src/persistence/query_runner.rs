//! Resumable query ownership and reply delivery on the database thread.
use super::query_dispatch::QueryWork;
use quartz_data::query::{QueryJob, QueryResponse, ResumableQuery, RunQueryError};
use quartz_data::store::Store;
use quartz_protocol::{ErrorKind, ProtocolError};

#[derive(Default)]
pub struct QueryRunner {
    active: Option<Box<dyn ActiveJob>>,
}
trait ActiveJob: Send {
    fn step(
        self: Box<Self>,
        store: &mut Store,
    ) -> Result<Option<Box<dyn ActiveJob>>, RunQueryError>;
}
type FinishQuery<R, T> = Box<dyn Fn(R) -> Result<T, ProtocolError> + Send>;
struct RunningQuery<R, T> {
    job: Box<dyn ResumableQuery<Output = R>>,
    finish: FinishQuery<R, T>,
    reply: tokio::sync::oneshot::Sender<Result<T, ProtocolError>>,
    ready: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    log_errors: bool,
}
impl<R: 'static, T: Send + 'static> ActiveJob for RunningQuery<R, T> {
    fn step(
        mut self: Box<Self>,
        store: &mut Store,
    ) -> Result<Option<Box<dyn ActiveJob>>, RunQueryError> {
        let result = if self.reply.is_closed() {
            Some(Err(ProtocolError::new(ErrorKind::Internal)))
        } else {
            match self.job.step() {
                Ok(Some(response)) => Some((self.finish)(response)),
                Ok(None) => None,
                Err(error) => {
                    if self.log_errors {
                        tracing::warn!(%error, "could not compute query");
                    }
                    Some(Err(super::data_error::query_error(&error)))
                }
            }
        };
        let Some(result) = result else {
            return Ok(Some(self));
        };
        match self.job.return_reader() {
            Ok(reader) => store.return_query_reader(reader),
            Err(error) => {
                let _ = self
                    .reply
                    .send(Err(ProtocolError::new(ErrorKind::Internal)));
                return Err(error.recover_reader(store));
            }
        }
        if result.is_ok()
            && let Some(ready) = self.ready
        {
            ready.store(true, std::sync::atomic::Ordering::Release);
        }
        let _ = self.reply.send(result);
        Ok(None)
    }
}
struct StartedQuery {
    result: Result<Box<dyn ResumableQuery<Output = QueryResponse>>, RunQueryError>,
    reply: tokio::sync::oneshot::Sender<Result<QueryResponse, ProtocolError>>,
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
            -> Result<quartz_schema::selfreg::PolicyEvaluateResponse, ProtocolError>
        + Send
        + 'static,
        reply: tokio::sync::oneshot::Sender<
            Result<quartz_schema::selfreg::PolicyEvaluateResponse, ProtocolError>,
        >,
    ) {
        self.active = Some(Box::new(RunningQuery {
            job: Box::new(job),
            finish: Box::new(finish),
            reply,
            ready: None,
            log_errors: false,
        }));
    }
    pub fn start_focus(
        &mut self,
        store: &mut Store,
        input: quartz_data::query::selfreg_preview::Input,
        reply: tokio::sync::oneshot::Sender<
            Result<quartz_schema::selfreg::FocusPreviewAllowResponse, ProtocolError>,
        >,
    ) -> Result<(), RunQueryError> {
        if self.is_running() {
            let _ = reply.send(Err(ProtocolError::new(ErrorKind::Busy)));
            return Ok(());
        }
        let mut reader = store.take_query_reader();
        match quartz_data::query::selfreg_preview::Job::start(
            crate::QUERY_LIMITS,
            &mut reader,
            input,
        ) {
            Ok(job) => {
                let ready = Some(job.ready());
                self.active = Some(Box::new(RunningQuery {
                    job: Box::new(job),
                    finish: Box::new(Ok),
                    reply,
                    ready,
                    log_errors: false,
                }));
            }
            Err(error) => {
                if let Some(reader) = reader {
                    store.return_query_reader(reader);
                }
                let kind = super::data_error::data_kind(error.kind());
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
        command: QueryWork,
        registry: &quartz_data::rules::registry::RegistryShell,
        read_first_weekday: impl FnOnce() -> Result<quartz_schema::state::Weekday, ()>,
    ) -> Result<(), RunQueryError> {
        if command.reply_is_closed() {
            return Ok(());
        }
        let rules = registry.snapshots().load();
        let mut reader = store.take_query_reader();
        let StartedQuery { result, reply } = match command {
            QueryWork::RuleInputs { reply } => {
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
            QueryWork::Query {
                request,
                reply,
                mut progress,
            } => {
                progress.mark_started();
                let result = QueryJob::start(
                    crate::QUERY_LIMITS,
                    &mut reader,
                    request,
                    rules,
                    read_first_weekday,
                )
                .map(|job| {
                    Box::new(job.with_progress(progress))
                        as Box<dyn ResumableQuery<Output = QueryResponse>>
                });
                StartedQuery { result, reply }
            }
            QueryWork::Preview {
                request,
                reply,
                mut progress,
            } => {
                progress.mark_started();
                let result = quartz_data::query::preview::PreviewJob::start(
                    crate::QUERY_LIMITS,
                    &mut reader,
                    request,
                    registry,
                )
                .map(|job| {
                    Box::new(job.with_progress(progress))
                        as Box<dyn ResumableQuery<Output = QueryResponse>>
                });
                StartedQuery { result, reply }
            }
        };
        match result {
            Ok(job) => {
                self.active = Some(Box::new(RunningQuery {
                    job,
                    finish: Box::new(Ok),
                    reply,
                    ready: None,
                    log_errors: true,
                }))
            }
            Err(error) => {
                if let Some(reader) = reader {
                    store.return_query_reader(reader);
                }
                let _ = reply.send(Err(super::data_error::query_error(&error)));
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
        self.active = active.step(store)?;
        Ok(())
    }
}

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

    fn fixture_rules(
        fixture: &mut QueryFixture,
    ) -> std::sync::Arc<quartz_domain::rules::registry::RuleSnapshot> {
        RegistryShell::open(
            &mut fixture.store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("registry")
        .snapshots()
        .load()
    }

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
                    quartz_schema::annotations::QueryAnnotationsRequest {
                        start_utc_ms: start,
                        end_utc_ms: end,
                    },
                ))
                .expect("query admitted");
            runner
                .start(
                    &mut fixture.store,
                    match channel.receiver.try_recv().expect("queued query") {
                        super::super::query_dispatch::QueryCommand::Run(work) => work,
                        _ => panic!("query work"),
                    },
                    &registry,
                    || Ok(quartz_schema::state::Weekday::Monday),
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
                match channel.receiver.try_recv().expect("queued query") {
                    super::super::query_dispatch::QueryCommand::Run(work) => work,
                    _ => panic!("query work"),
                },
                &registry,
                || panic!("cancelled query must not prepare a calendar"),
            )
            .expect("cancelled query skipped");
        assert!(!runner.is_running());
        fixture.store.return_query_reader(reader);
    }
    #[test]
    fn cancelled_active_query_returns_the_reader() {
        let mut fixture = QueryFixture::new(8);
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
        let mut runner = QueryRunner::default();
        let super::super::query_dispatch::QueryCommand::Run(work) =
            channel.receiver.try_recv().expect("queued query")
        else {
            panic!("query work");
        };
        runner
            .start(&mut fixture.store, work, &registry, || {
                Ok(quartz_schema::state::Weekday::Monday)
            })
            .expect("start");
        runner.step(&mut fixture.store).expect("first batch");
        assert!(runner.is_running());
        drop(reply);
        runner.step(&mut fixture.store).expect("cancel");
        assert!(!runner.is_running());
        let reader = fixture
            .store
            .take_query_reader()
            .expect("reader returned after cancellation");
        fixture.store.return_query_reader(reader);
    }

    #[test]
    fn policy_completion_preserves_callback_errors_and_cancellation_skips_callback() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        for cancelled in [false, true] {
            let mut fixture = QueryFixture::new(1);
            let rules = fixture_rules(&mut fixture);
            let mut reader = fixture.store.take_query_reader();
            let day = quartz_domain::selfreg::common::LogicalDay {
                date: jiff::civil::date(2026, 1, 1),
                start: quartz_domain::selfreg::signal::UtcMillis::new(1_767_225_600_000),
                end: quartz_domain::selfreg::signal::UtcMillis::new(1_767_312_000_000),
            };
            let job = quartz_data::query::selfreg::PolicyCheckJob::start(
                &mut reader,
                day,
                jiff::tz::TimeZone::UTC,
                rules,
                Vec::new(),
            )
            .expect("policy job");
            let called = Arc::new(AtomicBool::new(false));
            let observed = called.clone();
            let (reply, receiver) = tokio::sync::oneshot::channel();
            let mut receiver = Some(receiver);
            let mut runner = QueryRunner::default();
            runner.start_policy_job(
                job,
                move |_| {
                    observed.store(true, Ordering::Relaxed);
                    Err(ProtocolError::new(ErrorKind::Busy))
                },
                reply,
            );
            if cancelled {
                drop(receiver.take());
            }
            for _ in 0..100 {
                if !runner.is_running() {
                    break;
                }
                runner.step(&mut fixture.store).expect("policy step");
            }
            assert!(!runner.is_running());
            assert_eq!(called.load(Ordering::Relaxed), !cancelled);
            if let Some(mut receiver) = receiver {
                assert_eq!(
                    receiver
                        .try_recv()
                        .expect("reply")
                        .expect_err("callback error")
                        .kind,
                    ErrorKind::Busy
                );
            }
            let reader = fixture
                .store
                .take_query_reader()
                .expect("policy reader returned");
            fixture.store.return_query_reader(reader);
        }
    }

    #[test]
    fn focus_ready_requires_success_and_reader_return() {
        use quartz_schema::selfreg as wire;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        for cancelled in [false, true] {
            let mut fixture = QueryFixture::new(0);
            let ready = Arc::new(AtomicBool::new(false));
            let input = quartz_data::query::selfreg_preview::Input {
                rule: None,
                rules: fixture_rules(&mut fixture),
                range: quartz_data::query::input::QueryRange {
                    start: fixture.start,
                    end: fixture.start + 1000,
                },
                windows: Vec::new(),
                ready: ready.clone(),
                response: wire::FocusPreviewAllowResponse {
                    token: wire::SelfregPreviewToken("token".to_owned()),
                    version: wire::SelfregVersion(1),
                    generation: wire::ChainGeneration(0),
                    text: "Allowed".to_owned(),
                    scope: wire::PrecedentScope::Application,
                    days: 30,
                    matched_duration_ms: 0,
                    capped_duration_ms: 0,
                    matched_tasks: 0,
                    matched_segments: 0,
                    missing_facts: 0,
                    applications: Vec::new(),
                    domains: Vec::new(),
                    application_summaries: Vec::new(),
                    domain_summaries: Vec::new(),
                    samples: Vec::new(),
                    truncated: false,
                },
            };
            let (reply, receiver) = tokio::sync::oneshot::channel();
            let mut receiver = Some(receiver);
            let mut runner = QueryRunner::default();
            runner
                .start_focus(&mut fixture.store, input, reply)
                .expect("focus start");
            if cancelled {
                drop(receiver.take());
            }
            assert!(!ready.load(Ordering::Acquire));
            runner.step(&mut fixture.store).expect("focus step");
            assert!(!runner.is_running());
            assert_eq!(ready.load(Ordering::Acquire), !cancelled);
            if let Some(mut receiver) = receiver {
                assert!(receiver.try_recv().expect("reply").is_ok());
            }
            let reader = fixture
                .store
                .take_query_reader()
                .expect("focus reader returned");
            fixture.store.return_query_reader(reader);
        }
    }
}
