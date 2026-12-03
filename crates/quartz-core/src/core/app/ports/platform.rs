//! Platform operations used by the database worker.

use super::super::CallPlatformPortError;
use crate::selfreg_external::crypto::CreateSecrets;
use quartz_protocol::state::LocaleSettings;
use std::sync::Arc;

/// Reads the current regional settings when a query needs the user's week start.
pub type LocaleSource =
    Arc<dyn Fn() -> Result<LocaleSettings, CallPlatformPortError> + Send + Sync>;

/// Operations transferred to the database thread during runtime startup.
pub struct DatabasePlatformPorts {
    pub locale: LocaleSource,
    pub secrets: CreateSecrets,
}
impl std::fmt::Debug for DatabasePlatformPorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatabasePlatformPorts")
            .finish_non_exhaustive()
    }
}
#[cfg(any(test, feature = "test-support"))]
impl DatabasePlatformPorts {
    /// Supplies deterministic regional settings and secrets without platform calls.
    pub fn for_test() -> Self {
        Self {
            locale: Arc::new(|| {
                Ok(LocaleSettings {
                    hour_cycle: quartz_protocol::state::HourCycle::H24,
                    first_day_of_week: quartz_protocol::state::Weekday::Monday,
                })
            }),
            secrets: Box::new(|| {
                Box::new(crate::selfreg_external::crypto::test_support::FakeSecrets::default())
            }),
        }
    }
}
