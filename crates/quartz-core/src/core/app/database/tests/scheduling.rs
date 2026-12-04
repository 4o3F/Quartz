use super::super::scheduler::{DatabaseInput, DrainProgress};
use super::Fixture;
use crate::{
    core::{
        app::COMMIT_HEADROOM,
        sources::{ClockReader, ReadClockError},
    },
    persistence::CheckpointCollection,
};
use quartz_domain::capture::Timestamp;
use std::{sync::Arc, time::Duration};

#[test]
fn slow_failure_uses_completion_clock_and_leaves_other_channels_serviceable() {
    use quartz_data::store::capture::test_support::{Inspection, at};
    use quartz_domain::capture::{
        CaptureCore, CaptureEvent, CaptureInput, RunId, SessionStatus, StopChange, StopReason,
    };
    struct TransactionClock {
        reads: std::sync::atomic::AtomicUsize,
    }
    impl ClockReader for TransactionClock {
        fn read(&self) -> Result<Timestamp, ReadClockError> {
            Ok(at(
                if self
                    .reads
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                    == 0
                {
                    1000
                } else {
                    3000
                },
            ))
        }
    }
    let mut fixture = Fixture::new();
    let mut started = CaptureCore::start(RunId::new(1), at(0)).expect("capture");
    let _ = fixture
        .database
        .capture
        .persistence
        .accept(started.step.into_parts(RunId::new(1)), at(0));
    let initial = fixture.database.capture.persistence.flush(
        &mut fixture.database.store,
        at(0),
        CheckpointCollection::Skip,
    );
    assert!(initial.failure().is_none());
    let ready = started
        .core
        .step(CaptureInput {
            at: at(0),
            rules: fixture.database.registry.snapshots().load(),
            event: CaptureEvent::Session(SessionStatus::Ready(Default::default())),
        })
        .expect("session");
    let _ = fixture
        .database
        .capture
        .persistence
        .accept(ready.into_parts(RunId::new(1)), at(0));
    let initial = fixture.database.capture.persistence.flush(
        &mut fixture.database.store,
        at(0),
        CheckpointCollection::Skip,
    );
    assert!(initial.failure().is_none());
    let stopped = started
        .core
        .step(CaptureInput {
            at: at(1),
            rules: fixture.database.registry.snapshots().load(),
            event: CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
        })
        .expect("stopped boundary");
    let _ = fixture
        .database
        .capture
        .persistence
        .accept(stopped.into_parts(RunId::new(1)), at(1));
    fixture.database.capture.writes = crossbeam_channel::never();
    let mut inspection = Inspection::open(fixture._directory.path());
    inspection.inject_write_failure();
    fixture.database.clock = Arc::new(TransactionClock {
        reads: Default::default(),
    });
    assert!(
        matches!(fixture.database.drain_ready(), Ok(DrainProgress::Waiting)),
        "failure must return to channel servicing"
    );
    assert_eq!(
        fixture.database.capture.persistence.next_deadline(),
        Some(at(3100).mono)
    );
    assert!(
        !fixture.database.capture.persistence.is_due(at(3000)),
        "no back-to-back failure retries"
    );
    let writes = crate::ipc::WriteChannel::new();
    let mut response = writes
        .port
        .submit(crate::persistence::dispatch::WriteRequest::BumpMetadata {
            outcome: crate::persistence::dispatch::TestCommit::Commit,
        })
        .expect("admit user write");
    fixture
        .database
        .write_command(writes.receiver.try_recv().expect("write"))
        .expect("service write");
    assert_eq!(
        response
            .try_recv()
            .expect("prompt reply")
            .expect_err("failed persistence is busy")
            .kind,
        quartz_protocol::ErrorKind::Busy
    );
    let queries = crate::persistence::query_dispatch::QueryChannel::new();
    fixture.database.queries = queries.receiver;
    let reply = queries
        .port
        .submit_rule_read(quartz_data::rules::read::ReadRequest::Tree(
            quartz_schema::rules::RuleSetsTreeRequest {
                kind: quartz_schema::rules::AuthoredRuleKind::Privacy,
            },
        ))
        .expect("admit read");
    let DatabaseInput::Query(command) = fixture
        .database
        .wait_for_input()
        .expect("read remains serviceable")
    else {
        panic!("query must precede future retry");
    };
    fixture
        .database
        .query_command(command)
        .expect("service read");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("reply runtime");
    runtime
        .block_on(reply.receive())
        .expect("read-only rule query still completes");
    inspection.restore_writes();
}

#[test]
fn commit_wait_reserves_headroom_and_never_waits_past_the_deadline() {
    let fixture = Fixture::new();
    let now = fixture.database.now().expect("scripted clock");
    let deadline = now
        .mono
        .checked_add(quartz_domain::capture::limits::BATCH_WAIT)
        .expect("commit deadline");
    assert_eq!(
        fixture
            .database
            .wait_duration(deadline)
            .expect("commit wait"),
        quartz_domain::capture::limits::BATCH_WAIT - COMMIT_HEADROOM
    );
    assert_eq!(
        fixture
            .database
            .wait_duration(now.mono)
            .expect("due commit"),
        Duration::ZERO
    );
    let near_deadline = now
        .mono
        .checked_add(COMMIT_HEADROOM - Duration::from_millis(1))
        .expect("near deadline");
    assert_eq!(
        fixture
            .database
            .wait_duration(near_deadline)
            .expect("headroom already reached"),
        Duration::ZERO
    );
}

#[test]
fn disconnected_query_input_still_waits_for_capture_deadline() {
    use crate::core::app::database::tests::TestClock;
    use quartz_data::store::capture::test_support::at;
    use quartz_domain::capture::{CaptureCore, RunId};

    let mut fixture = Fixture::new();
    let database = &mut fixture.database;
    let run = RunId::new(1);
    let started = CaptureCore::start(run, at(0)).expect("capture");
    let _ = database
        .capture
        .persistence
        .accept(started.step.into_parts(run), at(0));
    database.clock = Arc::new(TestClock(at(10_000)));
    database.capture.writes = crossbeam_channel::never();
    let (sender, queries) = crossbeam_channel::bounded(1);
    database.queries = queries;
    drop(sender);
    assert!(matches!(
        database.wait_for_input().expect("capture deadline"),
        DatabaseInput::Write(None)
    ));
}
