//! Same-thread dispatch of committed writes, before their dependent replies.

use super::{
    capture_commit::CaptureCommitCoordinator, context::DatabaseContext,
    error::RunDatabaseLoopError, selfreg_runtime::SelfregRuntime,
};
use crate::{
    core::app::{Feedback, MainCommand, ports::UiCommand},
    persistence::{
        PersistenceResult, PersistenceState,
        dispatch::{PreparedSettings, WriteChange, WriteCommit, WriteEffects, WriteResponse},
    },
};

pub(super) enum CommitEvent<'commit> {
    CaptureCommitted(&'commit mut PersistenceResult),
    VersionsChanged,
    UserWrite {
        commit: WriteCommit,
        result: &'commit mut Result<WriteResponse, quartz_protocol::ProtocolError>,
        settings: Option<&'commit PreparedSettings>,
    },
}

pub(super) fn dispatch_commit(
    event: CommitEvent<'_>,
    selfreg: &mut SelfregRuntime,
    database: &mut DatabaseContext<'_>,
) -> Result<(), RunDatabaseLoopError> {
    match event {
        CommitEvent::VersionsChanged => {
            if database.publish_versions()? {
                selfreg.after_version_publication(database)?;
            }
        }
        CommitEvent::CaptureCommitted(result) => {
            let progress = selfreg.before_capture_publication(&result.feedback);
            CaptureCommitCoordinator::trace_commit_latency(database.clock.as_ref(), result);
            dispatch_commit(CommitEvent::VersionsChanged, selfreg, database)?;
            if let Some(error) = result.failure() {
                tracing::error!(%error, "capture write failed");
            }
            database
                .main
                .send(MainCommand::Persistence(result.state()))?;
            if !result.feedback.is_empty() {
                database
                    .feedback
                    .send(Feedback::Events(std::mem::take(&mut result.feedback)))
                    .map_err(|_| RunDatabaseLoopError::Feedback)?;
            }
            selfreg.after_capture_feedback(progress, database)?;
        }
        CommitEvent::UserWrite {
            commit,
            result,
            settings,
        } => {
            if let Err(error) = selfreg.before_write_publication(commit, database) {
                *result = Err(error);
                return Ok(());
            }
            if !matches!(commit.effects, WriteEffects::None) {
                dispatch_commit(CommitEvent::VersionsChanged, selfreg, database)?;
            }
            selfreg.after_write_publication(commit, database)?;
            if matches!(commit.change, WriteChange::RulesChanged) {
                database.rules_changed()?;
            }
            if matches!(commit.change, WriteChange::SettingsChanged { .. })
                && let Ok(WriteResponse::Settings(response)) = result
                && let Some(ports) = settings
                && let Err(error) = (ports.notify)(UiCommand::SettingsChanged(response.effective))
            {
                tracing::error!(%error, "could not notify main thread of committed settings");
                *result = Err(quartz_protocol::ProtocolError::new(
                    quartz_protocol::ErrorKind::Internal,
                ));
            }
            selfreg.after_write_notification(commit, result, database)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum WriteAdmission {
    User,
    Selfreg,
}

/// Drain one capture transaction at a time so shutdown is checked between commits.
pub(super) fn flush_before_write(
    selfreg: &mut SelfregRuntime,
    database: &mut DatabaseContext<'_>,
    admission: WriteAdmission,
) -> Result<bool, RunDatabaseLoopError> {
    loop {
        if (matches!(admission, WriteAdmission::Selfreg) && database.main.sender.is_stopped())
            || database.persistence.writer().shutdown().is_some()
            || matches!(
                database.persistence.state(),
                PersistenceState::Failed { .. }
            )
        {
            return Ok(false);
        }
        if database.persistence.state() == PersistenceState::Ready {
            return Ok(true);
        }
        let now = database
            .now()
            .map_err(|source| RunDatabaseLoopError::Clock { source })?;
        let mut result = database.flush_capture(now)?;
        dispatch_commit(
            CommitEvent::CaptureCommitted(&mut result),
            selfreg,
            database,
        )?;
    }
}
