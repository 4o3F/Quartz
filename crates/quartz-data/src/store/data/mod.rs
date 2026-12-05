//! Storage inspection, backups, compaction, retention, and atomic fact deletion.
mod backup;
mod compact;
mod delete_range;
mod files;
mod info;
mod retention;
pub use backup::CreateManualBackupError;
pub use compact::CompactDatabaseError;
pub use delete_range::{DeleteRangeError, DeleteRangeSummary, DeleteSubject};
pub use info::ReadDataInfoError;
pub use retention::{PurgeTitlesError, PurgeTitlesSummary};
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
mod tests;
