use super::*;
use crate::core::sources::{ClockReader, ReadClockError};
use crate::persistence::WriteQueue;
use capture_loop::{CaptureLoop, Settlement};
use crossbeam_channel::bounded;
use quartz_domain::capture::*;
use quartz_domain::rules::registry::{RegistryState, RuleRegistry};

struct TestClock(Timestamp);
impl ClockReader for TestClock {
    fn read(&self) -> Result<Timestamp, ReadClockError> {
        Ok(self.0)
    }
}

#[test]
fn browser_admission_reports_queue_lifecycle_and_clock_failures() {
    use super::browser_input::BrowserStreamKey;
    use quartz_data::store::BrowserStreamRowId;
    use quartz_schema::browser::{BrowserFocus, BrowserKind, BrowserStateRequest};

    struct FailingClock;
    impl ClockReader for FailingClock {
        fn read(&self) -> Result<Timestamp, ReadClockError> {
            Err(ReadClockError::Interrupt {
                source: Box::new(std::io::Error::other("clock unavailable")),
            })
        }
    }

    let (queue, received) = bounded(1);
    let sender = CaptureSender {
        life: Default::default(),
        sender: queue,
        overloaded: Arc::new(AtomicBool::new(false)),
    };
    let port = sender.browser_port(Arc::new(TestClock(Timestamp {
        utc: UtcInstant::try_from(0).expect("UTC"),
        mono: MonoInstant::from_millis(0),
    })));
    let key = BrowserStreamKey {
        browser: BrowserKind::Chrome,
        profile_instance_id: "00000000-0000-4000-8000-000000000001"
            .parse()
            .expect("profile UUID"),
    };
    let state = BrowserStateRequest {
        focused: BrowserFocus::Unfocused,
        window: None,
        tab: None,
    };
    let send = || port.send_state(BrowserStreamRowId::new(1), key.clone(), state.clone());
    send().expect("first state admitted");
    assert!(matches!(send(), Err(AdmitBrowserError::Busy)));
    assert_eq!(received.len(), 1);
    assert!(!sender.overloaded.load(Ordering::Acquire));
    drop(received);
    assert!(matches!(send(), Err(AdmitBrowserError::Disconnected)));
    sender.stop();
    assert!(matches!(send(), Err(AdmitBrowserError::Busy)));
    let failed = sender.browser_port(Arc::new(FailingClock));
    assert!(matches!(
        failed.send_state(BrowserStreamRowId::new(1), key, state),
        Err(AdmitBrowserError::ReadClock { .. })
    ));
}

#[test]
fn resume_notifications_create_only_one_clock_segment() {
    let at = Timestamp {
        utc: UtcInstant::try_from(0).expect("UTC"),
        mono: MonoInstant::from_millis(0),
    };
    let started = CaptureCore::start(RunId::new(1), at).expect("core");
    let (_sender, observed) = bounded(limits::MAIN_QUEUE_CAPACITY);
    let (_feedback, replies) = bounded(limits::WRITE_QUEUE_CAPACITY);
    let (_shutdown, stop) = bounded(CONTROL_CAPACITY);
    let (database, _writes) = bounded(CONTROL_CAPACITY);
    let channel = crate::core::app::MainChannel::new(limits::MAIN_QUEUE_CAPACITY);
    let main = channel.sender;
    let _commands = channel.receiver;
    let snapshots = RuleRegistry::from_state(RegistryState::default())
        .expect("rules")
        .snapshots();
    let mut capture = CaptureLoop {
        schedule: capture_loop::CaptureSchedule::new(
            super::deadlines::DeadlinePublisher::channel().0,
        ),
        committed_sequence: 0,
        monitor: crossbeam_channel::never(),
        pending_control: None,
        discard_remaining: 0,
        core: started.core,
        run: RunId::new(1),
        at,
        snapshots: snapshots.clone(),
        observed,
        replies,
        stop,
        database,
        writer: WriteQueue::new(),
        main: MainPort {
            sender: main,
            wake: Arc::new(|| {}),
        },
        overloaded: Arc::new(AtomicBool::new(false)),
        clock: Arc::new(TestClock(at)),
    };
    for event in [
        CaptureEvent::Session(SessionStatus::Ready(Default::default())),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Suspended)),
        CaptureEvent::ClockChanged(ClockChange::Resume),
        CaptureEvent::Stop(StopChange::End(StopReason::Suspended)),
    ] {
        capture
            .step(ObservedEvent { at, event }, Settlement::Deferred)
            .expect("power observation");
    }
    let ended = capture
        .core
        .step(CaptureInput {
            at,
            rules: snapshots.load(),
            event: CaptureEvent::Shutdown,
        })
        .expect("final segment");
    assert!(ended.writes.iter().any(|write| matches!(write, CaptureWrite::CloseClockSegment { segment, .. } if segment.get() == 2)));
}

pub(super) struct FakeResolver;
impl crate::core::foreground::ForegroundResolve for FakeResolver {
    fn resolve(
        &mut self,
        snapshot: crate::core::foreground::Snapshot,
    ) -> crate::core::foreground::Resolution {
        crate::core::foreground::Resolution::Event(super::ObservedEvent {
            at: snapshot.at,
            event: CaptureEvent::Foreground {
                source: snapshot.source,
                foreground: Foreground::None(NoForegroundReason::Empty),
            },
        })
    }
}
pub(super) fn create_foreground() -> crate::core::foreground::CreateForeground {
    Box::new(|| Ok(Box::new(FakeResolver)))
}

mod selfreg_wiring {
    use super::*;
    use crate::core::app::{self as app, MainCommand, SelfregAction, SelfregIntent, selfreg};
    use quartz_domain::selfreg::signal::{ObjectId, RequestId};

    fn object(number: u64) -> ObjectId {
        format!("00000000-0000-0000-0000-{number:012x}")
            .parse()
            .expect("object uuid")
    }
    fn uuid(number: u64) -> RequestId {
        format!("00000000-0000-0000-0000-{number:012x}")
            .parse()
            .expect("request uuid")
    }

    #[test]
    fn toast_review_and_notification_survive_publication_coalescing_after_expired_click() {
        let channel = app::main_queue::MainChannel::new(1);
        let port = app::MainPort {
            sender: channel.sender,
            wake: Arc::new(|| {}),
        };
        let target = selfreg::toast::Activation {
            action: selfreg::toast::Action::OpenReview,
            event: uuid(1),
            chain: object(1),
            generation: 0,
            version: 1,
        };
        for (intent, review) in [
            (SelfregIntent::ToastExpired, None),
            (SelfregIntent::OpenReview, Some(target.clone())),
            (SelfregIntent::Snapshot, None),
        ] {
            port.send(MainCommand::Selfreg(app::SelfregPublication {
                reset_notices: vec![selfreg::toast::ResetNotice {
                    object: object(1),
                    name: "Chain".into(),
                    generation: 4,
                }],
                toast_observations: Default::default(),
                review,
                settings: quartz_schema::settings::SelfregSettings {
                    enabled: quartz_schema::settings::SelfregEnabled::Enabled,
                    ..Default::default()
                },
                version: 1,
                snapshot: Some(Arc::new(selfreg::Snapshot::default())),
                pending_count: 1,
                intent,
            }))
            .expect("publish");
        }
        let MainCommand::Selfreg(publication) = channel.receiver.try_recv().expect("merged") else {
            panic!("publication");
        };
        assert_eq!(publication.intent, SelfregIntent::OpenReview);
        assert_eq!(publication.review, Some(target));
        assert_eq!(publication.reset_notices.len(), 1);
        assert_eq!(publication.reset_notices[0].generation, 4);
        assert_eq!(publication.pending_count, 1);
        for intent in [SelfregIntent::Notify, SelfregIntent::ToastExpired] {
            port.send(MainCommand::Selfreg(app::SelfregPublication {
                reset_notices: Vec::new(),
                toast_observations: [(
                    uuid(101),
                    quartz_domain::selfreg::notice::Observation::External {
                        name: "Phone".into(),
                        interrupted: true,
                    },
                )]
                .into_iter()
                .collect(),
                review: None,
                settings: Default::default(),
                version: 1,
                snapshot: Some(Arc::new(selfreg::Snapshot::default())),
                pending_count: 1,
                intent,
            }))
            .expect("publish");
        }
        let MainCommand::Selfreg(publication) = channel.receiver.try_recv().expect("merged") else {
            panic!("publication");
        };
        assert_eq!(publication.intent, SelfregIntent::Notify);
        assert_eq!(publication.pending_count, 1);
        assert!(publication.toast_observations.contains_key(&uuid(101)));
    }

    #[test]
    fn full_request_queue_and_stopped_port_return_busy_without_waiting() {
        let (sender, receiver) = crossbeam_channel::bounded(app::SELFREG_REQUEST_CAPACITY);
        let life = app::CaptureLife::default();
        let queries = crate::persistence::query_dispatch::QueryChannel::new();
        let port = app::SelfregPort {
            queries: queries.port,
            updates: tokio::sync::watch::channel(()).0,
            hotkey_status: Default::default(),
            sender,
            life: life.clone(),
        };
        let replies: Vec<_> = (0..app::SELFREG_REQUEST_CAPACITY)
            .map(|_| port.submit(SelfregAction::OpenReview).expect("space"))
            .collect();
        assert!(matches!(
            port.submit(SelfregAction::OpenReview),
            Err(app::SelfregAdmissionError::Busy)
        ));
        assert_eq!(receiver.len(), app::SELFREG_REQUEST_CAPACITY);
        let read_reply = port
            .read(app::selfreg::calls::ReadRequest::Chains(
                quartz_schema::selfreg::FocusChainsRequest {
                    archived: None,
                    after: None,
                    limit: None,
                },
            ))
            .expect("reads have independent admission");
        assert!(matches!(
            queries.receiver.try_recv().expect("query command"),
            crate::persistence::query_dispatch::QueryCommand::Selfreg { .. }
        ));
        drop(read_reply);
        drop(receiver);
        assert!(matches!(
            port.submit(SelfregAction::OpenReview),
            Err(app::SelfregAdmissionError::Disconnected)
        ));
        life.stop();
        assert!(matches!(
            port.submit(SelfregAction::OpenReview),
            Err(app::SelfregAdmissionError::Busy)
        ));
        assert!(replies.into_iter().all(|reply| reply.try_recv().is_err()));
    }

    #[test]
    fn full_main_queue_coalesces_latest_snapshot_and_retains_review_intent() {
        let channel = app::MainChannel::new(1);
        let port = app::MainPort {
            sender: channel.sender,
            wake: Arc::new(|| {}),
        };
        port.send(MainCommand::ClockChanged)
            .expect("ordinary queue full");
        for version in 1..=3 {
            port.send(MainCommand::Selfreg(app::SelfregPublication {
                reset_notices: Vec::new(),
                toast_observations: Default::default(),
                review: None,
                settings: Default::default(),
                version,
                snapshot: Some(Arc::new(selfreg::Snapshot::default())),
                pending_count: version as usize,
                intent: if version == 1 {
                    SelfregIntent::OpenReview
                } else {
                    SelfregIntent::Snapshot
                },
            }))
            .expect("reserved coalescing slot");
        }
        let MainCommand::Selfreg(publication) = channel.receiver.try_recv().expect("publication")
        else {
            panic!("selfreg");
        };
        assert_eq!(publication.version, 3);
        assert_eq!(publication.pending_count, 3);
        assert_eq!(publication.intent, SelfregIntent::OpenReview);
        assert!(matches!(
            channel.receiver.try_recv(),
            Ok(MainCommand::ClockChanged)
        ));
        assert!(channel.receiver.is_empty());
    }

    #[test]
    fn monitor_plan_is_bounded_replaceable_and_cleared_on_disable() {
        let (publisher, receiver) = app::MonitorPublisher::channel();
        for version in 1..=20 {
            publisher
                .publish(app::MonitorPlan {
                    monitoring: None,
                    deadlines: Vec::new(),
                    version,
                    snapshot: Some(Arc::new(selfreg::Snapshot::default())),
                })
                .expect("latest plan");
            assert_eq!(receiver.len(), 1);
        }
        assert_eq!(receiver.try_recv().expect("latest").version, 20);
        publisher
            .publish(app::MonitorPlan {
                monitoring: None,
                deadlines: Vec::new(),
                version: 20,
                snapshot: None,
            })
            .expect("clear");
        assert!(receiver.try_recv().expect("disabled").snapshot.is_none());
    }
}
