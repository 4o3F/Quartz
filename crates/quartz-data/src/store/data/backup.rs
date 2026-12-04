//! Manual backup naming and creation through SQLite VACUUM INTO.

use crate::store::{BackupName, Store, raw::ConnectionSql};
use quartz_domain::capture::UtcInstant;
use quartz_protocol::data::{BackupEntry, BackupKind};
use snafu::{OptionExt, ResultExt, Snafu};
use std::{fs, path::PathBuf};

/// Exact ASCII length of `YYYYMMDDTHHMMSSZ` in manual backup file names.
const MANUAL_TIMESTAMP_LEN: usize = 16;

#[derive(Debug, Snafu)]
#[snafu(module(create_manual_backup_error))]
pub enum CreateManualBackupError {
    #[snafu(display("backup timestamp cannot be represented as a UTC calendar instant"))]
    InvalidTimestamp,
    #[snafu(display("backup path is not valid Unicode"))]
    InvalidPath,
    #[snafu(display("could not create backups directory: {source}"))]
    CreateBackupDirectory { source: std::io::Error },
    #[snafu(display("could not inspect backup target {}: {source}", path.display()))]
    CheckBackupTarget {
        path: PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("manual backup already exists: {}", path.display()))]
    AlreadyExists { path: PathBuf },
    #[snafu(display("could not write manual backup {}: {source}", path.display()))]
    ExecuteBackup {
        path: PathBuf,
        source: diesel::result::Error,
    },
    #[snafu(display("could not inspect written backup {}: {source}", path.display()))]
    ReadBackupMetadata {
        path: PathBuf,
        source: std::io::Error,
    },
}

#[derive(Debug, PartialEq, Eq)]
struct ManualBackupName {
    file_name: String,
    created_utc_ms: i64,
}

impl ManualBackupName {
    fn from_instant(now: UtcInstant) -> Result<Self, CreateManualBackupError> {
        let utc = now.get().to_zoned_datetime(jiff::tz::TimeZone::UTC);
        if !(0..=9999).contains(&utc.year()) {
            return Err(CreateManualBackupError::InvalidTimestamp);
        }
        let file_name = format!(
            "manual-{:04}{:02}{:02}T{:02}{:02}{:02}Z.db",
            utc.year(),
            utc.month(),
            utc.day(),
            utc.hour(),
            utc.minute(),
            utc.second()
        );
        let parsed = Self::parse(&file_name).ok_or(CreateManualBackupError::InvalidTimestamp)?;
        Ok(parsed)
    }

    fn parse(name: &str) -> Option<Self> {
        let body = name.strip_prefix("manual-")?.strip_suffix(".db")?;
        if body.len() != MANUAL_TIMESTAMP_LEN || !body.is_ascii() {
            return None;
        }
        let bytes = body.as_bytes();
        if bytes[8] != b'T' || bytes[15] != b'Z' {
            return None;
        }
        if !bytes[..8].iter().all(u8::is_ascii_digit)
            || !bytes[9..15].iter().all(u8::is_ascii_digit)
        {
            return None;
        }
        let iso = format!(
            "{}-{}-{}T{}:{}:{}Z",
            &body[0..4],
            &body[4..6],
            &body[6..8],
            &body[9..11],
            &body[11..13],
            &body[13..15]
        );
        let timestamp: jiff::Timestamp = iso.parse().ok()?;
        Some(Self {
            file_name: name.to_owned(),
            created_utc_ms: timestamp.as_millisecond(),
        })
    }
}

pub(super) fn classify_backup(file_name: &str) -> Option<(BackupKind, i64)> {
    if let Some(migration) = BackupName::parse(file_name) {
        return Some((BackupKind::Migration, migration.timestamp));
    }
    if let Some(manual) = ManualBackupName::parse(file_name) {
        return Some((BackupKind::Manual, manual.created_utc_ms));
    }
    None
}

impl Store {
    /// Writes `backups/manual-<UTC yyyymmddThhmmssZ>.db` via `VACUUM INTO` without overwriting.
    pub fn create_manual_backup(
        &mut self,
        now: UtcInstant,
    ) -> Result<BackupEntry, CreateManualBackupError> {
        let name = ManualBackupName::from_instant(now)?;
        let backups_dir = self.directory.backups();
        fs::create_dir_all(&backups_dir)
            .context(create_manual_backup_error::CreateBackupDirectorySnafu)?;
        let target = backups_dir.join(&name.file_name);
        if target
            .try_exists()
            .context(create_manual_backup_error::CheckBackupTargetSnafu { path: &target })?
        {
            return Err(CreateManualBackupError::AlreadyExists { path: target });
        }
        let target_str = target
            .to_str()
            .context(create_manual_backup_error::InvalidPathSnafu)?;
        ConnectionSql::new(&mut self.writer)
            .backup(target_str)
            .context(create_manual_backup_error::ExecuteBackupSnafu { path: &target })?;
        let bytes = fs::metadata(&target)
            .context(create_manual_backup_error::ReadBackupMetadataSnafu { path: &target })?
            .len();
        tracing::debug!(backup = %target.display(), bytes, "created manual database backup");
        Ok(BackupEntry {
            file_name: name.file_name,
            bytes,
            created_utc_ms: name.created_utc_ms,
            kind: BackupKind::Manual,
        })
    }
}
