use super::SelfregRuntime;
use crate::{
    core::app::{
        COMMIT_HEADROOM,
        database::{context::DatabaseContext, error::RunDatabaseLoopError},
    },
    persistence::dispatch::{
        CompleteWriteError, WriteChange, WriteCommit, WriteEffects, WriteResponse,
    },
};
use quartz_domain::capture::CaptureEvent;

pub(in crate::core::app::database) struct CaptureProgress {
    advanced: bool,
}

impl SelfregRuntime {
    pub(in crate::core::app::database) fn before_capture_publication(
        &mut self,
        feedback: &[CaptureEvent],
    ) -> CaptureProgress {
        CaptureProgress {
            advanced: self.on_capture_committed(feedback),
        }
    }

    pub(in crate::core::app::database) fn after_capture_feedback(
        &mut self,
        progress: CaptureProgress,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        if progress.advanced {
            self.release_monitors(database)?;
        }
        Ok(())
    }

    pub(in crate::core::app::database) fn write_committed(
        &mut self,
        commit: WriteCommit,
        database: &mut DatabaseContext<'_>,
    ) {
        if matches!(commit.change, WriteChange::DataDeleted)
            && let Err(error) =
                database.with_write_wait(COMMIT_HEADROOM, |database| self.on_data_deleted(database))
        {
            tracing::error!(?error, "selfreg rebuild after committed deletion failed");
            self.defer_rebuild(database);
        }
        if matches!(commit.effects, WriteEffects::RewriteFacts) {
            self.invalidate_focus_previews();
        }
    }

    pub(in crate::core::app::database) fn after_version_publication(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) {
        if let Err(error) = self.refresh_monitoring(database) {
            tracing::error!(%error, "selfreg refresh after version publication failed");
            self.defer_rebuild(database);
        }
    }

    fn defer_rebuild(&mut self, database: &mut DatabaseContext<'_>) {
        // sync_selfreg reloads the persisted state before the next selfreg request.
        self.selfreg = None;
        database.persistence.disable_monitor_evidence();
    }

    pub(in crate::core::app::database) fn after_write_notification(
        &mut self,
        commit: WriteCommit,
        result: &Result<WriteResponse, CompleteWriteError>,
        database: &mut DatabaseContext<'_>,
    ) {
        if let WriteChange::SettingsChanged { hotkeys_changed } = commit.change {
            let notification = self.sync_selfreg(database).and_then(|()| {
                if hotkeys_changed && result.is_ok() {
                    self.on_hotkeys_changed(database)
                } else {
                    Ok(())
                }
            });
            if let Err(error) = notification {
                tracing::error!(%error, "selfreg notification after committed write failed");
                self.defer_rebuild(database);
            }
        }
    }
}
