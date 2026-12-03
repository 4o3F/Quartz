//! Single-writer rule management and immutable evaluation snapshots.

pub mod registry;
pub mod selfreg;

pub mod read;

#[cfg(any(windows, test, feature = "test-support"))]
pub mod write;

#[cfg(any(windows, test, feature = "test-support"))]
mod diagnostic;

/// Maximum encoded JSON bytes for rule diagnostics and mutation responses (200 KiB, 04 §6.3.1, §6.3.3).
#[cfg(any(windows, test, feature = "test-support"))]
pub const MAX_RULE_RESPONSE_BYTES: usize = 200 * 1024;
