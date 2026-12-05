//! Database actor; each continuation requires observable flush progress.

use super::{
    capture_commit::CaptureCommitCoordinator,
    commit::{CommitEvent, WriteAdmission, dispatch_commit, flush_before_write},
    context::{DatabaseContext, wait_duration},
    error::{RunDatabaseLoopError, ShutdownDatabaseError},
    maintenance::{MaintenanceScheduler, StartupProgress},
    selfreg_runtime::SelfregRuntime,
};
use crate::{
    core::{
        app::{DatabaseCommand, MainCommand, MainPort, SendDuringShutdown},
        sources::{ClockReader, ReadClockError},
    },
    persistence::{
        CheckpointCollection, Persistence, PersistenceOutcome, PersistenceResult, PersistenceState,
        QueueShutdown, dispatch::CompleteWriteError,
    },
};
use crossbeam_channel::Receiver;
use quartz_data::{rules::registry::RegistryShell, store::Store};
use quartz_domain::capture::{MonoInstant, Timestamp};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(in crate::core::app) struct DatabaseLoop {
    pub(in crate::core::app) locale: crate::core::app::ports::LocaleSource,
    pub(in crate::core::app) deadline_requests:
        Receiver<Vec<crate::core::app::deadlines::ProtocolDeadline>>,
    pub(in crate::core::app) selfreg: SelfregRuntime,
    pub(in crate::core::app) selfreg_requests: Receiver<crate::core::app::SelfregRequest>,
    // Release any active read snapshot before closing the writer connection.
    pub(in crate::core::app) runner: crate::persistence::query_runner::QueryRunner,
    pub(in crate::core::app) store: Store,
    pub(in crate::core::app) registry: RegistryShell,
    pub(in crate::core::app) capture: CaptureCommitCoordinator,
    pub(in crate::core::app) user_writes: Receiver<crate::persistence::dispatch::WriteCommand>,
    pub(in crate::core::app) queries: Receiver<crate::persistence::query_dispatch::QueryCommand>,
    pub(in crate::core::app) versions: crate::persistence::version_dispatch::VersionPublisher,
    pub(in crate::core::app) main: MainPort,
    pub(in crate::core::app) clock: Arc<dyn ClockReader>,
    pub(in crate::core::app) maintenance: MaintenanceScheduler,
}
pub(super) enum DatabaseInput {
    Deadlines(Vec<crate::core::app::deadlines::ProtocolDeadline>),
    Selfreg(crate::core::app::SelfregRequest),
    Write(Option<DatabaseCommand>),
    Query(crate::persistence::query_dispatch::QueryCommand),
    UserWrite(crate::persistence::dispatch::WriteCommand),
    Versions(crate::persistence::version_dispatch::VersionCommand),
}
pub(super) enum DatabaseProgress {
    Continue,
    Ended,
}
pub(super) enum DrainProgress {
    Drained,
    Waiting,
}
impl DatabaseLoop {
    fn database_parts(
        &mut self,
    ) -> (
        &mut SelfregRuntime,
        &mut MaintenanceScheduler,
        DatabaseContext<'_>,
    ) {
        (
            &mut self.selfreg,
            &mut self.maintenance,
            DatabaseContext {
                store: &mut self.store,
                registry: &mut self.registry,
                persistence: &mut self.capture.persistence,
                runner: &mut self.runner,
                versions: &mut self.versions,
                feedback: &self.capture.feedback,
                main: &self.main,
                clock: &self.clock,
            },
        )
    }
    pub(super) fn selfreg_parts(&mut self) -> (&mut SelfregRuntime, DatabaseContext<'_>) {
        let (selfreg, _, database) = self.database_parts();
        (selfreg, database)
    }
    pub(super) fn deadline_commands(
        &mut self,
        deadlines: Vec<crate::core::app::deadlines::ProtocolDeadline>,
    ) -> Result<(), RunDatabaseLoopError> {
        let (selfreg, mut database) = self.selfreg_parts();
        selfreg.handle_deadlines(deadlines, &mut database)
    }
    pub(super) fn selfreg_command(
        &mut self,
        request: crate::core::app::SelfregRequest,
    ) -> Result<(), RunDatabaseLoopError> {
        let (selfreg, mut database) = self.selfreg_parts();
        selfreg.handle_request(request, &mut database)
    }
    pub(super) fn sync_selfreg(&mut self) -> Result<(), RunDatabaseLoopError> {
        let (selfreg, mut database) = self.selfreg_parts();
        selfreg.sync_selfreg(&mut database)
    }
    fn publish(&mut self, mut result: PersistenceResult) -> Result<(), RunDatabaseLoopError> {
        let (selfreg, mut database) = self.selfreg_parts();
        dispatch_commit(
            CommitEvent::CaptureCommitted(&mut result),
            selfreg,
            &mut database,
        )
    }
    fn flush_and_publish(&mut self, now: Timestamp) -> Result<(), RunDatabaseLoopError> {
        let (selfreg, mut database) = self.selfreg_parts();
        let mut result = database.flush_capture(now)?;
        dispatch_commit(
            CommitEvent::CaptureCommitted(&mut result),
            selfreg,
            &mut database,
        )
    }
    pub(super) fn now(&self) -> Result<Timestamp, ReadClockError> {
        self.clock.read()
    }
    pub(super) fn wait_duration(
        &self,
        deadline: MonoInstant,
    ) -> Result<Duration, RunDatabaseLoopError> {
        wait_duration(self.clock.as_ref(), &self.capture.persistence, deadline)
    }

    pub(super) fn write_command(
        &mut self,
        command: crate::persistence::dispatch::WriteCommand,
    ) -> Result<(), RunDatabaseLoopError> {
        let (selfreg, maintenance, mut database) = self.database_parts();
        maintenance.on_write(&command.request);
        let mut admitted = flush_before_write(selfreg, &mut database, WriteAdmission::User)?;
        if admitted && command.request.requires_idle_reader() {
            while database.runner.is_running() {
                if database.persistence.writer().shutdown().is_some() {
                    admitted = false;
                    break;
                }
                database
                    .runner
                    .step(database.store)
                    .map_err(|source| RunDatabaseLoopError::Query { source })?;
            }
        }
        let result = if admitted {
            match database.execute_write(command.request, command.settings.as_ref(), &|| {
                selfreg.hotkey_status()
            }) {
                Ok(write) => {
                    let mut result = Ok(write.response);
                    dispatch_commit(
                        CommitEvent::UserWrite {
                            commit: write.commit,
                            result: &mut result,
                            settings: command.settings.as_ref(),
                        },
                        selfreg,
                        &mut database,
                    )?;
                    result.map_err(CompleteWriteError::into_protocol_error)
                }
                Err(error) => Err(error),
            }
        } else {
            Err(CompleteWriteError::Busy.into_protocol_error())
        };
        let succeeded = result.is_ok();
        let _ = command.reply.send(result);
        if let Some(wake) = &command.completion {
            wake.wake(succeeded);
        }
        Ok(())
    }
    pub(super) fn version_command(
        &mut self,
        command: crate::persistence::version_dispatch::VersionCommand,
    ) -> Result<(), RunDatabaseLoopError> {
        if matches!(
            command,
            crate::persistence::version_dispatch::VersionCommand::Refresh
        ) && self.store.has_committed_metadata()
        {
            self.registry
                .refresh_category_references(&mut self.store)
                .map_err(|source| RunDatabaseLoopError::RefreshReferences { source })?;
        }
        if let Some(offset) = self
            .versions
            .receive(&mut self.store, command)
            .map_err(|source| RunDatabaseLoopError::Query { source })?
        {
            self.main.send(MainCommand::DayOffsetChanged { offset })?;
        }
        Ok(())
    }
    pub(in crate::core::app) fn run(&mut self) -> Result<(), RunDatabaseLoopError> {
        if let Some(request) = self.capture.persistence.writer().shutdown() {
            return self.shutdown(request);
        }
        self.sync_selfreg()?;
        loop {
            if let Some(request) = self.capture.persistence.writer().shutdown() {
                return self.shutdown(request);
            }
            {
                let (selfreg, mut database) = self.selfreg_parts();
                selfreg.retry_pending(&mut database)?;
            }
            if let DrainProgress::Drained = self.drain_ready()? {
                continue;
            }
            if let Ok(command) = self.capture.writes.try_recv() {
                if let DatabaseProgress::Ended = self.handle_command(Some(command))? {
                    return Ok(());
                }
                continue;
            }
            if let Some(deadline) = self.capture.persistence.next_deadline()
                && self.wait_duration(deadline)?.is_zero()
            {
                if let DatabaseProgress::Ended = self.handle_command(None)? {
                    return Ok(());
                }
                continue;
            }
            if let Ok(command) = self.user_writes.try_recv() {
                self.write_command(command)?;
                continue;
            }
            if let Ok(command) = self.versions.requests.try_recv() {
                self.version_command(command)?;
                continue;
            }
            if let Ok(deadlines) = self.deadline_requests.try_recv() {
                self.deadline_commands(deadlines)?;
                continue;
            }
            if let Ok(request) = self.selfreg_requests.try_recv() {
                self.selfreg_command(request)?;
                continue;
            }
            if self.runner.is_running() {
                self.runner
                    .step(&mut self.store)
                    .map_err(|source| RunDatabaseLoopError::Query { source })?;
                continue;
            }
            {
                let (selfreg, maintenance, mut database) = self.database_parts();
                if let StartupProgress::Ran(event) = maintenance.run_startup_if_ready(&mut database)
                {
                    if let Some(event) = event {
                        dispatch_commit(event, selfreg, &mut database)?;
                    }
                    continue;
                }
            }
            match self.wait_for_input()? {
                DatabaseInput::Deadlines(deadlines) => self.deadline_commands(deadlines)?,
                DatabaseInput::Selfreg(request) => self.selfreg_command(request)?,
                DatabaseInput::Write(command) => {
                    if let DatabaseProgress::Ended = self.handle_command(command)? {
                        return Ok(());
                    }
                }
                DatabaseInput::Query(command) => self.query_command(command)?,
                DatabaseInput::Versions(command) => self.version_command(command)?,
                DatabaseInput::UserWrite(command) => self.write_command(command)?,
            }
        }
    }
    pub(super) fn query_command(
        &mut self,
        command: crate::persistence::query_dispatch::QueryCommand,
    ) -> Result<(), RunDatabaseLoopError> {
        use crate::persistence::query_dispatch::QueryCommand;
        match command {
            QueryCommand::Selfreg { request, reply } => {
                let (selfreg, mut database) = self.selfreg_parts();
                let _ = reply.send(selfreg.read(request, &mut database));
                Ok(())
            }
            QueryCommand::Read {
                request,
                settings,
                reply,
            } => {
                if reply.is_closed() {
                    return Ok(());
                }
                // The loop accepts query input only after the runner returns its reader.
                debug_assert!(
                    !self.runner.is_running(),
                    "read requires an idle query runner"
                );
                let settings =
                    settings.map(|inputs| inputs.into_context(self.selfreg.hotkey_status()));
                let _ = reply.send(
                    request
                        .execute(
                            crate::QUERY_LIMITS,
                            &mut self.store,
                            &self.registry,
                            settings,
                        )
                        .map_err(crate::persistence::data_error::data_error),
                );
                Ok(())
            }
            QueryCommand::Run(work) => self
                .runner
                .start(&mut self.store, work, &self.registry, || {
                    (self.locale)()
                        .map(|locale| locale.first_day_of_week)
                        .map_err(|_| ())
                })
                .map_err(|source| RunDatabaseLoopError::Query { source }),
        }
    }

    pub(super) fn drain_ready(&mut self) -> Result<DrainProgress, RunDatabaseLoopError> {
        if matches!(self.capture.persistence.state(), PersistenceState::Ready) {
            return Ok(DrainProgress::Waiting);
        }
        let now = self
            .now()
            .map_err(|source| RunDatabaseLoopError::Clock { source })?;
        if !self.capture.persistence.is_due(now) {
            return Ok(DrainProgress::Waiting);
        }
        self.flush_and_publish(now)?;
        Ok(
            if matches!(
                self.capture.persistence.state(),
                PersistenceState::Failed { .. }
            ) {
                DrainProgress::Waiting
            } else {
                DrainProgress::Drained
            },
        )
    }
    pub(super) fn wait_for_input(&self) -> Result<DatabaseInput, RunDatabaseLoopError> {
        let disconnected = crossbeam_channel::never();
        let mut queries = &self.queries;
        loop {
            let wait = match self.capture.persistence.next_deadline() {
                Some(deadline) => self.wait_duration(deadline)?,
                None => Duration::MAX,
            };
            crossbeam_channel::select_biased! {
                recv(self.capture.writes) -> command => return command.map(|command| DatabaseInput::Write(Some(command))).map_err(|_| RunDatabaseLoopError::Receive),
                recv(self.user_writes) -> command => return command.map(DatabaseInput::UserWrite).map_err(|_| RunDatabaseLoopError::Receive),
                recv(self.versions.requests) -> command => return command.map(DatabaseInput::Versions).map_err(|_| RunDatabaseLoopError::Receive),
                recv(self.deadline_requests) -> deadlines => return deadlines.map(DatabaseInput::Deadlines).map_err(|_| RunDatabaseLoopError::Receive),
                recv(self.selfreg_requests) -> request => return request.map(DatabaseInput::Selfreg).map_err(|_| RunDatabaseLoopError::Receive),
                recv(queries) -> command => match command {
                    Ok(command) => return Ok(DatabaseInput::Query(command)),
                    Err(_) => queries = &disconnected,
                },
                default(wait) => return Ok(DatabaseInput::Write(None)),
            }
        }
    }
    fn handle_command(
        &mut self,
        command: Option<DatabaseCommand>,
    ) -> Result<DatabaseProgress, RunDatabaseLoopError> {
        if let Some(request) = self.capture.persistence.writer().shutdown() {
            self.shutdown(request)?;
            return Ok(DatabaseProgress::Ended);
        }
        match command {
            Some(DatabaseCommand::Drain) => {
                let now = self
                    .now()
                    .map_err(|source| RunDatabaseLoopError::Clock { source })?;
                if let Some(result) =
                    self.capture
                        .flush_due(&mut self.store, self.clock.as_ref(), now)?
                {
                    self.publish(result)?;
                }
            }
            None => {
                let now = self
                    .now()
                    .map_err(|source| RunDatabaseLoopError::Clock { source })?;
                self.flush_and_publish(now)?;
            }
        }
        Ok(DatabaseProgress::Continue)
    }
    fn shutdown(&mut self, request: QueueShutdown) -> Result<(), RunDatabaseLoopError> {
        self.selfreg.shutdown(&self.selfreg_requests);
        self.flush_shutdown(request)
            .map_err(|source| RunDatabaseLoopError::Shutdown {
                source: Box::new(source),
            })
    }
    fn flush_shutdown(&mut self, request: QueueShutdown) -> Result<(), ShutdownDatabaseError> {
        let clock = Arc::clone(&self.clock);
        self.flush_shutdown_with(request, |persistence, store, now, checkpoints| {
            persistence
                .flush_with_clock(store, now, checkpoints, || clock.read())
                .map_err(|source| ShutdownDatabaseError::Clock { source })
        })
    }
    pub(super) fn flush_shutdown_with(
        &mut self,
        request: QueueShutdown,
        mut flush: impl FnMut(
            &mut Persistence,
            &mut Store,
            Timestamp,
            CheckpointCollection,
        ) -> Result<PersistenceResult, ShutdownDatabaseError>,
    ) -> Result<(), ShutdownDatabaseError> {
        loop {
            if Instant::now() >= request.deadline {
                return Err(ShutdownDatabaseError::Deadline);
            }
            let now = self
                .now()
                .map_err(|source| ShutdownDatabaseError::Clock { source })?;
            now.mono
                .duration_since(request.at.mono)
                .map_err(|source| ShutdownDatabaseError::Time { source })?;
            self.store
                .limit_write_wait(request.deadline.saturating_duration_since(Instant::now()));
            let checkpoints = CaptureCommitCoordinator::checkpoint_collection();
            let result = flush(
                &mut self.capture.persistence,
                &mut self.store,
                now,
                checkpoints,
            )?;
            CaptureCommitCoordinator::ensure_progress(&result)
                .map_err(|source| ShutdownDatabaseError::Stalled { source })?;
            if let DatabaseProgress::Ended = self.settle_shutdown(result, request.deadline)? {
                return Ok(());
            }
        }
    }
    pub(super) fn settle_shutdown(
        &self,
        result: PersistenceResult,
        deadline: Instant,
    ) -> Result<DatabaseProgress, ShutdownDatabaseError> {
        CaptureCommitCoordinator::trace_commit_latency(self.clock.as_ref(), &result);
        self.main
            .send_during_shutdown(MainCommand::Persistence(result.state()));
        if Instant::now() >= deadline {
            return Err(ShutdownDatabaseError::Deadline);
        }
        match result.outcome {
            PersistenceOutcome::Ready => {
                self.capture.acknowledge_shutdown(deadline)?;
                Ok(DatabaseProgress::Ended)
            }
            PersistenceOutcome::Buffered { .. } => Ok(DatabaseProgress::Continue),
            PersistenceOutcome::Failed { error, .. } => {
                Err(ShutdownDatabaseError::Flush { source: error })
            }
            PersistenceOutcome::RetainedFailure { .. } => {
                Err(ShutdownDatabaseError::RetainedWrites)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::app::database::tests::Fixture;
    use crate::persistence::query_dispatch::QueryChannel;
    use quartz_data::query::{QueryRequest, QueryResponse};
    use quartz_schema::{
        query::{QueryRangeRequest, QueryRangeResponse, RangeBucket, RangeDimension},
        state::{HourCycle, LocaleSettings, Weekday},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn week_query(
        database: &mut DatabaseLoop,
    ) -> Result<QueryRangeResponse, quartz_protocol::ProtocolError> {
        let channel = QueryChannel::new();
        let received = channel
            .port
            .submit(QueryRequest::Range(QueryRangeRequest {
                start_date: "2024-01-01".parse().expect("start date"),
                end_date: "2024-01-15".parse().expect("end date"),
                bucket: RangeBucket::Week,
                dimensions: vec![RangeDimension::App],
            }))
            .expect("admit query");
        database
            .query_command(channel.receiver.try_recv().expect("query command"))
            .expect("start query");
        while database.runner.is_running() {
            database
                .runner
                .step(&mut database.store)
                .expect("advance query");
        }
        let response = received.blocking_recv().expect("query reply")?;
        let QueryResponse::Range(response) = response else {
            panic!("range query response")
        };
        Ok(response)
    }

    #[test]
    fn scheduler_reads_current_locale_for_each_auto_week_query() {
        let mut fixture = Fixture::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let reads = Arc::clone(&calls);
        fixture.database.locale = Arc::new(move || {
            Ok(LocaleSettings {
                hour_cycle: HourCycle::H24,
                first_day_of_week: if reads.fetch_add(1, Ordering::Relaxed) == 0 {
                    Weekday::Sunday
                } else {
                    Weekday::Tuesday
                },
            })
        });
        let sunday = week_query(&mut fixture.database).expect("Sunday query");
        let tuesday = week_query(&mut fixture.database).expect("Tuesday query");
        assert_eq!(
            sunday
                .buckets
                .first()
                .expect("Sunday bucket")
                .end_date
                .to_string(),
            "2024-01-07"
        );
        assert_eq!(
            tuesday
                .buckets
                .first()
                .expect("Tuesday bucket")
                .end_date
                .to_string(),
            "2024-01-02"
        );
        assert_ne!(sunday.versions, tuesday.versions);
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn scheduler_preserves_locale_failure_and_explicit_week_start() {
        let mut fixture = Fixture::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let reads = Arc::clone(&calls);
        fixture.database.locale = Arc::new(move || {
            reads.fetch_add(1, Ordering::Relaxed);
            Err(Box::new(std::io::Error::other("injected locale failure")))
        });
        assert_eq!(
            week_query(&mut fixture.database)
                .expect_err("auto locale failure")
                .kind,
            quartz_protocol::ErrorKind::Internal
        );
        fixture
            .database
            .store
            .update_ui_settings(quartz_data::store::SettingsPatch {
                first_day_of_week: Some(quartz_schema::settings::FirstDayOfWeekSetting::Monday),
                ..Default::default()
            })
            .expect("explicit week start");
        let monday =
            week_query(&mut fixture.database).expect("explicit week start bypasses locale failure");
        assert_eq!(
            monday
                .buckets
                .first()
                .expect("Monday bucket")
                .end_date
                .to_string(),
            "2024-01-08"
        );
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}
