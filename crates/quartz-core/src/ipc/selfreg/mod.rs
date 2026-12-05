//! Self-regulation IPC decoding, port dispatch, and typed response wrapping.

mod reply;
mod routing;

pub use crate::core::app::selfreg::calls::ReadRequest;
#[cfg(test)]
pub(crate) use crate::core::app::selfreg::view::projection as view;
pub(super) use reply::PendingCall;
pub use routing::IpcCall;

#[cfg(test)]
mod tests;
