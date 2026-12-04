//! Storage paths, sizes, and recognized backup inventory.

use super::{
    backup::classify_backup,
    files::{FileKind, measure_database_bytes, path_to_string},
};
use crate::store::Store;
use quartz_protocol::data::{BackupEntry, DataInfoResponse};
use snafu::{OptionExt, ResultExt, Snafu};
use std::{fs, path::PathBuf};

#[derive(Debug, Snafu)]
#[snafu(module(read_data_info_error))]
pub enum ReadDataInfoError {
    #[snafu(display("storage path is not valid Unicode"))]
    InvalidPath,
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
    #[snafu(display("could not list backups directory: {source}"))]
    ReadBackupsDirectory { source: std::io::Error },
    #[snafu(display("could not read backup directory entry: {source}"))]
    ReadBackupEntry { source: std::io::Error },
    #[snafu(display("could not inspect backup entry {}: {source}", path.display()))]
    InspectBackupEntry {
        path: PathBuf,
        source: std::io::Error,
    },
}

fn map_info_size_error(
    (path, source, kind): (PathBuf, std::io::Error, FileKind),
) -> ReadDataInfoError {
    match kind {
        FileKind::Main => ReadDataInfoError::ReadDatabaseMetadata { path, source },
        FileKind::Wal => ReadDataInfoError::ReadWalMetadata { path, source },
    }
}

impl Store {
    /// Returns storage paths, main + `-wal` size, and recognized backups sorted newest first.
    pub fn data_info(&self) -> Result<DataInfoResponse, ReadDataInfoError> {
        let database = self.directory.database();
        let logs = self.directory.logs();
        let backups_dir = self.directory.backups();
        let database_path =
            path_to_string(&database).context(read_data_info_error::InvalidPathSnafu)?;
        let logs_path = path_to_string(&logs).context(read_data_info_error::InvalidPathSnafu)?;
        let backups_path =
            path_to_string(&backups_dir).context(read_data_info_error::InvalidPathSnafu)?;
        let database_bytes =
            measure_database_bytes(&self.directory).map_err(map_info_size_error)?;
        let mut backups = Vec::new();
        match fs::read_dir(&backups_dir) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry.context(read_data_info_error::ReadBackupEntrySnafu)?;
                    let path = entry.path();
                    if !entry
                        .file_type()
                        .context(read_data_info_error::InspectBackupEntrySnafu { path: &path })?
                        .is_file()
                    {
                        continue;
                    }
                    let Some(file_name) = entry.file_name().to_str().map(ToOwned::to_owned) else {
                        continue;
                    };
                    let Some((kind, created_utc_ms)) = classify_backup(&file_name) else {
                        continue;
                    };
                    let bytes = entry
                        .metadata()
                        .context(read_data_info_error::InspectBackupEntrySnafu { path: &path })?
                        .len();
                    backups.push(BackupEntry {
                        file_name,
                        bytes,
                        created_utc_ms,
                        kind,
                    });
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(ReadDataInfoError::ReadBackupsDirectory { source }),
        }
        backups.sort_by(|left, right| {
            right
                .created_utc_ms
                .cmp(&left.created_utc_ms)
                .then_with(|| left.file_name.cmp(&right.file_name))
        });
        Ok(DataInfoResponse {
            database_path,
            database_bytes,
            logs_path,
            backups_path,
            backups,
        })
    }
}
