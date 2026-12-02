//! Database actor; each continuation requires observable flush progress.

use super::{
    capture_commit::CaptureCommitCoordinator,
    context::{DatabaseContext, wait_duration},
    error::{RunDatabaseLoopError, ShutdownDatabaseError},
    maintenance::MaintenanceScheduler,
    selfreg_runtime::SelfregRuntime,
    user_write::UserWriteExecutor,
};
use crate::{
    core::{
        app::{DatabaseCommand, MainCommand, MainPort, SendDuringShutdown},
        sources::{ClockReader, ReadClockError},
    },
    persistence::{
        CheckpointCollection, Persistence, PersistenceOutcome, PersistenceResult, PersistenceState,
        QueueShutdown,
    },
    rules::registry::RegistryShell,
    store::Store,
};
use crossbeam_channel::Receiver;
use quartz_domain::capture::{MonoInstant, Timestamp};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(in crate::core::app) struct DatabaseLoop {
    pub(in crate::core::app) deadline_requests:
        Receiver<Vec<crate::core::app::deadlines::ProtocolDeadline>>,
    pub(in crate::core::app) selfreg: SelfregRuntime,
    pub(in crate::core::app) selfreg_requests: Receiver<crate::core::app::SelfregRequest>,
    // Release any active read snapshot before closing the writer connection.
    pub(in crate::core::app) runner: crate::query::runner::QueryRunner,
    pub(in crate::core::app) store: Store,
    pub(in crate::core::app) registry: RegistryShell,
    pub(in crate::core::app) capture: CaptureCommitCoordinator,
    pub(in crate::core::app) user_writes: Receiver<crate::persistence::dispatch::WriteCommand>,
    pub(in crate::core::app) queries: Receiver<crate::query::dispatch::QueryCommand>,
    pub(in crate::core::app) versions: crate::query::versions::VersionPublisher,
    pub(in crate::core::app) main: MainPort,
    pub(in crate::core::app) clock: Arc<dyn ClockReader>,
    pub(in crate::core::app) maintenance: MaintenanceScheduler,
}
pub(super) enum DatabaseInput {
    Deadlines(Vec<crate::core::app::deadlines::ProtocolDeadline>),
    Selfreg(crate::core::app::SelfregRequest),
    Write(Option<DatabaseCommand>),
    Query(crate::query::dispatch::QueryCommand),
    UserWrite(crate::persistence::dispatch::WriteCommand),
    Versions(crate::query::versions::VersionCommand),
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
    fn publish(&mut self, result: PersistenceResult) -> Result<(), RunDatabaseLoopError> {
        let (selfreg, mut database) = self.selfreg_parts();
        CaptureCommitCoordinator::publish(selfreg, &mut database, result)
    }
    fn flush_and_publish(&mut self, now: Timestamp) -> Result<(), RunDatabaseLoopError> {
        let (selfreg, mut database) = self.selfreg_parts();
        database.flush_and_publish(selfreg, now)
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

    pub(super) fn user_write_executor(&mut self) -> UserWriteExecutor<'_> {
        let (selfreg, maintenance, database) = self.database_parts();
        UserWriteExecutor {
            selfreg,
            maintenance,
            database,
        }
    }
    pub(super) fn write_command(
        &mut self,
        command: crate::persistence::dispatch::WriteCommand,
    ) -> Result<(), RunDatabaseLoopError> {
        self.user_write_executor().write_command(command)
    }
    pub(super) fn version_command(
        &mut self,
        command: crate::query::versions::VersionCommand,
    ) -> Result<(), RunDatabaseLoopError> {
        self.user_write_executor().version_command(command)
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
            let startup_purged = {
                let (selfreg, maintenance, mut database) = self.database_parts();
                maintenance.run_startup_if_ready(selfreg, &mut database)?
            };
            if startup_purged {
                continue;
            }
            match self.wait_for_input()? {
                DatabaseInput::Deadlines(deadlines) => self.deadline_commands(deadlines)?,
                DatabaseInput::Selfreg(request) => self.selfreg_command(request)?,
                DatabaseInput::Write(command) => {
                    if let DatabaseProgress::Ended = self.handle_command(command)? {
                        return Ok(());
                    }
                }
                DatabaseInput::Query(command) => {
                    self.runner
                        .start(&mut self.store, command, &self.registry, || {
                            #[cfg(windows)]
                            {
                                crate::platform::windows::locale::UserLocale::read()
                                    .map(|locale| locale.first_day_of_week)
                                    .map_err(|_| ())
                            }
                            #[cfg(not(windows))]
                            Err(())
                        })
                        .map_err(|source| RunDatabaseLoopError::Query { source })?;
                }
                DatabaseInput::Versions(command) => self.version_command(command)?,
                DatabaseInput::UserWrite(command) => self.write_command(command)?,
            }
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
        let wait = match self.capture.persistence.next_deadline() {
            Some(deadline) => self.wait_duration(deadline)?,
            None => Duration::MAX,
        };
        crossbeam_channel::select_biased! {
            recv(self.capture.writes) -> command => command.map(|command| DatabaseInput::Write(Some(command))).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.user_writes) -> command => command.map(DatabaseInput::UserWrite).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.versions.requests) -> command => command.map(DatabaseInput::Versions).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.deadline_requests) -> deadlines => deadlines.map(DatabaseInput::Deadlines).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.selfreg_requests) -> request => request.map(DatabaseInput::Selfreg).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.queries) -> command => match command { Ok(command) => Ok(DatabaseInput::Query(command)), Err(_) => self.wait_for_writes() },
            default(wait) => Ok(DatabaseInput::Write(None)),
        }
    }
    fn wait_for_writes(&self) -> Result<DatabaseInput, RunDatabaseLoopError> {
        let wait = match self.capture.persistence.next_deadline() {
            Some(deadline) => self.wait_duration(deadline)?,
            None => Duration::MAX,
        };
        crossbeam_channel::select_biased! {
            recv(self.capture.writes) -> command => command.map(|command| DatabaseInput::Write(Some(command))).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.user_writes) -> command => command.map(DatabaseInput::UserWrite).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.versions.requests) -> command => command.map(DatabaseInput::Versions).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.deadline_requests) -> deadlines => deadlines.map(DatabaseInput::Deadlines).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.selfreg_requests) -> request => request.map(DatabaseInput::Selfreg).map_err(|_| RunDatabaseLoopError::Receive),
            default(wait) => Ok(DatabaseInput::Write(None)),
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
            Some(DatabaseCommand::Registry { command, reply }) => self
                .user_write_executor()
                .registry_command(*command, reply)?,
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
