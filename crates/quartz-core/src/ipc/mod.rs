//! Core IPC sessions, registry and outbox actors, snapshots, and command clients.

pub mod browser;
pub mod client;
pub mod connection;
pub mod outbox;
pub mod registry;
#[cfg(any(test, feature = "test-support"))]
pub mod selfreg;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) mod selfreg;
mod session;
#[cfg(any(test, feature = "test-support"))]
pub use session::Action;
#[cfg(test)]
pub(crate) use session::test_support;
pub(crate) mod summary;

#[cfg(any(test, feature = "test-support"))]
pub use crate::persistence::dispatch::WriteChannel;

use crate::ProcessId;
#[cfg(any(test, feature = "test-support"))]
pub use crate::core::app::ports::QueueUiError;
pub use crate::core::app::ports::status::{BrowserStreamsHandle, PublishedStatus};
pub use crate::core::app::ports::timed::TimedCommand;
pub use crate::core::app::ports::{Services, UiCommand, UiPort};
#[cfg(any(test, feature = "test-support"))]
pub use crate::core::app::ports::{status::StatusPublisher, timed::TimedPolicyPort};
pub use session::{AllowedRoles, ConnectionSession};

/// Starts the registry and optional summary task on the current I/O runtime.
pub fn start_registry(services: &Services) -> registry::RegistryHandle {
    if let Some(task) = &services.summary {
        task.clone()
            .start(services.queries.clone(), services.versions.clone());
    }
    registry::RegistryHandle::start_with_selfreg(
        services.status.clone(),
        services.versions.clone(),
        services.ui.clone(),
        services.browser_streams.clone(),
        services.browser.clone(),
        services.selfreg.clone(),
    )
}
