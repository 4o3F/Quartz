use super::selfreg_runtime::SelfregRuntime;
use crate::{
    core::{
        app::{
            DatabaseCommand, Feedback, MainCommand,
            database_loop::{DatabaseContext, RunDatabaseLoopError, ShutdownDatabaseError},
        },
        sources::ClockReader,
    },
    persistence::{
        CheckpointCollection, FlushProgress, FlushWritesError, Persistence, PersistenceResult,
        PersistenceState,
    },
    store::Store,
};
use crossbeam_channel::{Receiver, Sender};
use quartz_domain::capture::Timestamp;
use std::time::Instant;

pub(in crate::core::app) struct CaptureCommitCoordinator {
    pub(in crate::core::app) persistence: Persistence,
    pub(in crate::core::app) writes: Receiver<DatabaseCommand>,
    pub(in crate::core::app) feedback: Sender<Feedback>,
}

impl CaptureCommitCoordinator {
    pub(in crate::core::app) fn new(
        persistence: Persistence,
        writes: Receiver<DatabaseCommand>,
        feedback: Sender<Feedback>,
    ) -> Self {
        Self {
            persistence,
            writes,
            feedback,
        }
    }

    pub(in crate::core::app) fn flush_due(
        &mut self,
        store: &mut Store,
        clock: &dyn ClockReader,
        now: Timestamp,
    ) -> Result<Option<PersistenceResult>, RunDatabaseLoopError> {
        let checkpoints = Self::checkpoint_collection();
        if self.persistence.is_due(now) {
            self.persistence
                .flush_with_clock(store, now, checkpoints, || clock.read())
                .map(Some)
                .map_err(|source| RunDatabaseLoopError::Clock { source })
        } else {
            Ok(None)
        }
    }

    pub(in crate::core::app) fn rules_changed(&self) -> Result<(), RunDatabaseLoopError> {
        self.feedback
            .send(Feedback::RulesChanged)
            .map_err(|_| RunDatabaseLoopError::Feedback)
    }

    pub(in crate::core::app) fn acknowledge_shutdown(
        &self,
        deadline: Instant,
    ) -> Result<(), ShutdownDatabaseError> {
        self.feedback
            .send_deadline(Feedback::Ended, deadline)
            .map_err(|error| match error {
                crossbeam_channel::SendTimeoutError::Timeout(_) => ShutdownDatabaseError::Deadline,
                crossbeam_channel::SendTimeoutError::Disconnected(_) => {
                    ShutdownDatabaseError::Feedback
                }
            })
    }

    pub(in crate::core::app) fn publish(
        selfreg: &mut SelfregRuntime,
        database: &mut DatabaseContext<'_>,
        result: PersistenceResult,
    ) -> Result<(), RunDatabaseLoopError> {
        let advanced = selfreg.on_capture_committed(&result.feedback);
        Self::trace_commit_latency(database.clock.as_ref(), &result);
        database.publish_versions(selfreg)?;
        if let Some(error) = result.failure() {
            tracing::error!(%error, "capture write failed");
        }
        database
            .main
            .send(MainCommand::Persistence(result.state()))?;
        if !result.feedback.is_empty() {
            database
                .feedback
                .send(Feedback::Events(result.feedback))
                .map_err(|_| RunDatabaseLoopError::Feedback)?;
        }
        if advanced {
            selfreg.release_monitors(database)?;
        }
        Ok(())
    }
    pub(in crate::core::app) fn flush_and_publish(
        selfreg: &mut SelfregRuntime,
        database: &mut DatabaseContext<'_>,
        now: Timestamp,
    ) -> Result<(), RunDatabaseLoopError> {
        let checkpoints = Self::checkpoint_collection();
        let result = database
            .persistence
            .flush_with_clock(database.store, now, checkpoints, || database.clock.read())
            .map_err(|source| RunDatabaseLoopError::Clock { source })?;
        Self::ensure_progress(&result)
            .map_err(|source| RunDatabaseLoopError::Stalled { source })?;
        Self::publish(selfreg, database, result)
    }
    pub(in crate::core::app) fn ensure_progress(
        result: &PersistenceResult,
    ) -> Result<(), FlushWritesError> {
        match (result.state(), result.progress) {
            (PersistenceState::Buffered { .. }, FlushProgress::None) => Err(FlushWritesError),
            _ => Ok(()),
        }
    }
    pub(in crate::core::app) fn checkpoint_collection() -> CheckpointCollection {
        if tracing::enabled!(tracing::Level::DEBUG) {
            CheckpointCollection::Collect
        } else {
            CheckpointCollection::Skip
        }
    }

    pub(in crate::core::app) fn trace_commit_latency(
        clock: &dyn ClockReader,
        result: &PersistenceResult,
    ) {
        if !tracing::enabled!(tracing::Level::DEBUG) || result.checkpoints.is_empty() {
            return;
        }
        let committed = match clock.read() {
            Ok(at) => at.mono,
            Err(error) => {
                tracing::debug!(%error, "could not sample capture commit clock");
                return;
            }
        };
        for point in &result.checkpoints {
            match point.latency_at(committed) {
                Ok(elapsed) => tracing::debug!(
                    run = point.run.get(),
                    batch = point.batch.get(),
                    output_to_commit_ms = %elapsed.as_millis(),
                    confirmed_mono_ms = point.at.mono.get(),
                    commit_by_mono_ms = point.commit_by_mono.get(),
                    committed_mono_ms = committed.get(),
                    "capture batch committed"
                ),
                Err(error) => {
                    tracing::debug!(%error, "could not measure capture commit latency")
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::PersistenceOutcome;

    fn stalled_result() -> PersistenceResult {
        PersistenceResult {
            feedback: Vec::new(),
            effects: Vec::new(),
            outcome: PersistenceOutcome::Buffered { commands: 1 },
            progress: FlushProgress::None,
            checkpoints: Vec::new(),
        }
    }
    #[test]
    fn stalled_drain_cannot_continue_the_event_loop() {
        assert!(CaptureCommitCoordinator::ensure_progress(&stalled_result()).is_err());
        let mut committed = stalled_result();
        committed.progress = FlushProgress::Committed { commands: 1 };
        assert!(CaptureCommitCoordinator::ensure_progress(&committed).is_ok());
    }
}
