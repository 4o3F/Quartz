use super::SelfregRuntime;
use crate::{
    core::app::{
        COMMIT_HEADROOM,
        database::{context::DatabaseContext, error::RunDatabaseLoopError},
    },
    persistence::dispatch::{WriteChange, WriteCommit, WriteEffects, WriteResponse},
};
use quartz_domain::capture::CaptureEvent;
use quartz_protocol::ProtocolError;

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

    pub(in crate::core::app::database) fn before_write_publication(
        &mut self,
        commit: WriteCommit,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), ProtocolError> {
        if matches!(commit.change, WriteChange::DataDeleted) {
            database.with_write_wait(COMMIT_HEADROOM, |database| self.on_data_deleted(database))?;
        }
        if matches!(commit.effects, WriteEffects::RewriteFacts) {
            self.invalidate_focus_previews();
        }
        Ok(())
    }

    pub(in crate::core::app::database) fn after_version_publication(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        self.refresh_monitoring(database)
    }

    pub(in crate::core::app::database) fn after_write_publication(
        &mut self,
        commit: WriteCommit,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        if matches!(commit.change, WriteChange::RulesChanged) {
            self.refresh_monitoring(database)?;
        }
        Ok(())
    }

    pub(in crate::core::app::database) fn after_write_notification(
        &mut self,
        commit: WriteCommit,
        result: &Result<WriteResponse, ProtocolError>,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        if let WriteChange::SettingsChanged { hotkeys_changed } = commit.change {
            self.sync_selfreg(database)?;
            if hotkeys_changed && result.is_ok() {
                self.on_hotkeys_changed(database)?;
            }
        }
        Ok(())
    }
}
