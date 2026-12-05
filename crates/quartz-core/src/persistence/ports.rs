//! UI notification contracts shared by database admission and the application.

use crate::process_id::ProcessId;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ConnectionId(u64);
impl ConnectionId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub const fn for_test(value: u64) -> Self {
        Self::new(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiCommand {
    Open,
    Hidden {
        connection: ConnectionId,
    },
    FirstFrame {
        connection: ConnectionId,
    },
    Registered {
        connection: ConnectionId,
        pid: ProcessId,
        state: quartz_schema::UiState,
        registered_at: std::time::Instant,
    },
    Unregistered {
        connection: ConnectionId,
    },
    SettingsChanged(quartz_schema::settings::EffectiveUiSettings),
}
/// Non-blocking delivery to the main thread; failure closes or rejects the request.
pub type UiPort = Arc<dyn Fn(UiCommand) -> Result<(), QueueUiError> + Send + Sync>;

#[derive(Debug, snafu::Snafu)]
#[snafu(display("main-thread UI queue is unavailable"))]
pub struct QueueUiError;
