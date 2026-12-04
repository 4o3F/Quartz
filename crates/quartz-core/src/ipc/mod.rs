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

impl Services {
    pub fn start_registry(&self) -> registry::RegistryHandle {
        if let Some(task) = &self.summary {
            task.clone()
                .start(self.queries.clone(), self.versions.clone());
        }
        registry::RegistryHandle::start_with_selfreg(
            self.status.clone(),
            self.versions.clone(),
            self.ui.clone(),
            self.browser_streams.clone(),
            self.browser.clone(),
            self.selfreg.clone(),
        )
    }
}
