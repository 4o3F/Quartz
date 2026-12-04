//! Database file sizing shared by inspection and compaction.

use crate::DataDirectory;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn path_to_string(path: &Path) -> Option<String> {
    path.to_str().map(ToOwned::to_owned)
}

pub(super) fn measure_database_bytes(
    directory: &DataDirectory,
) -> Result<u64, (PathBuf, std::io::Error, FileKind)> {
    let database = directory.database();
    let main_bytes = fs::metadata(&database)
        .map_err(|source| (database, source, FileKind::Main))?
        .len();
    let wal = directory.database_wal();
    let wal_bytes = match fs::metadata(&wal) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(source) => return Err((wal, source, FileKind::Wal)),
    };
    Ok(main_bytes.saturating_add(wal_bytes))
}

#[derive(Debug, Clone, Copy)]
pub(super) enum FileKind {
    Main,
    Wal,
}
