use super::{Fixture, TestClock};
use crate::{core::app::MainCommand, persistence::PersistenceState};
use quartz_domain::capture::{MonoInstant, Timestamp, UtcInstant};
use std::sync::Arc;

#[test]
fn user_write_flushes_capture_before_commit_and_reply() {
    use crate::persistence::dispatch::{TestCommit, WriteChannel, WriteRequest};
    use quartz_domain::capture::{CaptureCore, RunId};
    let mut fixture = Fixture::new();
    let at = fixture.database.now().expect("clock");
    let run = RunId::new(1);
    let started = CaptureCore::start(run, at).expect("capture");
    let _ = fixture
        .database
        .capture
        .persistence
        .accept(started.step.into_parts(run), at);
    assert!(matches!(
        fixture.database.capture.persistence.state(),
        PersistenceState::Buffered { .. }
    ));
    let channel = WriteChannel::new();
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let notify = Arc::clone(&wakes);
    let port = channel
        .port
        .with_completion_wake(Arc::new(move |succeeded| {
            assert!(succeeded, "committed write completion");
            notify.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }));
    let received = port
        .submit(WriteRequest::BumpMetadata {
            outcome: TestCommit::Commit,
        })
        .expect("admit write");
    fixture
        .database
        .write_command(channel.receiver.try_recv().expect("queued write"))
        .expect("dispatch write");
    assert_eq!(
        wakes.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "wake main after reply"
    );
    received
        .blocking_recv()
        .expect("reply channel")
        .expect("committed");
    assert_eq!(
        fixture.database.capture.persistence.state(),
        PersistenceState::Ready,
        "capture commits before user reply"
    );
    assert!(matches!(
        fixture
            ._commands
            .try_recv()
            .expect("capture commit published"),
        MainCommand::Persistence(PersistenceState::Ready)
    ));
}

#[test]
fn platform_write_completion_reports_commit_failure_and_shutdown_through_a_full_main_queue() {
    use crate::{
        core::app::coordinator::WriteKind,
        persistence::dispatch::{TestCommit, WriteChannel, WriteRequest},
    };

    for (kind, outcome, shutdown, succeeded) in [
        (WriteKind::Annotation, TestCommit::Commit, false, true),
        (WriteKind::Annotation, TestCommit::Rollback, false, false),
        (WriteKind::Annotation, TestCommit::Commit, true, false),
        (WriteKind::Chain, TestCommit::Commit, false, true),
        (WriteKind::Chain, TestCommit::Rollback, false, false),
        (WriteKind::Chain, TestCommit::Commit, true, false),
    ] {
        let mut fixture = Fixture::new();
        if shutdown {
            let request = fixture
                .shutdown_request(std::time::Instant::now() + crate::core::app::SHUTDOWN_TIMEOUT);
            fixture
                .database
                .capture
                .persistence
                .writer()
                .finish(request);
        }
        fixture
            .database
            .main
            .send(MainCommand::PolicyChanged)
            .expect("fill ordinary queue");
        let main = fixture.database.main.clone();
        let channel = WriteChannel::new();
        let port = channel
            .port
            .with_completion_wake(Arc::new(move |succeeded| {
                main.send(MainCommand::WriteCompleted { kind, succeeded })
                    .expect("reserved completion slot");
            }));
        // Platform writes use the main command instead of retaining the oneshot receiver.
        drop(
            port.submit(WriteRequest::BumpMetadata { outcome })
                .expect("admit platform write"),
        );
        fixture
            .database
            .write_command(channel.receiver.try_recv().expect("queued write"))
            .expect("dispatch platform write");
        assert!(matches!(
            fixture
                ._commands
                .try_recv()
                .expect("ordinary notification retained"),
            MainCommand::PolicyChanged
        ));
        assert!(
            matches!(fixture._commands.try_recv().expect("completion"), MainCommand::WriteCompleted { kind: actual_kind, succeeded: actual_succeeded } if actual_kind == kind && actual_succeeded == succeeded)
        );
        assert!(fixture._commands.is_empty(), "one completion per write");
    }
}

#[test]
fn data_ops_execute_over_ipc_and_delete_publishes_version_updates() {
    use quartz_domain::capture::limits::UTC_DAY_MS;
    use quartz_protocol::{
        ErrorKind, Op,
        data::{
            BackupEntry, BackupKind, DataCompactResponse, DataDeleteRangeResponse, DataInfoResponse,
        },
    };
    let mut fixture = Fixture::new();
    // 1970-01-04T12:00:00Z ensures 1970-01-01..1970-01-03 is fully finished in any time zone.
    fixture.database.clock = Arc::new(TestClock(Timestamp {
        utc: UtcInstant::try_from(3 * UTC_DAY_MS + 12 * 3_600_000).expect("clock"),
        mono: MonoInstant::from_millis(0),
    }));
    fixture.subscribe_category_day();

    let annotation = serde_json::json!({
        "entities": [{
            "uuid": "00000000-0000-4000-8000-000000000321",
            "kind": "note",
            "start_utc_ms": UTC_DAY_MS - 3_600_000,
            "end_utc_ms": UTC_DAY_MS + 3_600_000,
            "label": "boundary note"
        }]
    });
    fixture
        .ipc(Op::AnnotationsCreate, annotation)
        .expect("create boundary note");
    fixture.assert_category_publication();

    let backup: BackupEntry = serde_json::from_value(
        fixture
            .ipc(Op::DataBackup, serde_json::json!({}))
            .expect("manual backup"),
    )
    .expect("backup response");
    assert_eq!(backup.kind, BackupKind::Manual);
    assert_eq!(backup.file_name, "manual-19700104T120000Z.db");
    assert_eq!(
        fixture
            .ipc(Op::DataBackup, serde_json::json!({}))
            .expect_err("duplicate manual backup refused")
            .kind,
        ErrorKind::BackupExists
    );

    let info: DataInfoResponse = serde_json::from_value(
        fixture
            .ipc(Op::DataInfo, serde_json::json!({}))
            .expect("data info"),
    )
    .expect("info response");
    assert!(info.database_bytes > 0);
    assert!(info.backups.contains(&backup));

    let deleted: DataDeleteRangeResponse = serde_json::from_value(
        fixture
            .ipc(
                Op::DataDeleteRange,
                serde_json::json!({"start_date": "1970-01-01", "end_date": "1970-01-03"}),
            )
            .expect("delete range"),
    )
    .expect("delete response");
    assert_eq!(deleted.deleted_ms, 0);
    assert!(!deleted.versions.0.is_empty());
    fixture.assert_category_publication();

    assert_eq!(
        fixture
            .ipc(
                Op::DataDeleteRange,
                serde_json::json!({"start_date": "1970-01-04", "end_date": "1970-01-06"}),
            )
            .expect_err("today/future cannot be deleted")
            .kind,
        ErrorKind::BadRequest
    );

    let compact: DataCompactResponse = serde_json::from_value(
        fixture
            .ipc(Op::DataCompact, serde_json::json!({}))
            .expect("compact"),
    )
    .expect("compact response");
    assert!(compact.before_bytes > 0);
    assert!(compact.after_bytes > 0);
}
