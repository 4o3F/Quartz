use super::selfreg_runtime::SelfregRuntime;
use crate::{
    core::app::{
        COMMIT_HEADROOM,
        database_loop::{DatabaseContext, RunDatabaseLoopError},
    },
    persistence::{PersistenceState, dispatch::WriteRequest},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Tracks whether the one-shot startup title-retention purge has executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::core::app) enum StartupPurge {
    Pending,
    Done,
}

pub(in crate::core::app) struct MaintenanceScheduler {
    startup_purge: StartupPurge,
    title_purge_queued: Arc<AtomicBool>,
}

impl MaintenanceScheduler {
    pub(in crate::core::app) fn new(
        startup_purge: StartupPurge,
        title_purge_queued: Arc<AtomicBool>,
    ) -> Self {
        Self {
            startup_purge,
            title_purge_queued,
        }
    }

    pub(in crate::core::app) fn on_write(&self, request: &WriteRequest) {
        if matches!(request, WriteRequest::PurgeExpiredTitles) {
            self.title_purge_queued.store(false, Ordering::Release);
        }
    }

    pub(in crate::core::app) fn run_startup_if_ready(
        &mut self,
        selfreg: &mut SelfregRuntime,
        database: &mut DatabaseContext<'_>,
    ) -> Result<bool, RunDatabaseLoopError> {
        if self.startup_purge == StartupPurge::Pending
            && database.persistence.state() == PersistenceState::Ready
        {
            self.startup_purge = StartupPurge::Done;
            Self::run_startup_title_purge(selfreg, database)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn run_startup_title_purge(
        selfreg: &mut SelfregRuntime,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        let now = match database.now() {
            Ok(now) => now,
            Err(error) => {
                tracing::warn!(%error, "could not read clock for startup title retention purge");
                return Ok(());
            }
        };
        database.store.limit_write_wait(COMMIT_HEADROOM);
        let result =
            crate::persistence::data::purge_expired_titles_for_store(database.store, now.utc);
        database.store.limit_write_wait(Duration::MAX);
        match result {
            Ok(_) => database.publish_versions(selfreg)?,
            Err(error) => {
                tracing::error!(%error, "startup title retention purge failed");
            }
        }
        Ok(())
    }
}
