use std::{future::Future, pin::Pin};

use quartz_schema::{browser_hosts::BrowserHostsStatusResponse, status::BrowserStream};

use super::ManageBrowserHostsError;

/// Status response completed after the existing worker publishes a refreshed snapshot.
pub type BrowserHostsStatusFuture<'a> = Pin<
    Box<
        dyn Future<Output = Result<BrowserHostsStatusResponse, ManageBrowserHostsError>>
            + Send
            + 'a,
    >,
>;

/// Core-facing port for Native Messaging host startup registration and status inspection.
pub trait BrowserHostsPort: Send + Sync {
    /// Idempotently writes manifests and registration entries for all supported browsers on core startup.
    fn register_all(&self);
    /// Refreshes the disk and registry snapshot on the existing background worker.
    fn refresh_status(&self);
    /// Registers hosts and services coalesced status refreshes until the runtime closes `stop`.
    fn run_background(&self, stop: crossbeam_channel::Receiver<()>);
    /// Refreshes registration state on the existing worker and merges live connection state.
    fn status(&self, streams: Vec<BrowserStream>) -> BrowserHostsStatusFuture<'_>;
}
