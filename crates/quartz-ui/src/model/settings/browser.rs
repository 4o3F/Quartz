//! Browser host status and live connection updates.

use quartz_schema as wire;

use super::{RequestState, SettingsEffect, SettingsGeneration};
use crate::request::LoadDataError;

/// Load state of `browser_hosts.status`.
#[derive(Debug)]
pub(crate) enum BrowserHostsLoadState {
    Loading,
    Ready(Vec<wire::browser_hosts::BrowserHostEntry>),
    Failed(LoadDataError),
}

/// User-facing status label category for a browser Native Messaging host row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BrowserHostDisplayStatus {
    Connected,
    NotConnected,
    NeedsRepair,
    HostMissing,
}

/// Derived read-only UI status for one browser host row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BrowserHostPresentation {
    pub(crate) browser: wire::browser::BrowserKind,
    pub(crate) status: BrowserHostDisplayStatus,
}

/// Maps a wire [`wire::browser_hosts::BrowserHostEntry`] to its displayed status.
#[must_use]
pub(crate) const fn browser_host_presentation(
    entry: wire::browser_hosts::BrowserHostEntry,
) -> BrowserHostPresentation {
    let status = match (entry.registration, entry.connected) {
        (wire::browser_hosts::BrowserHostRegistration::HostMissing, _) => {
            BrowserHostDisplayStatus::HostMissing
        }
        (wire::browser_hosts::BrowserHostRegistration::NeedsRepair, _) => {
            BrowserHostDisplayStatus::NeedsRepair
        }
        (
            wire::browser_hosts::BrowserHostRegistration::Registered,
            wire::browser_hosts::BrowserHostConnection::Connected,
        ) => BrowserHostDisplayStatus::Connected,
        (
            wire::browser_hosts::BrowserHostRegistration::Registered,
            wire::browser_hosts::BrowserHostConnection::Disconnected,
        ) => BrowserHostDisplayStatus::NotConnected,
    };
    BrowserHostPresentation {
        browser: entry.browser,
        status,
    }
}

#[derive(Debug)]
pub(super) struct BrowserHosts {
    browser_hosts: RequestState<BrowserHostsLoadState>,
}

impl BrowserHosts {
    pub(super) fn new() -> Self {
        Self {
            browser_hosts: RequestState {
                state: BrowserHostsLoadState::Loading,
                generation: SettingsGeneration::default(),
            },
        }
    }

    /// Current load state of `browser_hosts.status`.
    #[must_use]
    pub(super) const fn browser_hosts(&self) -> &BrowserHostsLoadState {
        &self.browser_hosts.state
    }

    /// Requests fresh `browser_hosts.status` metadata for the Browser card.
    #[must_use]
    pub(super) fn load_browser_hosts(&mut self) -> SettingsEffect {
        self.browser_hosts.generation = self.browser_hosts.generation.next();
        if !matches!(self.browser_hosts.state, BrowserHostsLoadState::Ready(_)) {
            self.browser_hosts.state = BrowserHostsLoadState::Loading;
        }
        SettingsEffect::LoadBrowserHosts {
            generation: self.browser_hosts.generation,
        }
    }

    /// Applies the reply from `browser_hosts.status`, dropping stale generations.
    pub(super) fn apply_browser_hosts_loaded(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::browser_hosts::BrowserHostsStatusResponse, LoadDataError>,
    ) {
        if !self.browser_hosts.generation.accepts(generation) {
            return;
        }
        match result {
            Ok(response) => {
                self.browser_hosts.state = BrowserHostsLoadState::Ready(response.hosts);
            }
            Err(error) => {
                if !matches!(self.browser_hosts.state, BrowserHostsLoadState::Ready(_)) {
                    self.browser_hosts.state = BrowserHostsLoadState::Failed(error);
                }
            }
        }
    }

    /// Keeps per-browser live connection flags synchronized with `StateSnapshot` pushes.
    pub(super) fn sync_browser_streams(&mut self, streams: &[wire::status::BrowserStream]) {
        if let BrowserHostsLoadState::Ready(hosts) = &mut self.browser_hosts.state {
            for host in hosts {
                host.connected = if streams.iter().any(|stream| stream.browser == host.browser) {
                    wire::browser_hosts::BrowserHostConnection::Connected
                } else {
                    wire::browser_hosts::BrowserHostConnection::Disconnected
                };
            }
        }
    }
}
