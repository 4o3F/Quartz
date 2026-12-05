//! Browser Native Messaging host manifest generation and registry management (05 §2.1).

mod error;
mod files;
mod manager;
mod manifest;
mod port;
mod refresh;
mod registry;
mod status;

pub use error::ManageBrowserHostsError;
pub use files::{BrowserHostFs, FilePresence, StdBrowserHostFs};
pub use manager::NativeHostManager;
pub use port::{BrowserHostsPort, BrowserHostsStatusFuture};
pub use registry::{BrowserHostRegistry, RegistryHostEntry};

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[cfg(test)]
mod tests;
