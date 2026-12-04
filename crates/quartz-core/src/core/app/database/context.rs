use super::{capture_commit::CaptureCommitCoordinator, error::RunDatabaseLoopError};
use crate::{
    core::{
        app::{COMMIT_HEADROOM, Feedback, MainCommand, MainPort},
        sources::{ClockReader, ReadClockError},
    },
    persistence::{Persistence, PersistenceState},
};
use crossbeam_channel::Sender;
use quartz_data::{rules::registry::RegistryShell, store::Store};
use quartz_domain::capture::{MonoInstant, Timestamp};
use std::{sync::Arc, time::Duration};

pub(super) fn wait_duration(
    clock: &dyn ClockReader,
    persistence: &Persistence,
    deadline: MonoInstant,
) -> Result<Duration, RunDatabaseLoopError> {
    let now = clock
        .read()
        .map_err(|source| RunDatabaseLoopError::Clock { source })?;
    let remaining = Duration::from_millis(deadline.get().saturating_sub(now.mono.get()));
    Ok(match persistence.state() {
        PersistenceState::Failed { .. } => remaining,
        _ => remaining.saturating_sub(COMMIT_HEADROOM),
    })
}

pub(super) struct DatabaseContext<'database> {
    pub(super) store: &'database mut Store,
    pub(super) registry: &'database mut RegistryShell,
    pub(super) persistence: &'database mut Persistence,
    pub(super) runner: &'database mut crate::persistence::query_runner::QueryRunner,
    pub(super) versions: &'database mut crate::persistence::version_dispatch::VersionPublisher,
    pub(super) feedback: &'database Sender<Feedback>,
    pub(super) main: &'database MainPort,
    pub(super) clock: &'database Arc<dyn ClockReader>,
}

impl DatabaseContext<'_> {
    pub(super) fn with_write_wait<T>(
        &mut self,
        remaining: Duration,
        run: impl FnOnce(&mut DatabaseContext<'_>) -> T,
    ) -> T {
        let mut guard = crate::persistence::write_wait::WriteWaitGuard::new(self.store, remaining);
        run(&mut DatabaseContext {
            store: guard.store(),
            registry: self.registry,
            persistence: self.persistence,
            runner: self.runner,
            versions: self.versions,
            feedback: self.feedback,
            main: self.main,
            clock: self.clock,
        })
    }

    pub(super) fn rules_changed(&self) -> Result<(), RunDatabaseLoopError> {
        self.feedback
            .send(Feedback::RulesChanged)
            .map_err(|_| RunDatabaseLoopError::Feedback)
    }

    pub(super) fn publish_versions(&mut self) -> Result<bool, RunDatabaseLoopError> {
        let metadata_changed = self.store.has_committed_metadata();
        if metadata_changed {
            self.registry
                .refresh_category_references(self.store)
                .map_err(|source| RunDatabaseLoopError::RefreshReferences { source })?;
        }
        if let Some(offset) = self
            .versions
            .publish(self.store)
            .map_err(|source| RunDatabaseLoopError::Query { source })?
        {
            self.main.send(MainCommand::DayOffsetChanged { offset })?;
        }
        Ok(metadata_changed)
    }
    pub(super) fn flush_capture(
        &mut self,
        now: Timestamp,
    ) -> Result<crate::persistence::PersistenceResult, RunDatabaseLoopError> {
        CaptureCommitCoordinator::flush(self, now)
    }
    pub(super) fn now(&self) -> Result<Timestamp, ReadClockError> {
        self.clock.read()
    }
    pub(super) fn wait_duration(
        &self,
        deadline: MonoInstant,
    ) -> Result<Duration, RunDatabaseLoopError> {
        wait_duration(self.clock.as_ref(), self.persistence, deadline)
    }
}
