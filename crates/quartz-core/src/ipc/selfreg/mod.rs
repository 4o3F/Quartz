//! Self-regulation IPC decoding, port dispatch, and typed response wrapping.

mod reply;
mod routing;

pub use crate::core::app::selfreg::calls::ReadRequest;
use crate::core::app::selfreg::calls::error;
#[cfg(any(test, feature = "test-support"))]
pub use crate::core::app::selfreg::calls::view;
pub(super) use reply::PendingCall;
pub use routing::IpcCall;

#[cfg(test)]
mod tests;
