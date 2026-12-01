//! Startup failures shared by the command line and UI.

use serde::{Deserialize, Serialize};
use snafu::Snafu;
use std::{fmt, path::PathBuf};

/// Stable startup failure codes shared by argv and the future pipe protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(strum::VariantArray, strum::IntoStaticStr, strum::EnumString)]
#[strum(serialize_all = "snake_case", parse_err_ty = ParseCoreErrorCodeError, parse_err_fn = parse_core_error_code)]
pub enum CoreErrorCode {
    /// The database contains migrations unknown to this program.
    NewerDatabase,
    /// A migration failed after a consistent backup was created.
    MigrationFailed,
    /// Another Windows session holds the data-directory lock.
    OtherSession,
    /// Core startup failed for another reason.
    CoreStartFailed,
}

impl fmt::Display for CoreErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str((*self).into())
    }
}

/// The command line of the `quartz` executable, shared so that recovery instructions shown by the
/// UI name the commands the CLI accepts.
pub mod cli {
    /// The executable name.
    pub const PROGRAM: &str = "quartz";
    /// The subcommand that replaces the database with a migration backup.
    pub const RESTORE_BACKUP: &str = "restore-backup";
    /// The flag confirming that a restore discards records written after the backup.
    pub const CONFIRM: &str = "--yes";
}

/// An argv error code is not recognized by this program.
#[derive(Debug, Snafu)]
#[snafu(display("unknown core error code"))]
pub struct ParseCoreErrorCodeError;

fn parse_core_error_code(_: &str) -> ParseCoreErrorCodeError {
    ParseCoreErrorCodeError
}

/// Optional diagnostic values from the component that observed the failure.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreDiagnostics {
    /// Signed child-process exit status; Windows exception bits are preserved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migration_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migration_to: Option<String>,
    /// The unknown migration identifier found in the database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_version: Option<String>,
    /// The last migration embedded in this executable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supported_version: Option<String>,
    /// SQLite user_version, separate from the Diesel migration identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_version: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
}

/// A core failure and structured recovery paths, without presentation text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreError {
    /// Determines the UI's localized presentation.
    pub code: CoreErrorCode,
    /// Available migration backups; migration failure carries its exact backup here.
    #[serde(default)]
    pub backup_paths: Vec<PathBuf>,
    #[serde(flatten)]
    pub diagnostics: CoreDiagnostics,
}
impl CoreError {
    /// Creates a failure payload without translating or inspecting its paths.
    #[must_use]
    pub fn new(code: CoreErrorCode, backup_paths: Vec<PathBuf>) -> Self {
        Self {
            code,
            backup_paths,
            diagnostics: CoreDiagnostics::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_codes_round_trip_through_argv_and_json() {
        for (code, text) in [
            (CoreErrorCode::NewerDatabase, "newer_database"),
            (CoreErrorCode::MigrationFailed, "migration_failed"),
            (CoreErrorCode::OtherSession, "other_session"),
            (CoreErrorCode::CoreStartFailed, "core_start_failed"),
        ] {
            assert_eq!(code.to_string(), text);
            assert_eq!(
                text.parse::<CoreErrorCode>().expect("known argv code"),
                code
            );
            assert_eq!(
                serde_json::to_string(&code).expect("serialize code"),
                format!("\"{text}\"")
            );
            assert_eq!(
                serde_json::from_str::<CoreErrorCode>(&format!("\"{text}\""))
                    .expect("deserialize code"),
                code
            );
        }
        for unknown in ["", "newer-database", "unknown", "1"] {
            assert!(unknown.parse::<CoreErrorCode>().is_err());
        }
    }
    #[test]
    fn optional_diagnostics_accept_old_payloads_and_round_trip_real_values() {
        let old: CoreError =
            serde_json::from_str(r#"{"code":"core_start_failed"}"#).expect("old startup error");
        assert_eq!(old.diagnostics, CoreDiagnostics::default());
        let mut error = old;
        error.diagnostics = CoreDiagnostics {
            exit_code: Some(i32::from_ne_bytes(0xC0000135_u32.to_ne_bytes())),
            migration_from: Some("14".into()),
            migration_to: Some("15".into()),
            database_version: Some("17".into()),
            supported_version: Some("15".into()),
            user_version: Some(17),
            session_id: Some(2),
            session_name: Some("lin@DESKTOP-Q7".into()),
        };
        let encoded = serde_json::to_value(&error).expect("encode");
        assert_eq!(encoded["session_id"], 2);
        assert_eq!(encoded["migration_from"], "14");
        assert_eq!(
            serde_json::from_value::<CoreError>(encoded).expect("decode"),
            error
        );
    }

    #[test]
    fn recovery_paths_are_separate_structured_fields() {
        let error = CoreError::new(
            CoreErrorCode::MigrationFailed,
            vec![PathBuf::from("C:/数据目录/backup with spaces.db")],
        );
        let json = serde_json::to_string(&error).expect("serialize failure");
        assert_eq!(
            serde_json::from_str::<CoreError>(&json).expect("deserialize failure"),
            error
        );
        assert!(
            serde_json::from_str::<CoreError>(r#"{"code":"other_session","future":true}"#)
                .expect("ignore future field")
                .backup_paths
                .is_empty()
        );
    }
}
