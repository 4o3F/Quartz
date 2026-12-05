use crate::store::{
    capture::test_support::{at, metadata},
    capture::*,
    data::test_support::open_test_store,
    identifiers::{ColumnName, TableName},
    schema::capture_runs,
};
use diesel::prelude::*;
use quartz_domain::capture::*;
use quartz_types::WindowsSessionId;

#[test]
fn execute_errors_identify_unknown_keys_and_integer_values() {
    let (_directory, _data_directory, mut store) = open_test_store();
    let mut keys = CaptureKeys::default();
    let metadata = metadata();
    let missing = RowId::from_persisted(999);
    let error = store
        .capture_transaction(&mut keys, &metadata, |capture| {
            capture.execute_writes(
                RunId::new(1),
                &[CaptureWrite::CloseInterval {
                    id: missing,
                    at: at(1),
                    reason: IntervalEndReason::Switch,
                }],
            )
        })
        .expect_err("unknown key");
    assert!(
        matches!(error, ExecuteCaptureBatchError::MissingKey { run, key: LogicalKey::Interval(key) } if run == RunId::new(1) && key == missing)
    );
    let error = store
        .capture_transaction(&mut keys, &metadata, |capture| {
            capture.execute_writes(
                RunId::new(u64::MAX),
                &[CaptureWrite::OpenRun {
                    run: RunId::new(u64::MAX),
                    at: at(1),
                }],
            )
        })
        .expect_err("oversized run identifier");
    let ExecuteCaptureBatchError::Integer { field, value, .. } = error else {
        panic!("expected integer error: {error:?}");
    };
    assert_eq!(field.table, TableName::of(capture_runs::table));
    assert_eq!(field.column, ColumnName::of(capture_runs::id));
    assert_eq!(value, u128::from(u64::MAX));
}

#[test]
fn windows_session_identifier_preserves_the_entire_u32_range() {
    let (_directory, _data_directory, mut store) = open_test_store();
    let mut keys = CaptureKeys::default();
    let metadata = RunMetadata {
        win_session_id: WindowsSessionId::new(u32::MAX),
        ..metadata()
    };
    store
        .capture_transaction(&mut keys, &metadata, |capture| {
            capture.execute_writes(
                RunId::new(2),
                &[CaptureWrite::OpenRun {
                    run: RunId::new(2),
                    at: at(1),
                }],
            )
        })
        .expect("persist full Windows session identifier");
    let stored = capture_runs::table
        .filter(capture_runs::id.eq(2_i64))
        .select(capture_runs::win_session_id)
        .first::<i64>(&mut store.writer)
        .expect("session column");
    assert_eq!(stored, i64::from(u32::MAX));
}

#[test]
fn startup_warns_and_ignores_removed_browser_context_deadline_without_decoding_it() {
    use crate::store::settings::SettingKey;
    let log = tempfile::NamedTempFile::new().expect("isolated log");
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(log.reopen().expect("log writer")))
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let (_directory, _data_directory, mut store) = open_test_store();
        crate::store::settings::Settings::new(&mut store.writer)
            .corrupt(
                SettingKey::RemovedPrivacyContextDeadline,
                "obsolete, not a timestamp",
            )
            .expect("obsolete deadline");
        crate::store::settings::Settings::new(&mut store.writer)
            .put_deadline(SchedulerKind::Idle, at(123).utc)
            .expect("idle deadline");
        let mut keys = CaptureKeys::default();
        let metadata = metadata();
        let startup = store
            .recover_capture(&mut keys, &metadata)
            .expect("obsolete deadline permits startup");
        assert_eq!(startup.deadlines.len(), 1);
        assert_eq!(
            startup.deadlines.first().expect("fixture element 0").owner,
            SchedulerKind::Idle
        );
        assert_eq!(
            startup.deadlines.first().expect("fixture element 0").at,
            at(123).utc
        );
    });
    let logged = std::fs::read_to_string(log.path()).expect("read warning");
    assert!(logged.contains("WARN"));
    assert!(logged.contains("ignoring persisted deadline for removed browser-context deferral"));
    assert!(logged.contains(SettingKey::RemovedPrivacyContextDeadline.as_str()));
    assert!(!logged.contains("obsolete, not a timestamp"));
}
