use std::sync::atomic::Ordering;

use quartz_schema::{
    browser_hosts::{BrowserHostConnection, BrowserHostsStatusResponse},
    status::BrowserStream,
};

use super::{
    BrowserHostFs, BrowserHostRegistry, BrowserHostsPort, BrowserHostsStatusFuture,
    ManageBrowserHostsError, NativeHostManager,
};

#[derive(Debug)]
pub(super) struct StatusSnapshot {
    pub(super) generation: u64,
    pub(super) response: Option<BrowserHostsStatusResponse>,
}

impl<R: BrowserHostRegistry, F: BrowserHostFs> BrowserHostsPort for NativeHostManager<R, F> {
    fn register_all(&self) {
        self.register();
        self.refresh_status();
    }
    fn run_background(&self, stop: crossbeam_channel::Receiver<()>) {
        self.register_all();
        loop {
            crossbeam_channel::select_biased! {
                recv(stop) -> _ => return,
                recv(self.refresh_requests) -> request => {
                    if request.is_err() { return; }
                    self.refresh_status();
                }
            }
        }
    }
    fn refresh_status(&self) {
        let _guard = self
            .serialize_ops
            .lock()
            .expect("browser host manager lock");
        let generation = self.refresh_generation.load(Ordering::Acquire);
        let response = match self.collect_status() {
            Ok(status) => Some(status),
            Err(error) => {
                tracing::error!(%error, "could not refresh browser host status");
                None
            }
        };
        self.snapshot.send_replace(StatusSnapshot {
            generation,
            response,
        });
    }
    fn status(&self, streams: Vec<BrowserStream>) -> BrowserHostsStatusFuture<'_> {
        Box::pin(async move {
            let mut snapshot = self.snapshot.subscribe();
            let generation = self.refresh_generation.fetch_add(1, Ordering::AcqRel) + 1;
            let _ = self.refresh.try_send(());
            // A refresh already in progress must not satisfy a newer request.
            let mut response = snapshot
                .wait_for(|snapshot| snapshot.generation >= generation)
                .await
                .map_err(|_| ManageBrowserHostsError::StatusUnavailable)?
                .response
                .clone()
                .ok_or(ManageBrowserHostsError::StatusUnavailable)?;
            for host in &mut response.hosts {
                host.connected = if streams.iter().any(|stream| stream.browser == host.browser) {
                    BrowserHostConnection::Connected
                } else {
                    BrowserHostConnection::Disconnected
                };
            }
            Ok(response)
        })
    }
}
