use quartz_schema::browser::BrowserKind;

use super::ManageBrowserHostsError;

/// Raw state of a browser's Native Messaging host registry key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryHostEntry {
    /// The `dev.4o3f.quartz` registry key does not exist.
    Absent,
    /// The registry key exists, but its default value is absent or not a valid `REG_SZ`.
    WithoutStringValue,
    /// The registry key exists with the given default `REG_SZ` string value.
    Value(String),
}

/// Low-level platform registration access for browser Native Messaging host keys.
pub trait BrowserHostRegistry: Send + Sync {
    /// Reads the default string value of `browser`'s Native Messaging host key.
    fn read_default_value(
        &self,
        browser: BrowserKind,
    ) -> Result<RegistryHostEntry, ManageBrowserHostsError>;
    /// Creates or opens `browser`'s Native Messaging host key and sets its default value.
    fn write_default_value(
        &self,
        browser: BrowserKind,
        manifest_path: &str,
    ) -> Result<(), ManageBrowserHostsError>;
}
