//! Same-thread dispatch of committed writes, before their dependent replies.

use super::{
    capture_commit::CaptureCommitCoordinator,
    context::DatabaseContext,
    error::RunDatabaseLoopError,
    selfreg_runtime::SelfregRuntime,
    user_write::{WriteCommit, WriteEffects},
};
use crate::{
    core::app::{Feedback, MainCommand, ports::UiCommand},
    persistence::{
        PersistenceResult, PersistenceState,
        dispatch::{PreparedSettings, WriteResponse},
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
                selfreg.refresh_monitoring(database)?;
            }
        }
        CommitEvent::CaptureCommitted(result) => {
            let advanced = selfreg.on_capture_committed(&result.feedback);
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
            if advanced {
                selfreg.release_monitors(database)?;
            }
        }
        CommitEvent::UserWrite {
            commit,
            result,
            settings,
        } => {
            // Deletion rebuilds selfreg before any version or preview publication.
            if matches!(result, Ok(WriteResponse::DataDeleteRange(_))) {
                database
                    .store
                    .limit_write_wait(crate::core::app::COMMIT_HEADROOM);
                let rebuilt = selfreg.on_data_deleted(database);
                database.store.limit_write_wait(std::time::Duration::MAX);
                if let Err(error) = rebuilt {
                    *result = Err(error);
                    return Ok(());
                }
            }
            if let Ok(WriteResponse::Settings(response)) = result
                && let Some(settings) = &mut response.selfreg
            {
                settings.hotkey_status = selfreg.hotkey_status();
            }
            if matches!(commit.effects, WriteEffects::RewriteFacts) {
                selfreg.invalidate_focus_previews();
            }
            if !matches!(commit.effects, WriteEffects::None) {
                dispatch_commit(CommitEvent::VersionsChanged, selfreg, database)?;
            }
            if matches!(result, Ok(WriteResponse::Rules(_))) {
                selfreg.refresh_monitoring(database)?;
                database.rules_changed()?;
            }
            if commit.settings_changed
                && let Ok(WriteResponse::Settings(response)) = result
                && let Some(ports) = settings
                && let Err(error) = (ports.notify)(UiCommand::SettingsChanged(response.effective))
            {
                tracing::error!(%error, "could not notify main thread of committed settings");
                *result = Err(quartz_protocol::ProtocolError::new(
                    quartz_protocol::ErrorKind::Internal,
                ));
            }
            if commit.settings_changed {
                selfreg.sync_selfreg(database)?;
                if commit.hotkeys_changed && result.is_ok() {
                    selfreg.on_hotkeys_changed(database)?;
                }
            }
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
