//! Core IPC sessions, registry and outbox actors, snapshots, and command clients.

pub(crate) mod browser;
pub(crate) mod client;
pub(crate) mod connection;
pub(crate) mod outbox;
pub(crate) mod registry;
pub(crate) mod selfreg;
mod session;
#[cfg(test)]
pub(crate) use session::Action;
#[cfg(test)]
pub(crate) use session::test_support;
pub(crate) mod summary;

#[cfg(test)]
pub(crate) use crate::persistence::dispatch::WriteChannel;

use crate::ProcessId;
#[cfg(test)]
pub(crate) use crate::core::app::ports::QueueUiError;
pub(crate) use crate::core::app::ports::status::{BrowserStreamsHandle, PublishedStatus};
pub(crate) use crate::core::app::ports::timed::TimedCommand;
pub(crate) use crate::core::app::ports::{Services, UiCommand, UiPort};
#[cfg(test)]
pub(crate) use crate::core::app::ports::{status::StatusPublisher, timed::TimedPolicyPort};
pub use session::{AllowedRoles, ConnectionSession};

/// Starts the registry and summary task on the current I/O runtime.
pub fn start_registry(services: &Services) -> registry::RegistryHandle {
    services
        .summary
        .clone()
        .start(services.queries.clone(), services.versions.clone());
    registry::RegistryHandle::start_with_selfreg(
        services.status.clone(),
        services.versions.clone(),
        services.ui.clone(),
        services.browser_streams.clone(),
        services.browser.clone(),
        services.selfreg.clone(),
    )
}

pub use client::print_status;
pub use connection::{Connection, ConnectionTimeouts};
pub use outbox::OutboxHandle;
pub use registry::{QueueRegistryError, RegistryHandle, UiPeer};
