use crate::tray_summary::TraySummary;
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Clone)]
pub(crate) struct SummaryPort {
    requests: watch::Sender<()>,
    latest: watch::Receiver<Option<Arc<TraySummary>>>,
}
impl std::fmt::Debug for SummaryPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SummaryPort").finish_non_exhaustive()
    }
}
impl SummaryPort {
    /// Coalesces requests and wakes the I/O task without awaiting a query.
    pub(crate) fn request(&self) {
        self.requests.send_replace(());
    }
    pub(crate) fn latest(&self) -> Option<Arc<TraySummary>> {
        self.latest.borrow().clone()
    }
}
#[derive(Clone)]
pub(crate) struct SummaryTask {
    pub(crate) requests: watch::Receiver<()>,
    pub(crate) published: watch::Sender<Option<Arc<TraySummary>>>,
    pub(crate) wake: Arc<dyn Fn() + Send + Sync>,
}
impl SummaryTask {
    pub(crate) fn channel(wake: Arc<dyn Fn() + Send + Sync>) -> SummaryChannel {
        let (requests, received) = watch::channel(());
        let (published, latest) = watch::channel(None);
        SummaryChannel {
            port: SummaryPort { requests, latest },
            task: Self {
                requests: received,
                published,
                wake,
            },
        }
    }
}
pub(crate) struct SummaryChannel {
    pub port: SummaryPort,
    pub task: SummaryTask,
}
