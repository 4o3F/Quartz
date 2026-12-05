use super::days::DayIntent;
use super::*;
use quartz_protocol::{MAX_IN_FLIGHT_REQUESTS, RequestId};

#[test]
fn cancellation_releases_caller_slots_but_retains_bounded_wire_requests() {
    for invalidates_day in [false, true] {
        let (_commands, receive) = mpsc::channel(BRIDGE_CAPACITY);
        let (send, _events) = mpsc::channel(BRIDGE_CAPACITY);
        let mut worker = Worker::new(receive, send, InitialConnection::AwaitAction);
        for id in 1..=MAX_IN_FLIGHT_REQUESTS {
            let (reply, receive) = oneshot::channel();
            drop(receive);
            worker.requests.pending.insert(
                RequestId(u64::try_from(id).expect("request identity")),
                Pending {
                    deadline: Instant::now() + RESPONSE_TIMEOUT,
                    completion: Completion::Request {
                        invalidates_day,
                        reply: Some(reply),
                        progress: None,
                    },
                },
            );
        }
        assert_eq!(worker.requests.occupied_slots(), BRIDGE_CAPACITY);
        for _ in 0..BRIDGE_CAPACITY {
            worker.requests.release_cancelled();
            assert_eq!(worker.requests.occupied_slots(), 0);
            assert_eq!(worker.requests.pending.len(), MAX_IN_FLIGHT_REQUESTS);
            assert!(!worker.requests.can_admit());
        }
    }
}

#[tokio::test]
async fn day_loader_makes_progress_while_the_ui_command_queue_is_full() {
    let (commands, receive) = mpsc::channel(BRIDGE_CAPACITY);
    let (send, mut events) = mpsc::channel(BRIDGE_CAPACITY);
    for _ in 0..BRIDGE_CAPACITY {
        commands
            .try_send(Command::FirstFrame)
            .expect("fill UI queue");
    }
    let mut worker = Worker::new(receive, send, InitialConnection::AwaitAction);
    let generation = crate::request::DayGeneration::default();
    worker
        .day
        .send_day(
            DayIntent {
                request: super::super::DayRequest {
                    date: "2026-11-21".parse().expect("date"),
                    view: super::super::DayView::WholeDay,
                    physical_width: std::num::NonZeroU32::new(800).expect("nonzero width"),
                },
                generation,
                mode: super::super::DayLoad::Immediate,
            },
            &worker.loader_link,
            &worker.events,
        )
        .await;
    let timeout = std::time::Duration::from_secs(2);
    let request = tokio::time::timeout(timeout, worker.loader_requests.recv())
        .await
        .expect("loader does not wait on the full UI queue")
        .expect("loader request");
    let Command::Request { op, reply, .. } = request else {
        panic!("loader submits a core request");
    };
    assert_eq!(op, Op::QueryDay);
    assert_eq!(commands.capacity(), 0, "UI queue is still full");
    reply
        .send(Err(RequestCoreError::Busy))
        .expect("loader is waiting for its reply");
    assert!(matches!(
        events.recv().await,
        Some(LinkEvent::DayLoading { .. })
    ));
    assert!(matches!(
        tokio::time::timeout(timeout, events.recv())
            .await
            .expect("loader finishes"),
        Some(LinkEvent::DayLoaded { result: Err(_), .. })
    ));
}
