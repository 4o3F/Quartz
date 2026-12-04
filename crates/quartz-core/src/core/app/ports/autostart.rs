//! Autostart contract shared by application and persistence.

use quartz_schema::settings::AutostartEnabled;
use snafu::Snafu;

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
