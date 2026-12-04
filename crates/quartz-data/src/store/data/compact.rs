//! Database compaction and WAL truncation.

use super::files::{FileKind, measure_database_bytes};
use crate::store::{Store, raw::ConnectionSql};
use quartz_protocol::data::DataCompactResponse;
use snafu::{ResultExt, Snafu};
use std::path::PathBuf;

#[derive(Debug, Snafu)]
#[snafu(module(compact_database_error))]
pub enum CompactDatabaseError {
    #[snafu(display("could not inspect database file {}: {source}", path.display()))]
    ReadDatabaseMetadata {
        path: PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("could not inspect WAL file {}: {source}", path.display()))]
    ReadWalMetadata {
        path: PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("could not vacuum database: {source}"))]
    Vacuum { source: diesel::result::Error },
    #[snafu(display("could not truncate WAL after vacuum: {source}"))]
    Checkpoint { source: diesel::result::Error },
}

fn map_compact_size_error(
    (path, source, kind): (PathBuf, std::io::Error, FileKind),
) -> CompactDatabaseError {
    match kind {
        FileKind::Main => CompactDatabaseError::ReadDatabaseMetadata { path, source },
        FileKind::Wal => CompactDatabaseError::ReadWalMetadata { path, source },
    }
}

impl Store {
    /// Runs `VACUUM` then `PRAGMA wal_checkpoint(TRUNCATE)` on the write connection.
    pub fn compact(&mut self) -> Result<DataCompactResponse, CompactDatabaseError> {
        let before_bytes =
            measure_database_bytes(&self.directory).map_err(map_compact_size_error)?;
        ConnectionSql::new(&mut self.writer)
            .vacuum()
            .context(compact_database_error::VacuumSnafu)?;
        let truncated = ConnectionSql::new(&mut self.writer)
            .checkpoint()
            .context(compact_database_error::CheckpointSnafu)?;
        if !truncated {
            tracing::warn!("WAL truncation after compact was blocked by an active reader");
        }
        let after_bytes =
            measure_database_bytes(&self.directory).map_err(map_compact_size_error)?;
        tracing::debug!(before_bytes, after_bytes, "compacted database");
        Ok(DataCompactResponse {
            before_bytes,
            after_bytes,
        })
    }
}
