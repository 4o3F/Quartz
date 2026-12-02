use super::super::{error::ShutdownDatabaseError, scheduler::DatabaseProgress};
use super::{Fixture, stalled_result};
use crate::{
    core::app::{Feedback, MainCommand, SHUTDOWN_TIMEOUT},
    persistence::{PersistenceOutcome, PersistenceState},
};
use std::time::Instant;

#[test]
fn shutdown_acknowledges_capture_when_the_main_notification_queue_is_full() {
    let fixture = Fixture::new();
    fixture
        .database
        .main
        .send(MainCommand::PolicyChanged)
        .expect("saturate main queue");
    let mut result = stalled_result();
    result.outcome = PersistenceOutcome::Ready;
    assert!(matches!(
        fixture
            .database
            .settle_shutdown(result, Instant::now() + SHUTDOWN_TIMEOUT),
        Ok(DatabaseProgress::Ended)
    ));
    assert!(matches!(
        fixture
            ._feedback
            .try_recv()
            .expect("capture shutdown acknowledgement"),
        Feedback::Ended
    ));
}

#[test]
fn inconsistent_shutdown_plan_returns_stalled_after_one_attempt() {
    let mut fixture = Fixture::new();
    let request = fixture.shutdown_request(Instant::now() + SHUTDOWN_TIMEOUT);
    let mut attempts = 0;
    let result = fixture.database.flush_shutdown_with(request, |_, _, _, _| {
        attempts += 1;
        Ok(stalled_result())
    });
    assert!(matches!(result, Err(ShutdownDatabaseError::Stalled { .. })));
    assert_eq!(attempts, 1);
}
#[test]
fn shutdown_deadline_prevents_another_flush() {
    let mut fixture = Fixture::new();
    let request = fixture.shutdown_request(Instant::now());
    let result = fixture.database.flush_shutdown_with(request, |_, _, _, _| {
        panic!("expired shutdown cannot flush")
    });
    assert!(matches!(result, Err(ShutdownDatabaseError::Deadline)));
}
#[test]
fn shutdown_rejects_user_write_before_draining_capture() {
    use crate::persistence::dispatch::{TestCommit, WriteCommand, WriteRequest};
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
    let request = fixture.shutdown_request(Instant::now() + SHUTDOWN_TIMEOUT);
    fixture
        .database
        .capture
        .persistence
        .writer()
        .finish(request);
    let (reply, received) = tokio::sync::oneshot::channel();
    fixture
        .database
        .write_command(WriteCommand {
            completion: None,
            settings: None,
            request: WriteRequest::BumpMetadata {
                outcome: TestCommit::Commit,
            },
            reply,
        })
        .expect("reject write");
    assert_eq!(
        received
            .blocking_recv()
            .expect("reply")
            .expect_err("shutdown wins")
            .kind,
        quartz_protocol::ErrorKind::Busy
    );
    assert!(
        matches!(
            fixture.database.capture.persistence.state(),
            PersistenceState::Buffered { .. }
        ),
        "shutdown owns the final capture drain"
    );
    assert!(fixture._commands.is_empty());
}
