//! Single-writer rule management and immutable evaluation snapshots.

pub mod registry;
pub mod selfreg;

pub mod read;

pub mod write;

mod diagnostic;

/// Maximum encoded JSON bytes for rule diagnostics and mutation responses (200 KiB, 04 §6.3.1, §6.3.3).
pub const MAX_RULE_RESPONSE_BYTES: usize = 200 * 1024;
