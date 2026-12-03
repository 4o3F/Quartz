use crate::tray_summary::TraySummary;
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Clone)]
pub struct SummaryPort {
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
    pub fn request(&self) {
        self.requests.send_replace(());
    }
    pub fn latest(&self) -> Option<Arc<TraySummary>> {
        self.latest.borrow().clone()
    }
}
#[derive(Clone)]
pub struct SummaryTask {
    pub(crate) requests: watch::Receiver<()>,
    pub(crate) published: watch::Sender<Option<Arc<TraySummary>>>,
    pub(crate) wake: Arc<dyn Fn() + Send + Sync>,
}
impl std::fmt::Debug for SummaryTask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SummaryTask")
            .field("requests", &self.requests)
            .field("published", &self.published)
            .finish_non_exhaustive()
    }
}
impl SummaryTask {
    pub fn channel(wake: Arc<dyn Fn() + Send + Sync>) -> SummaryChannel {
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
#[derive(Debug)]
pub struct SummaryChannel {
    pub port: SummaryPort,
    pub task: SummaryTask,
}
