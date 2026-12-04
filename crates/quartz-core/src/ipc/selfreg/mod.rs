//! Self-regulation IPC decoding, port dispatch, and typed response wrapping.

pub mod focus;
pub mod policy;
mod reply;
mod routing;
pub mod signal;

pub use crate::core::app::selfreg::calls::ReadRequest;
#[cfg(any(test, feature = "test-support"))]
pub use crate::core::app::selfreg::calls::view;
use crate::core::app::selfreg::calls::{bad, error};
pub(super) use reply::PendingCall;
pub use routing::IpcCall;

#[cfg(test)]
mod tests;
