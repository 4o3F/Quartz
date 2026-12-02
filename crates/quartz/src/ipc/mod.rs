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
pub(crate) mod summary;
mod timed;

#[cfg(test)]
pub(crate) use crate::persistence::dispatch::WriteChannel;

#[cfg(test)]
pub(crate) use crate::core::app::ports::QueueUiError;
pub(crate) use crate::core::app::ports::status::{BrowserStreamsHandle, PublishedStatus};
pub(crate) use crate::core::app::ports::timed::TimedCommand;
pub(crate) use crate::core::app::ports::{Services, UiCommand, UiPort};
#[cfg(test)]
pub(crate) use crate::core::app::ports::{status::StatusPublisher, timed::TimedPolicyPort};
pub(crate) use crate::process_id::ProcessId;
pub(crate) use session::{AllowedRoles, ConnectionSession};

impl Services {
    pub(crate) fn start_registry(&self) -> registry::RegistryHandle {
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
            self.writes.selfreg.clone(),
        )
    }
}
