//! UI notification and autostart contracts shared by database admission and the application.

use crate::process_id::ProcessId;
use quartz_schema::settings::AutostartEnabled;
use snafu::Snafu;
use std::sync::Arc;

/// Typed failures when reading or updating the Windows autostart registration.
#[derive(Debug, Snafu)]
pub enum AccessAutostartError {
    #[snafu(display("could not resolve current executable path for autostart"))]
    ResolveExecutable { source: std::io::Error },
    #[snafu(display("current executable path is not valid UTF-8"))]
    EncodeExecutablePath,
    #[snafu(display("could not read autostart registry value"))]
    ReadRegistry {
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[snafu(display("could not write autostart registry value"))]
    WriteRegistry {
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[snafu(display("could not delete autostart registry value"))]
    DeleteRegistry {
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[snafu(display("autostart registry value length exceeds platform bounds"))]
    ConvertRegistryLength { source: std::num::TryFromIntError },
    #[snafu(display("autostart registry value is not valid UTF-16"))]
    DecodeRegistryValue { source: std::string::FromUtf16Error },
}

/// Core-facing autostart port injected via `PlatformPorts`.
pub trait AutostartPort: Send + Sync {
    /// Reads current autostart status directly from the registry.
    fn state(&self) -> Result<AutostartEnabled, AccessAutostartError>;
    /// Enables or disables autostart for the current executable and returns the new state.
    fn set(&self, desired: AutostartEnabled) -> Result<AutostartEnabled, AccessAutostartError>;
}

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
