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

fn is_recoverable(error: &RunDatabaseLoopError) -> bool {
    match error {
        RunDatabaseLoopError::Selfreg { source } => !matches!(
            source.as_ref(),
            crate::core::app::selfreg::Error::Clock { .. }
                | crate::core::app::selfreg::Error::ReadClock { .. }
        ),
        RunDatabaseLoopError::RefreshReferences { .. }
        | RunDatabaseLoopError::Clock { .. }
        | RunDatabaseLoopError::Receive
        | RunDatabaseLoopError::Publish { .. }
        | RunDatabaseLoopError::Feedback
        | RunDatabaseLoopError::Stalled { .. }
        | RunDatabaseLoopError::Query { .. }
        | RunDatabaseLoopError::Shutdown { .. }
        | RunDatabaseLoopError::Monitor { .. }
        | RunDatabaseLoopError::SelfregPublication => false,
    }
}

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
    ) -> Result<(), RunDatabaseLoopError> {
        if matches!(commit.change, WriteChange::DataDeleted) {
            let result = database
                .with_write_wait(COMMIT_HEADROOM, |database| self.on_data_deleted(database));
            self.recover_post_commit(result, database)?;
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
        let result = self.refresh_monitoring(database);
        self.recover_post_commit(result, database)
    }

    pub(super) fn recover_post_commit(
        &mut self,
        result: Result<(), RunDatabaseLoopError>,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        match result {
            Err(error) if is_recoverable(&error) => {
                tracing::error!(
                    ?error,
                    "selfreg synchronization deferred after committed write"
                );
                self.defer_rebuild(database)
            }
            result => result,
        }
    }

    fn defer_rebuild(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        self.selfreg = None;
        database.persistence.disable_monitor_evidence();
        while let Some(request) = self.deferred_monitors.pop_front() {
            let _ = request
                .reply
                .try_send(Err(crate::core::app::selfreg::Error::StaleMonitor));
        }
        let already_pending = std::mem::replace(&mut self.needs_sync, true);
        if !already_pending {
            self.monitor
                .publish(crate::core::app::MonitorPlan {
                    monitoring: None,
                    version: self.monitor_version,
                    snapshot: None,
                    deadlines: self.monitor_deadlines.clone(),
                })
                .map_err(|source| RunDatabaseLoopError::Monitor { source })?;
        }
        Ok(())
    }

    pub(in crate::core::app::database) fn after_write_notification(
        &mut self,
        commit: WriteCommit,
        result: &Result<WriteResponse, CompleteWriteError>,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        if let WriteChange::SettingsChanged { hotkeys_changed } = commit.change {
            let notification = self.sync_selfreg(database).and_then(|()| {
                if hotkeys_changed && result.is_ok() {
                    self.on_hotkeys_changed(database)
                } else {
                    Ok(())
                }
            });
            self.recover_post_commit(notification, database)?;
        }
        Ok(())
    }
}
