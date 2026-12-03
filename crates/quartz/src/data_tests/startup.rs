use crate::data_directory::DataDirectory;
use quartz_data::store::{OpenStoreError, StartupStoreFailure, migrations};
use std::path::PathBuf;
#[test]
fn startup_failure_preserves_versions_and_backup_through_the_ui_report() {
    assert!(matches!(
        OpenStoreError::NewerDatabase {
            version: "future".into(),
            supported: "current".into(),
            user_version: 0,
        }
        .startup_failure(),
        StartupStoreFailure::NewerDatabase {
            version: "future",
            supported: "current",
            user_version: 0
        }
    ));
    let backup = PathBuf::from("migration-backup.db");
    let error = OpenStoreError::Migrate {
        backup: backup.clone(),
        from_version: "14".into(),
        to_version: "15".into(),
        source: Box::new(migrations::ApplyMigrationError::UnregisteredSql),
    };
    let StartupStoreFailure::MigrationFailed {
        backup: actual,
        from_version: "14",
        to_version: "15",
    } = error.startup_failure()
    else {
        panic!("expected migration recovery information");
    };
    assert_eq!(actual, backup);
    let temporary = tempfile::tempdir().expect("isolated startup directory");
    let directory = DataDirectory::new(temporary.path());
    let report = crate::core::app::StartCoreError::OpenStore {
        source: Box::new(error),
        directory: directory.clone(),
    }
    .report();
    assert_eq!(
        report.code,
        quartz_protocol::startup_error::CoreErrorCode::MigrationFailed
    );
    assert_eq!(report.diagnostics.migration_from.as_deref(), Some("14"));
    assert_eq!(report.diagnostics.migration_to.as_deref(), Some("15"));
    assert_eq!(report.backup_paths, vec![backup]);
    let report = crate::core::app::StartCoreError::OpenStore {
        source: Box::new(OpenStoreError::NewerDatabase {
            version: "future".into(),
            supported: "current".into(),
            user_version: 17,
        }),
        directory,
    }
    .report();
    assert_eq!(
        report.diagnostics.database_version.as_deref(),
        Some("future")
    );
    assert_eq!(
        report.diagnostics.supported_version.as_deref(),
        Some("current")
    );
    assert_eq!(report.diagnostics.user_version, Some(17));
    assert!(matches!(
        OpenStoreError::InvalidPath.startup_failure(),
        StartupStoreFailure::Other
    ));
}
