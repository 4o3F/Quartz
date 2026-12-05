mod adapters;
pub(crate) mod calls;
mod command;
mod error;
pub(in crate::core::app) mod port;
mod runtime;
mod snapshot;
#[cfg(any(test, feature = "test-support"))]
mod test_support;
mod view;

pub(crate) use adapters::external;
pub use adapters::{hotkeys, toast, tray};
pub use command::{
    CaptureBarrier, CaptureFactKind, Command, MonitorCandidate, MonitorTaskRef, Outcome,
    Publication, Receipt, Request,
};
pub use error::Error;
pub use runtime::Selfreg;
pub(crate) use runtime::{focus, monitor, policy};
pub use snapshot::Snapshot;
#[cfg(any(test, feature = "test-support"))]
pub use test_support::SelfregPortBuilder;
