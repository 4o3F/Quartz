use super::*;
use crate::selfreg::common::{Context, LogicalDay};
use crate::selfreg::ctdp::{ConfigurationError, EventError, JudgmentError, OperationError};
use crate::selfreg::signal::{
    Evidence, ObjectId, Observation, RequestId, Signal, SignalKind, SignalSource, SourceId,
    UtcMillis,
};
use std::{num::NonZeroU32, time::Duration};

#[test]
fn tray_completion_replays_with_tray_source_and_rejects_external_event_sources() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 0);
    let before = harness.state.clone();
    let mut events = harness.execute(
        Command::TrayComplete {
            request_uuid: request(99),
            object: object(1),
        },
        1,
    );
    assert_eq!(events[0].metadata().source, SignalSource::Tray);
    assert_eq!(replay(&harness.events).expect("replay"), harness.state);
    let Event::SessionCompleted { metadata, .. } = &mut events[0] else {
        panic!("completion");
    };
    metadata.source = SignalSource::External(
        "00000000-0000-0000-0000-000000000099"
            .parse()
            .expect("source"),
    );
    assert!(apply(&before, &events[0]).is_err());
}

#[path = "hierarchy_tests.rs"]
mod hierarchy_tests;

fn object(value: u64) -> ObjectId {
    format!("00000000-0000-0000-0000-{value:012x}")
        .parse()
        .expect("test object uuid")
}

fn request(value: u64) -> RequestId {
    format!("10000000-0000-0000-0000-{value:012x}")
        .parse()
        .expect("test request uuid")
}

fn context(at: i64) -> Context {
    Context {
        at: UtcMillis::new(at),
        logical_day: LogicalDay {
            date: "1970-01-01".parse().expect("logical date"),
            start: UtcMillis::new(0),
            end: UtcMillis::new(86_400_000),
        },
    }
}

fn chain(id: u64, task: TaskSpec) -> ChainDefinition {
    ChainDefinition {
        version: 1,
        id: object(id),
        name: format!("任务 {id}"),
        marker: "戴耳机".to_owned(),
        task,
        observability: Observability::OnComputer,
        default_unit_type: Some("阅读".to_owned()),
        hierarchy: None,
        monitor: Default::default(),
    }
}

#[derive(Default)]
struct Harness {
    state: State,
    events: Vec<Event>,
    requests: u64,
}

impl Harness {
    fn command(&mut self, action: UserAction) -> Command {
        self.requests += 1;
        Command::User(UserCommand {
            request_uuid: request(self.requests),
            action,
        })
    }

    fn signal(&mut self, id: u64, kind: SignalKind, at: i64) -> Signal {
        self.requests += 1;
        Signal {
            source: SignalSource::User,
            kind,
            object: Some(object(id)),
            at: UtcMillis::new(at),
            request_uuid: request(self.requests),
            evidence: Evidence::None,
        }
    }

    fn execute(&mut self, command: Command, at: i64) -> Vec<Event> {
        let events = decide(&self.state, &command, &context(at)).expect("valid test command");
        for event in &events {
            self.state = apply(&self.state, event).expect("apply decided event");
        }
        self.events.extend(events.clone());
        events
    }

    fn user(&mut self, action: UserAction, at: i64) -> Vec<Event> {
        let command = self.command(action);
        self.execute(command, at)
    }

    fn send(&mut self, id: u64, kind: SignalKind, at: i64) -> Vec<Event> {
        let signal = self.signal(id, kind, at);
        self.execute(signal.into(), at)
    }

    fn start(&mut self, id: u64, at: i64) {
        self.send(
            id,
            SignalKind::Start {
                goal: Some("完成当前任务".to_owned()),
            },
            at,
        );
    }

    fn single_reservation(&mut self) {
        self.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
        self.user(
            UserAction::CreateReservation(ReservationDefinition::new(object(2), object(1))),
            0,
        );
    }

    fn expire(&mut self, at: i64) -> Vec<Event> {
        let active = match &self.state.reservations()[&object(2)].phase {
            ReservationPhase::Waiting(active) | ReservationPhase::AwaitingJudgment(active) => {
                active
            }
            ReservationPhase::Ready => panic!("test reservation must be active"),
        };
        self.requests += 1;
        let command = Command::Deadline(DeadlineCommand {
            request_uuid: request(self.requests),
            reservation: object(2),
            generation: active.generation,
            stage: active.stage,
        });
        self.execute(command, at)
    }
}

#[test]
fn parallel_chains_do_not_change_each_others_tasks_or_nodes() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.user(UserAction::CreateChain(chain(2, TaskSpec::Open)), 0);
    harness.start(1, 10);
    harness.start(2, 20);
    let other = harness.state.chains()[&object(2)].clone();
    harness.user(UserAction::Complete(object(1)), 30);
    assert_eq!(harness.state.chains()[&object(1)].nodes, 1);
    assert_eq!(harness.state.chains()[&object(2)], other);
    harness.user(UserAction::Complete(object(2)), 40);
    harness.start(1, 50);
    harness.user(UserAction::Complete(object(1)), 60);
    assert_eq!(harness.state.chains()[&object(1)].nodes, 2);
    assert_eq!(harness.state.chains()[&object(2)].nodes, 1);
}

#[test]
fn fixed_task_completes_at_its_configured_deadline() {
    let mut harness = Harness::default();
    harness.user(
        UserAction::CreateChain(chain(
            1,
            TaskSpec::Fixed {
                duration: Duration::from_millis(2_000),
            },
        )),
        0,
    );
    harness.start(1, 100);
    let ChainPhase::Running(session) = &harness.state.chains()[&object(1)].phase else {
        panic!("started session")
    };
    assert_eq!(session.deadline, Some(UtcMillis::new(2_100)));
    assert_eq!(session.goal.as_deref(), Some("完成当前任务"));
    assert_eq!(session.unit_type.as_deref(), Some("阅读"));
    let complete = harness.command(UserAction::Complete(object(1)));
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &complete, &context(2_099)),
        Err(Error::Operation {
            source: OperationError::TaskNotComplete
        })
    );
    assert_eq!(harness.state, before);
    harness.execute(complete, 2_100);
    assert_eq!(harness.state.chains()[&object(1)].nodes, 1);
}

#[test]
fn open_task_has_no_deadline_and_completes_manually() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 100);
    let ChainPhase::Running(session) = &harness.state.chains()[&object(1)].phase else {
        panic!("started session")
    };
    assert_eq!(session.deadline, None);
    harness.user(UserAction::Complete(object(1)), 100);
    assert_eq!(harness.state.chains()[&object(1)].nodes, 1);
}

#[test]
fn abandon_preserves_nodes_and_waits_for_user_judgment() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 10);
    harness.user(UserAction::Complete(object(1)), 20);
    harness.start(1, 30);
    harness.user(UserAction::Abandon(object(1)), 40);
    let chain = &harness.state.chains()[&object(1)];
    assert_eq!(chain.nodes, 1);
    assert_eq!(chain.generation, 0);
    assert!(matches!(chain.phase, ChainPhase::AwaitingJudgment(_)));
    let restart = harness.signal(1, SignalKind::Start { goal: None }, 50);
    assert_eq!(
        decide(&harness.state, &restart.into(), &context(50)),
        Err(Error::Operation {
            source: OperationError::PendingJudgment
        })
    );
}

#[test]
fn single_stage_reservation_uses_default_and_fulfills_on_start() {
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    let ReservationPhase::Waiting(active) = &harness.state.reservations()[&object(2)].phase else {
        panic!("waiting reservation")
    };
    assert_eq!(active.deadline, Some(UtcMillis::new(900_100)));
    assert_eq!(active.stage, 0);
    let events = harness.send(1, SignalKind::Start { goal: None }, 200);
    assert_eq!(events.len(), 2);
    assert_eq!(
        events[0].metadata().request_uuid,
        events[1].metadata().request_uuid
    );
    assert_eq!(harness.state.reservations()[&object(2)].nodes, 1);
    assert!(matches!(
        harness.state.reservations()[&object(2)].phase,
        ReservationPhase::Ready
    ));
}

#[test]
fn two_stage_reservation_waits_for_immediate_then_has_no_hard_deadline() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.user(
        UserAction::CreateReservation(ReservationDefinition::two_stage(object(2), object(1))),
        0,
    );
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    let ReservationPhase::Waiting(active) = &harness.state.reservations()[&object(2)].phase else {
        panic!("waiting reservation")
    };
    assert_eq!(active.deadline, Some(UtcMillis::new(870_100)));
    let premature = harness.signal(1, SignalKind::Start { goal: None }, 150);
    assert_eq!(
        decide(&harness.state, &premature.into(), &context(150)),
        Err(Error::Operation {
            source: OperationError::UnexpectedSignal
        })
    );
    harness.send(2, SignalKind::Immediate, 200);
    let ReservationPhase::Waiting(active) = &harness.state.reservations()[&object(2)].phase else {
        panic!("waiting next stage")
    };
    assert_eq!(active.stage, 1);
    assert_eq!(active.deadline, None);
    harness.start(1, 2_000_000);
    assert_eq!(harness.state.reservations()[&object(2)].nodes, 1);
}

#[test]
fn stage_deadline_is_recomputed_from_stage_start_and_configuration() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    let mut definition = ReservationDefinition::two_stage(object(2), object(1));
    definition.stages[0].within = Some(Duration::from_secs(8));
    definition.stages[1].within = Some(Duration::from_secs(3));
    harness.user(UserAction::CreateReservation(definition), 0);
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    harness.send(2, SignalKind::Immediate, 200);
    let ReservationPhase::Waiting(active) = &harness.state.reservations()[&object(2)].phase else {
        panic!("waiting next stage")
    };
    assert_eq!(active.deadline, Some(UtcMillis::new(3_200)));
}

#[test]
fn parameterized_reservation_sets_task_duration_without_changing_definition() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    let mut definition = ReservationDefinition::new(object(2), object(1));
    definition.per_count = Some(Duration::from_secs(5 * 60));
    harness.user(UserAction::CreateReservation(definition), 0);
    harness.send(
        2,
        SignalKind::Reserve {
            count: NonZeroU32::new(3),
        },
        100,
    );
    harness.start(1, 200);
    let chain = &harness.state.chains()[&object(1)];
    assert_eq!(chain.definition.task, TaskSpec::Open);
    let ChainPhase::Running(session) = &chain.phase else {
        panic!("parameterized session")
    };
    assert_eq!(
        session.task,
        TaskSpec::Fixed {
            duration: Duration::from_secs(900)
        }
    );
    assert_eq!(session.deadline, Some(UtcMillis::new(900_200)));
}

#[test]
fn reservation_expiry_preserves_both_chains_nodes_and_generations() {
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.send(2, SignalKind::Reserve { count: None }, 10);
    harness.start(1, 20);
    harness.user(UserAction::Complete(object(1)), 30);
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    harness.expire(900_100);
    let reservation = &harness.state.reservations()[&object(2)];
    assert_eq!(reservation.nodes, 1);
    assert_eq!(reservation.generation, 0);
    assert!(matches!(
        reservation.phase,
        ReservationPhase::AwaitingJudgment(_)
    ));
    assert_eq!(harness.state.chains()[&object(1)].nodes, 1);
    assert_eq!(harness.state.chains()[&object(1)].generation, 0);
}

#[test]
fn deadline_boundary_rejects_start_without_clearing_nodes() {
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    let signal = harness.signal(1, SignalKind::Start { goal: None }, 900_100);
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &signal.into(), &context(900_100)),
        Err(Error::Operation {
            source: OperationError::ReservationOverdue
        })
    );
    assert_eq!(harness.state, before);
    harness.expire(900_100);
}

#[test]
fn stale_deadline_after_stage_advance_produces_no_event() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.user(
        UserAction::CreateReservation(ReservationDefinition::two_stage(object(2), object(1))),
        0,
    );
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    harness.send(2, SignalKind::Immediate, 200);
    let stale = Command::Deadline(DeadlineCommand {
        request_uuid: request(700),
        reservation: object(2),
        generation: 1,
        stage: 0,
    });
    assert!(
        decide(&harness.state, &stale, &context(870_100))
            .expect("stale timer")
            .is_empty()
    );
}

#[test]
fn stale_generation_does_not_expire_a_new_reservation() {
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    harness.start(1, 200);
    harness.user(UserAction::Complete(object(1)), 300);
    harness.send(2, SignalKind::Reserve { count: None }, 400);
    let stale = Command::Deadline(DeadlineCommand {
        request_uuid: request(700),
        reservation: object(2),
        generation: 1,
        stage: 0,
    });
    assert!(
        decide(&harness.state, &stale, &context(900_400))
            .expect("stale timer")
            .is_empty()
    );
    harness.expire(900_400);
}

#[test]
fn deadline_before_due_is_rejected() {
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    let early = Command::Deadline(DeadlineCommand {
        request_uuid: request(700),
        reservation: object(2),
        generation: 1,
        stage: 0,
    });
    assert_eq!(
        decide(&harness.state, &early, &context(200)),
        Err(Error::Operation {
            source: OperationError::NotDue
        })
    );
}

#[test]
fn definitions_and_signals_round_trip_through_serde() {
    let chain = chain(
        1,
        TaskSpec::Fixed {
            duration: Duration::from_secs(19),
        },
    );
    let encoded = serde_json::to_string(&chain).expect("serialize definition");
    assert_eq!(
        serde_json::from_str::<ChainDefinition>(&encoded).expect("deserialize definition"),
        chain
    );
    let mut reservation = ReservationDefinition::two_stage(object(2), object(1));
    reservation.per_count = Some(Duration::from_secs(7));
    let encoded = serde_json::to_string(&reservation).expect("serialize reservation");
    assert_eq!(
        serde_json::from_str::<ReservationDefinition>(&encoded).expect("deserialize reservation"),
        reservation
    );
    let signal = Signal {
        source: SignalSource::External(
            "20000000-0000-0000-0000-000000000001"
                .parse::<SourceId>()
                .expect("source uuid"),
        ),
        kind: SignalKind::Reserve {
            count: NonZeroU32::new(4),
        },
        object: Some(object(2)),
        at: UtcMillis::new(100),
        request_uuid: request(10),
        evidence: Evidence::External {
            observation: Observation::Count(4),
        },
    };
    let encoded = serde_json::to_string(&signal).expect("serialize signal");
    assert_eq!(
        serde_json::from_str::<Signal>(&encoded).expect("deserialize signal"),
        signal
    );
}

#[test]
fn external_signal_schema_has_no_adjudication_variant() {
    for name in ["judge_fail", "judge_allow", "chain_reset", "complete"] {
        let encoded = format!(r#"{{"kind":"{name}"}}"#);
        assert!(
            serde_json::from_str::<SignalKind>(&encoded).is_err(),
            "{name}"
        );
    }
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    let mut signal = harness.signal(1, SignalKind::Start { goal: None }, 10);
    signal.source = SignalSource::External(
        "20000000-0000-0000-0000-000000000001"
            .parse()
            .expect("source uuid"),
    );
    harness.execute(signal.into(), 10);
    let target = JudgmentTarget {
        object: object(1),
        generation: 0,
        suspect: SuspectId::new(request(800)),
    };
    let command = harness.command(UserAction::JudgeFail(target.clone()));
    assert_eq!(
        decide(&harness.state, &command, &context(20)),
        Err(Error::Judgment {
            source: JudgmentError::UnknownSuspect { id: target.suspect }
        })
    );
}

#[test]
fn definition_changes_archive_and_replay_preserve_recorded_context() {
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.start(1, 100);
    harness.user(UserAction::Complete(object(1)), 200);
    let mut definition = chain(
        1,
        TaskSpec::Fixed {
            duration: Duration::from_secs(4),
        },
    );
    definition.marker = "出门".to_owned();
    definition.observability = Observability::OffComputer;
    harness.user(UserAction::UpdateChain(definition), 300);
    let mut reservation = ReservationDefinition::new(object(2), object(1));
    reservation.stages[0].within = Some(Duration::from_secs(5));
    harness.user(UserAction::UpdateReservation(reservation), 400);
    harness.send(2, SignalKind::Reserve { count: None }, 500);
    harness.start(1, 600);
    harness.user(UserAction::Complete(object(1)), 4_600);
    harness.user(UserAction::ArchiveReservation(object(2)), 4_700);
    harness.user(UserAction::ArchiveChain(object(1)), 4_800);
    let mut replayed = State::default();
    for event in &harness.events {
        let encoded = serde_json::to_string(event).expect("serialize event");
        let stored: Event = serde_json::from_str(&encoded).expect("load event");
        assert_eq!(stored.metadata().context, event.metadata().context);
        replayed = apply(&replayed, &stored).expect("apply stored event");
    }
    assert_eq!(replayed, harness.state);
    assert_eq!(replayed.chains()[&object(1)].nodes, 2);
    assert_eq!(replayed.chains()[&object(1)].configuration_version, 3);
    assert_eq!(
        replayed.chains()[&object(1)].status,
        DefinitionStatus::Archived
    );
    assert_eq!(
        replayed.reservations()[&object(2)].status,
        DefinitionStatus::Archived
    );
}

#[test]
fn active_definitions_cannot_change_or_be_archived() {
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    let command = harness.command(UserAction::UpdateChain(chain(1, TaskSpec::Open)));
    assert_eq!(
        decide(&harness.state, &command, &context(200)),
        Err(Error::Operation {
            source: OperationError::Busy
        })
    );
    let command = harness.command(UserAction::ArchiveReservation(object(2)));
    assert_eq!(
        decide(&harness.state, &command, &context(200)),
        Err(Error::Operation {
            source: OperationError::Busy
        })
    );
}

#[test]
fn invalid_configuration_and_parameter_counts_are_rejected() {
    let mut definition = chain(1, TaskSpec::Open);
    definition.version = 99;
    assert_eq!(
        definition.validate(),
        Err(Error::Configuration {
            source: ConfigurationError::UnsupportedVersion { version: 99 }
        })
    );
    definition.version = 1;
    definition.marker = " ".to_owned();
    assert_eq!(
        definition.validate(),
        Err(Error::Configuration {
            source: ConfigurationError::InvalidDefinition
        })
    );
    definition.marker = "开始".to_owned();
    definition.task = TaskSpec::Fixed {
        duration: Duration::ZERO,
    };
    assert_eq!(
        definition.validate(),
        Err(Error::Configuration {
            source: ConfigurationError::InvalidDuration
        })
    );
    definition.task = TaskSpec::Fixed {
        duration: Duration::from_nanos(1),
    };
    assert_eq!(
        definition.validate(),
        Err(Error::Configuration {
            source: ConfigurationError::InvalidDuration
        })
    );
    let mut reservation = ReservationDefinition::new(object(2), object(1));
    reservation.stages.clear();
    assert_eq!(
        reservation.validate(),
        Err(Error::Configuration {
            source: ConfigurationError::InvalidDefinition
        })
    );
    reservation = ReservationDefinition::two_stage(object(2), object(1));
    reservation.stages[0].signal = StageSignal::StartTask;
    assert_eq!(
        reservation.validate(),
        Err(Error::Configuration {
            source: ConfigurationError::InvalidDefinition
        })
    );
    reservation = ReservationDefinition::new(object(2), object(1));
    reservation.per_count = Some(Duration::from_secs(7));
    assert_eq!(
        reservation.task(&TaskSpec::Open, None),
        Err(Error::Configuration {
            source: ConfigurationError::InvalidCount
        })
    );
    assert!(
        serde_json::from_str::<SignalKind>(r#"{"kind":"reserve","parameters":{"count":0}}"#)
            .is_err()
    );
}

#[test]
fn timestamp_overflow_fails_without_mutation() {
    let mut harness = Harness::default();
    harness.user(
        UserAction::CreateChain(chain(
            1,
            TaskSpec::Fixed {
                duration: Duration::from_millis(2),
            },
        )),
        0,
    );
    let near_limit = Context {
        at: UtcMillis::new(i64::MAX - 1),
        logical_day: LogicalDay {
            date: "1970-01-01".parse().expect("logical date"),
            start: UtcMillis::new(i64::MAX - 2),
            end: UtcMillis::new(i64::MAX),
        },
    };
    let signal = harness.signal(1, SignalKind::Start { goal: None }, i64::MAX - 1);
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &signal.into(), &near_limit),
        Err(Error::Event {
            source: EventError::Overflow
        })
    );
    assert_eq!(harness.state, before);
}

#[test]
fn malformed_identifiers_and_logical_days_are_rejected() {
    assert!("bad-id".parse::<ObjectId>().is_err());
    assert!(
        "00000000-0000-0000-0000-00000000000A"
            .parse::<ObjectId>()
            .is_err()
    );
    assert!(serde_json::from_str::<ObjectId>(r#""not-a-uuid""#).is_err());
    let mut harness = Harness::default();
    let command = harness.command(UserAction::CreateChain(chain(1, TaskSpec::Open)));
    let mut invalid = context(0);
    invalid.logical_day.start = invalid.logical_day.end;
    assert_eq!(
        decide(&harness.state, &command, &invalid),
        Err(Error::Event {
            source: EventError::InvalidContext
        })
    );
    invalid = context(0);
    invalid.logical_day.end = UtcMillis::new(0);
    assert_eq!(
        decide(&harness.state, &command, &invalid),
        Err(Error::Event {
            source: EventError::InvalidContext
        })
    );
}

#[test]
fn duplicate_objects_and_invalid_event_nodes_are_rejected() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    let duplicate = harness.command(UserAction::CreateReservation(ReservationDefinition::new(
        object(1),
        object(2),
    )));
    assert_eq!(
        decide(&harness.state, &duplicate, &context(0)),
        Err(Error::Operation {
            source: OperationError::ObjectExists
        })
    );
    harness.start(1, 100);
    let command = harness.command(UserAction::Complete(object(1)));
    let mut events = decide(&harness.state, &command, &context(200)).expect("completion event");
    let Event::SessionCompleted { node, .. } = &mut events[0] else {
        panic!("completion event")
    };
    *node = 99;
    let before = harness.state.clone();
    assert_eq!(
        apply(&harness.state, &events[0]),
        Err(Error::Event {
            source: EventError::InvalidEvent
        })
    );
    assert_eq!(harness.state, before);
}

#[test]
fn off_computer_tasks_accept_user_reports_but_reject_monitor_reports() {
    let mut harness = Harness::default();
    let mut definition = chain(1, TaskSpec::Open);
    definition.observability = Observability::OffComputer;
    harness.user(UserAction::CreateChain(definition), 0);
    harness.start(1, 100);
    let mut automatic = harness.signal(1, SignalKind::ReportSuspected, 200);
    automatic.source = SignalSource::Monitor;
    assert_eq!(
        decide(&harness.state, &automatic.into(), &context(200)),
        Err(Error::Event {
            source: EventError::InvalidSignal
        })
    );
    harness.send(1, SignalKind::ReportSuspected, 300);
    assert!(matches!(
        harness.state.chains()[&object(1)].phase,
        ChainPhase::AwaitingJudgment(_)
    ));
}

fn precedent(value: u64, text: &str) -> Precedent {
    Precedent {
        id: PrecedentId::new(request(value)),
        text: text.to_owned(),
        machine_condition: None,
    }
}

impl Harness {
    fn target(&self, id: u64) -> JudgmentTarget {
        self.state.pending(&object(id)).expect("known chain")[0].target()
    }

    fn allow(&mut self, id: u64, precedent: PrecedentChoice, at: i64) -> Vec<Event> {
        self.user(
            UserAction::JudgeAllow {
                target: self.target(id),
                precedent,
            },
            at,
        )
    }

    fn fail(&mut self, id: u64, at: i64) -> Vec<Event> {
        self.user(UserAction::JudgeFail(self.target(id)), at)
    }
}

#[test]
fn allow_creates_text_precedent_and_continues_the_original_task() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 10);
    let ChainPhase::Running(original) = harness.state.chains()[&object(1)].phase.clone() else {
        panic!("running task")
    };
    harness.send(1, SignalKind::ReportSuspected, 20);
    assert_eq!(harness.state.nodes(&object(1)), Ok(0));
    let mut entry = precedent(1_000, "回复导师消息");
    entry.machine_condition = Some(MachineConditionRef {
        full_name: "study/allow-message".to_owned(),
        version: 7,
    });
    harness.allow(1, PrecedentChoice::New(entry.clone()), 30);
    assert!(
        harness
            .state
            .pending(&object(1))
            .expect("pending list")
            .is_empty()
    );
    assert_eq!(
        harness.state.chains()[&object(1)].phase,
        ChainPhase::Running(original)
    );
    let records = harness.state.precedents(&object(1)).expect("precedents");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].precedent, entry);
    assert_eq!(records[0].reuse_count, 0);
    harness.user(UserAction::Complete(object(1)), 40);
    assert_eq!(harness.state.nodes(&object(1)), Ok(1));
}

#[test]
fn reports_queue_in_arrival_order_until_all_are_judged() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 10);
    harness.send(1, SignalKind::ReportSuspected, 20);
    let first = harness.target(1);
    let mut report = harness.signal(1, SignalKind::ReportSuspected, 30);
    report.source = SignalSource::Monitor;
    report.evidence = Evidence::FactRange {
        first: crate::selfreg::signal::FactId::new(10),
        last: crate::selfreg::signal::FactId::new(12),
    };
    harness.execute(report.into(), 30);
    let pending = harness.state.pending(&object(1)).expect("pending list");
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0].target(), first);
    assert_eq!(pending[1].metadata.source, SignalSource::Monitor);
    assert!(matches!(pending[1].evidence, Evidence::FactRange { .. }));
    let entry = precedent(1_000, "工作消息");
    harness.allow(1, PrecedentChoice::New(entry.clone()), 40);
    assert_eq!(
        harness
            .state
            .pending(&object(1))
            .expect("pending list")
            .len(),
        1
    );
    assert!(matches!(
        harness.state.chains()[&object(1)].phase,
        ChainPhase::AwaitingJudgment(_)
    ));
    harness.allow(1, PrecedentChoice::Existing(entry.id), 50);
    assert_eq!(
        harness.state.precedents(&object(1)).expect("precedents")[0].reuse_count,
        1
    );
    assert!(matches!(
        harness.state.chains()[&object(1)].phase,
        ChainPhase::Running(_)
    ));
}

#[test]
fn failure_resets_only_its_chain_and_isolates_precedents_by_generation() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.user(UserAction::CreateChain(chain(3, TaskSpec::Open)), 0);
    harness.start(3, 5);
    harness.start(1, 10);
    harness.send(1, SignalKind::ReportSuspected, 20);
    let entry = precedent(1_000, "喝水");
    harness.allow(1, PrecedentChoice::New(entry.clone()), 30);
    harness.user(UserAction::Complete(object(1)), 40);
    harness.start(1, 50);
    harness.send(1, SignalKind::ReportSuspected, 60);
    let old_target = harness.target(1);
    harness.send(1, SignalKind::ReportSuspected, 70);
    let other = harness.state.chains()[&object(3)].clone();
    let events = harness.fail(1, 80);
    assert!(matches!(
        events.as_slice(),
        [Event::JudgedFail { .. }, Event::ChainReset { .. }]
    ));
    assert_eq!(harness.state.nodes(&object(1)), Ok(0));
    assert_eq!(harness.state.generation(&object(1)), Ok(1));
    assert_eq!(harness.state.chains()[&object(1)].phase, ChainPhase::Ready);
    assert!(
        harness
            .state
            .pending(&object(1))
            .expect("pending list")
            .is_empty()
    );
    assert!(
        harness
            .state
            .precedents(&object(1))
            .expect("precedents")
            .is_empty()
    );
    assert_eq!(harness.state.chains()[&object(3)], other);
    let stale = harness.command(UserAction::JudgeFail(old_target.clone()));
    assert_eq!(
        decide(&harness.state, &stale, &context(90)),
        Err(Error::Judgment {
            source: JudgmentError::StaleGeneration {
                expected: 1,
                actual: 0
            }
        })
    );
    let mut disguised = old_target;
    disguised.generation = 1;
    let stale = harness.command(UserAction::JudgeFail(disguised));
    assert_eq!(
        decide(&harness.state, &stale, &context(90)),
        Err(Error::Judgment {
            source: JudgmentError::StaleGeneration {
                expected: 1,
                actual: 0
            }
        })
    );
    harness.start(1, 100);
    harness.send(1, SignalKind::ReportSuspected, 110);
    let reuse = harness.command(UserAction::JudgeAllow {
        target: harness.target(1),
        precedent: PrecedentChoice::Existing(entry.id.clone()),
    });
    assert_eq!(
        decide(&harness.state, &reuse, &context(120)),
        Err(Error::Judgment {
            source: JudgmentError::UnknownPrecedent { id: entry.id }
        })
    );
    harness.allow(1, PrecedentChoice::New(precedent(1_001, "喝水")), 130);
    harness.user(UserAction::Complete(object(1)), 140);
    assert_eq!(harness.state.nodes(&object(1)), Ok(1));
    assert_eq!(
        replay(&harness.events).expect("replay generations"),
        harness.state
    );
}

#[test]
fn duplicate_text_returns_existing_id_and_does_not_modify_the_precedent() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 10);
    harness.send(1, SignalKind::ReportSuspected, 20);
    let entry = precedent(1_000, "上厕所");
    harness.allow(1, PrecedentChoice::New(entry.clone()), 30);
    harness.send(1, SignalKind::ReportSuspected, 40);
    let duplicate = harness.command(UserAction::JudgeAllow {
        target: harness.target(1),
        precedent: PrecedentChoice::New(precedent(1_001, " 上厕所 ")),
    });
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &duplicate, &context(50)),
        Err(Error::Judgment {
            source: JudgmentError::PrecedentTextExists {
                id: entry.id.clone()
            }
        })
    );
    assert_eq!(harness.state, before);
    harness.allow(1, PrecedentChoice::Existing(entry.id.clone()), 60);
    let records = harness.state.precedents(&object(1)).expect("precedents");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].precedent, entry);
    assert_eq!(records[0].reuse_count, 1);
}

#[test]
fn blank_text_invalid_machine_reference_and_reused_ids_fail_without_changes() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 10);
    harness.send(1, SignalKind::ReportSuspected, 20);
    for text in ["", " \n\t", "\u{3000}"] {
        let command = harness.command(UserAction::JudgeAllow {
            target: harness.target(1),
            precedent: PrecedentChoice::New(precedent(1_000, text)),
        });
        let before = harness.state.clone();
        assert_eq!(
            decide(&harness.state, &command, &context(30)),
            Err(Error::Judgment {
                source: JudgmentError::InvalidPrecedentText
            })
        );
        assert_eq!(harness.state, before);
    }
    let mut invalid = precedent(1_000, "允许消息");
    invalid.machine_condition = Some(MachineConditionRef {
        full_name: "rule/name".to_owned(),
        version: 0,
    });
    let command = harness.command(UserAction::JudgeAllow {
        target: harness.target(1),
        precedent: PrecedentChoice::New(invalid),
    });
    assert_eq!(
        decide(&harness.state, &command, &context(40)),
        Err(Error::Judgment {
            source: JudgmentError::InvalidMachineCondition
        })
    );
    harness.allow(1, PrecedentChoice::New(precedent(1_000, "允许消息")), 50);
    harness.send(1, SignalKind::ReportSuspected, 60);
    let command = harness.command(UserAction::JudgeAllow {
        target: harness.target(1),
        precedent: PrecedentChoice::New(precedent(1_000, "更改旧判例")),
    });
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &command, &context(70)),
        Err(Error::Judgment {
            source: JudgmentError::PrecedentIdExists {
                id: PrecedentId::new(request(1_000))
            }
        })
    );
    assert_eq!(harness.state, before);
}

#[test]
fn duplicate_and_old_task_judgments_never_target_a_new_pending_case() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 10);
    harness.send(1, SignalKind::ReportSuspected, 20);
    let old = harness.target(1);
    let command = harness.command(UserAction::JudgeAllow {
        target: old.clone(),
        precedent: PrecedentChoice::New(precedent(1_000, "喝水")),
    });
    harness.execute(command.clone(), 30);
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &command, &context(40)),
        Err(Error::Judgment {
            source: JudgmentError::AlreadyJudged {
                id: old.suspect.clone()
            }
        })
    );
    assert_eq!(harness.state, before);
    harness.user(UserAction::Complete(object(1)), 50);
    harness.start(1, 60);
    harness.send(1, SignalKind::ReportSuspected, 70);
    let before = harness.state.clone();
    let stale = harness.command(UserAction::JudgeFail(old.clone()));
    assert_eq!(
        decide(&harness.state, &stale, &context(80)),
        Err(Error::Judgment {
            source: JudgmentError::AlreadyJudged { id: old.suspect }
        })
    );
    assert_eq!(harness.state, before);
    assert_eq!(
        harness
            .state
            .pending(&object(1))
            .expect("pending list")
            .len(),
        1
    );
}

#[test]
fn external_reports_retain_evidence_and_cannot_apply_a_judgment_event() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 10);
    let source = SignalSource::External(
        "20000000-0000-0000-0000-000000000001"
            .parse()
            .expect("source uuid"),
    );
    let mut report = harness.signal(1, SignalKind::ReportSuspected, 20);
    report.source = source.clone();
    report.evidence = Evidence::External {
        observation: Observation::Absent,
    };
    harness.execute(report.into(), 20);
    let pending = harness.state.pending(&object(1)).expect("pending list");
    assert_eq!(pending[0].metadata.source, source);
    assert_eq!(
        pending[0].evidence,
        Evidence::External {
            observation: Observation::Absent
        }
    );
    assert_eq!(harness.state.nodes(&object(1)), Ok(0));
    let command = harness.command(UserAction::JudgeAllow {
        target: harness.target(1),
        precedent: PrecedentChoice::New(precedent(1_000, "传感器误报")),
    });
    let mut forged = decide(&harness.state, &command, &context(30)).expect("user judgment");
    let Event::JudgedAllow { metadata, .. } = &mut forged[0] else {
        panic!("allow event")
    };
    metadata.source = source;
    let before = harness.state.clone();
    assert_eq!(
        apply(&harness.state, &forged[0]),
        Err(Error::Event {
            source: EventError::InvalidEvent
        })
    );
    assert_eq!(harness.state, before);
    harness.execute(command, 30);
    assert!(matches!(
        harness.state.chains()[&object(1)].phase,
        ChainPhase::Running(_)
    ));
}

#[test]
fn reservation_expiry_failure_resets_only_the_reservation_chain() {
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.send(2, SignalKind::Reserve { count: None }, 10);
    harness.start(1, 20);
    harness.user(UserAction::Complete(object(1)), 30);
    let main = harness.state.chains()[&object(1)].clone();
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    harness.expire(900_100);
    assert!(matches!(
        harness.state.pending(&object(2)).expect("pending list")[0].reason,
        SuspicionReason::ReservationExpired { .. }
    ));
    harness.fail(2, 900_200);
    assert_eq!(harness.state.nodes(&object(2)), Ok(0));
    assert_eq!(harness.state.generation(&object(2)), Ok(1));
    assert_eq!(harness.state.chains()[&object(1)], main);
    assert!(matches!(
        harness.state.reservations()[&object(2)].phase,
        ReservationPhase::Ready
    ));
}

#[test]
fn allowing_expired_reservation_removes_only_that_stage_deadline() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    let mut definition = ReservationDefinition::two_stage(object(2), object(1));
    definition.stages[1].within = Some(Duration::from_secs(3));
    harness.user(UserAction::CreateReservation(definition.clone()), 0);
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    harness.expire(870_100);
    harness.allow(
        2,
        PrecedentChoice::New(precedent(1_000, "预约到时在室外")),
        870_200,
    );
    let reservation = &harness.state.reservations()[&object(2)];
    assert_eq!(reservation.definition, definition);
    let ReservationPhase::Waiting(active) = &reservation.phase else {
        panic!("allowed reservation")
    };
    assert_eq!(active.deadline, None);
    assert_eq!(active.stage, 0);
    harness.send(2, SignalKind::Immediate, 871_000);
    let ReservationPhase::Waiting(active) = &harness.state.reservations()[&object(2)].phase else {
        panic!("next stage")
    };
    assert_eq!(active.deadline, Some(UtcMillis::new(874_000)));
    harness.start(1, 872_000);
    assert_eq!(harness.state.nodes(&object(2)), Ok(1));
    assert_eq!(harness.state.generation(&object(2)), Ok(0));
}

#[test]
fn reservation_deadline_joins_existing_pending_reports_and_does_not_repeat() {
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.send(2, SignalKind::Reserve { count: None }, 100);
    harness.send(2, SignalKind::ReportSuspected, 200);
    harness.expire(900_100);
    assert_eq!(
        harness
            .state
            .pending(&object(2))
            .expect("pending list")
            .len(),
        2
    );
    let repeated = Command::Deadline(DeadlineCommand {
        request_uuid: request(900),
        reservation: object(2),
        generation: 1,
        stage: 0,
    });
    assert!(
        decide(&harness.state, &repeated, &context(900_200))
            .expect("repeat timer")
            .is_empty()
    );
    harness.allow(
        2,
        PrecedentChoice::New(precedent(1_000, "允许报告的行为")),
        900_300,
    );
    assert!(matches!(
        harness.state.reservations()[&object(2)].phase,
        ReservationPhase::AwaitingJudgment(_)
    ));
    harness.allow(
        2,
        PrecedentChoice::New(precedent(1_001, "允许本次预约超时")),
        900_400,
    );
    assert!(
        decide(&harness.state, &repeated, &context(900_500))
            .expect("expired timer")
            .is_empty()
    );
    harness.start(1, 900_600);
}

#[test]
fn unknown_case_wrong_object_and_early_judgment_fail_without_changes() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.user(UserAction::CreateChain(chain(3, TaskSpec::Open)), 0);
    harness.start(1, 10);
    harness.send(1, SignalKind::ReportSuspected, 30);
    let target = harness.target(1);
    let before = harness.state.clone();
    let early = harness.command(UserAction::JudgeFail(target.clone()));
    assert_eq!(
        decide(&harness.state, &early, &context(20)),
        Err(Error::Event {
            source: EventError::TimeOrder
        })
    );
    let mut wrong = target.clone();
    wrong.object = object(3);
    let command = harness.command(UserAction::JudgeFail(wrong));
    assert_eq!(
        decide(&harness.state, &command, &context(40)),
        Err(Error::Judgment {
            source: JudgmentError::UnknownSuspect { id: target.suspect }
        })
    );
    assert_eq!(harness.state, before);
    assert_eq!(
        harness.state.nodes(&object(999)),
        Err(Error::Operation {
            source: OperationError::UnknownObject
        })
    );
    assert_eq!(
        harness.state.generation(&object(999)),
        Err(Error::Operation {
            source: OperationError::UnknownObject
        })
    );
    assert_eq!(
        harness.state.pending(&object(999)),
        Err(Error::Operation {
            source: OperationError::UnknownObject
        })
    );
    assert_eq!(
        harness.state.precedents(&object(999)),
        Err(Error::Operation {
            source: OperationError::UnknownObject
        })
    );
}

#[test]
fn chain_reset_requires_its_user_fail_event_and_matching_metadata() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 10);
    harness.send(1, SignalKind::ReportSuspected, 20);
    let command = harness.command(UserAction::JudgeFail(harness.target(1)));
    let events = decide(&harness.state, &command, &context(30)).expect("fail events");
    assert_eq!(
        apply(&harness.state, &events[1]),
        Err(Error::Event {
            source: EventError::InvalidEvent
        })
    );
    let intermediate = apply(&harness.state, &events[0]).expect("record fail decision");
    let mut forged = events[1].clone();
    let Event::ChainReset { metadata, .. } = &mut forged else {
        panic!("reset event")
    };
    metadata.request_uuid = request(999);
    assert_eq!(
        apply(&intermediate, &forged),
        Err(Error::Event {
            source: EventError::InvalidEvent
        })
    );
    let reset = apply(&intermediate, &events[1]).expect("matching reset");
    assert_eq!(reset.generation(&object(1)), Ok(1));
    assert_eq!(reset.nodes(&object(1)), Ok(0));
}

#[test]
fn abandonment_enters_the_same_adjudication_path() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 10);
    harness.user(UserAction::Abandon(object(1)), 20);
    assert_eq!(
        harness.state.pending(&object(1)).expect("pending list")[0].reason,
        SuspicionReason::Abandoned
    );
    harness.allow(1, PrecedentChoice::New(precedent(1_000, "允许中断")), 30);
    assert!(matches!(
        harness.state.chains()[&object(1)].phase,
        ChainPhase::Running(_)
    ));
}

fn random(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    *seed
}

fn random_judgment(harness: &mut Harness, id: u64, value: u64, at: i64) {
    if value.is_multiple_of(3) {
        harness.fail(id, at);
    } else {
        let existing = harness
            .state
            .precedents(&object(id))
            .expect("precedents")
            .first()
            .map(|record| record.precedent.id.clone());
        let choice = if value.is_multiple_of(2)
            && let Some(id) = existing
        {
            PrecedentChoice::Existing(id)
        } else {
            PrecedentChoice::New(precedent(
                10_000 + harness.requests,
                &format!("允许情况 {}", harness.requests),
            ))
        };
        harness.allow(id, choice, at);
    }
}

fn random_main_step(harness: &mut Harness, id: u64, value: u64, at: i64) {
    match harness.state.chains()[&object(id)].phase.clone() {
        ChainPhase::Ready => {
            if id == 1
                && !matches!(
                    harness.state.reservations()[&object(2)].phase,
                    ReservationPhase::Ready
                )
            {
                random_reservation_step(harness, value, at);
            } else if value.is_multiple_of(4) {
                let mut definition = harness.state.chains()[&object(id)].definition.clone();
                definition.marker = format!("标志 {at}");
                harness.user(UserAction::UpdateChain(definition), at);
            } else {
                harness.start(id, at);
            }
        }
        ChainPhase::Running(_) => match value % 3 {
            0 => {
                harness.user(UserAction::Complete(object(id)), at);
            }
            1 => {
                harness.user(UserAction::Abandon(object(id)), at);
            }
            _ => {
                harness.send(id, SignalKind::ReportSuspected, at);
            }
        },
        ChainPhase::AwaitingJudgment(_) => {
            if value.is_multiple_of(5) {
                harness.send(id, SignalKind::ReportSuspected, at);
            } else {
                random_judgment(harness, id, value, at);
            }
        }
    }
}

fn random_reservation_step(harness: &mut Harness, value: u64, at: i64) {
    match harness.state.reservations()[&object(2)].phase.clone() {
        ReservationPhase::Ready => {
            if matches!(harness.state.chains()[&object(1)].phase, ChainPhase::Ready) {
                harness.send(2, SignalKind::Reserve { count: None }, at);
            } else {
                random_main_step(harness, 1, value, at);
            }
        }
        ReservationPhase::Waiting(active) => {
            if active
                .deadline
                .is_some_and(|deadline| UtcMillis::new(at) >= deadline)
            {
                harness.expire(at);
            } else if value.is_multiple_of(3) {
                harness.send(2, SignalKind::ReportSuspected, at);
            } else if active.definition.stages[active.stage].signal == StageSignal::Immediate {
                harness.send(2, SignalKind::Immediate, at);
            } else {
                harness.start(1, at);
            }
        }
        ReservationPhase::AwaitingJudgment(_) => random_judgment(harness, 2, value, at),
    }
}

#[test]
fn deterministic_random_sequences_replay_and_failed_commands_preserve_state() {
    for initial_seed in 0..8 {
        let mut seed = initial_seed;
        let mut harness = Harness::default();
        harness.single_reservation();
        harness.user(UserAction::CreateChain(chain(3, TaskSpec::Open)), 0);
        let mut definition = ReservationDefinition::two_stage(object(2), object(1));
        definition.stages[0].within = Some(Duration::from_secs(2));
        definition.stages[1].within = Some(Duration::from_secs(3));
        harness.user(UserAction::UpdateReservation(definition), 0);
        for step in 1..=96 {
            let value = random(&mut seed);
            let at = step * 1_000;
            match value % 3 {
                0 => random_main_step(&mut harness, 1, value, at),
                1 => random_main_step(&mut harness, 3, value, at),
                _ => random_reservation_step(&mut harness, value, at),
            }
            assert_eq!(
                replay(&harness.events).expect("replay legal sequence"),
                harness.state,
                "seed {initial_seed} step {step}"
            );
            let invalid = harness.command(UserAction::Complete(object(999)));
            let before = harness.state.clone();
            assert_eq!(
                decide(&harness.state, &invalid, &context(at)),
                Err(Error::Operation {
                    source: OperationError::UnknownObject
                })
            );
            assert_eq!(harness.state, before, "seed {initial_seed} step {step}");
        }
        let stored = serde_json::to_vec(&harness.events).expect("serialize sequence");
        let loaded: Vec<Event> = serde_json::from_slice(&stored).expect("deserialize sequence");
        assert_eq!(
            replay(loaded).expect("replay stored sequence"),
            harness.state
        );
    }
}

#[test]
fn monitor_settings_default_for_old_definitions_and_validate_configured_durations() {
    let definition = chain(1, TaskSpec::Open);
    let mut legacy = serde_json::to_value(&definition).expect("definition");
    legacy.as_object_mut().expect("object").remove("monitor");
    assert_eq!(
        serde_json::from_value::<ChainDefinition>(legacy).expect("legacy"),
        definition
    );
    let mut configured = definition;
    configured.monitor.grace = Duration::from_secs(2);
    configured.monitor.conditions = vec![MonitorCondition::Away {
        after: Duration::from_secs(9),
    }];
    configured.validate().expect("settings");
    assert_eq!(
        serde_json::from_str::<ChainDefinition>(
            &serde_json::to_string(&configured).expect("serialize")
        )
        .expect("deserialize"),
        configured
    );
    configured.monitor.grace = Duration::ZERO;
    assert!(configured.validate().is_err());
    configured.monitor.grace = Duration::from_secs(1);
    configured.monitor.conditions.push(MonitorCondition::Away {
        after: Duration::ZERO,
    });
    assert!(configured.validate().is_err());
    configured.monitor.conditions.clear();
    configured.monitor.version = 99;
    assert!(configured.validate().is_err());
}

#[test]
fn tray_abandon_replays_and_rejects_external_sources_and_absent_sessions() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    let command = Command::TrayAbandon {
        request_uuid: request(99),
        object: object(1),
    };
    assert!(decide(&harness.state, &command, &context(1)).is_err());
    harness.start(1, 0);
    let before = harness.state.clone();
    let mut events = harness.execute(command, 1);
    assert_eq!(events[0].metadata().source, SignalSource::Tray);
    assert_eq!(replay(&harness.events).expect("replay"), harness.state);
    let Event::SessionAbandoned { metadata } = &mut events[0] else {
        panic!("abandon");
    };
    metadata.source = SignalSource::External(
        "00000000-0000-0000-0000-000000000099"
            .parse()
            .expect("source"),
    );
    assert!(apply(&before, &events[0]).is_err());
}

#[test]
fn precedent_limits_count_characters_and_encoded_bytes_per_generation() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 1);
    harness
        .state
        .validate_precedent_text(&object(1), &"界".repeat(2000))
        .expect("2000 characters");
    assert_eq!(
        harness
            .state
            .validate_precedent_text(&object(1), &"界".repeat(2001)),
        Err(JudgmentError::PrecedentTextTooLong.into())
    );
    for i in 0..21 {
        harness.send(1, SignalKind::ReportSuspected, 10 + i * 2);
        let text = format!("{i:04}{}", "\x01".repeat(1996));
        harness
            .state
            .validate_precedent_text(&object(1), &text)
            .expect("within budget");
        harness.allow(
            1,
            PrecedentChoice::New(precedent(1000 + i as u64, &text)),
            11 + i * 2,
        );
    }
    let boundary = format!("{}aaaa", "\x01".repeat(814));
    harness
        .state
        .validate_precedent_text(&object(1), &boundary)
        .expect("exact byte budget");
    assert_eq!(
        harness
            .state
            .validate_precedent_text(&object(1), &(boundary + "a")),
        Err(JudgmentError::PrecedentBudgetExceeded.into())
    );
    harness.send(1, SignalKind::ReportSuspected, 60);
    harness.fail(1, 61);
    harness
        .state
        .validate_precedent_text(&object(1), &"界".repeat(2000))
        .expect("new generation budget");
}

#[test]
fn decide_rejects_precedent_above_character_limit() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 1);
    harness.send(1, SignalKind::ReportSuspected, 2);
    let command = harness.command(UserAction::JudgeAllow {
        target: harness.target(1),
        precedent: PrecedentChoice::New(precedent(1000, &"界".repeat(2001))),
    });
    assert_eq!(
        decide(&harness.state, &command, &context(3)),
        Err(JudgmentError::PrecedentTextTooLong.into())
    );
}

#[test]
fn decide_rejects_precedent_above_generation_budget() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(chain(1, TaskSpec::Open)), 0);
    harness.start(1, 1);
    for i in 0..21 {
        harness.send(1, SignalKind::ReportSuspected, 10 + i * 2);
        harness.allow(
            1,
            PrecedentChoice::New(precedent(
                1000 + i as u64,
                &format!("{i:04}{}", "\x01".repeat(1996)),
            )),
            11 + i * 2,
        );
    }
    harness.send(1, SignalKind::ReportSuspected, 60);
    let boundary = format!("{}aaaa", "\x01".repeat(814));
    let command = harness.command(UserAction::JudgeAllow {
        target: harness.target(1),
        precedent: PrecedentChoice::New(precedent(2000, &(boundary.clone() + "a"))),
    });
    assert_eq!(
        decide(&harness.state, &command, &context(61)),
        Err(JudgmentError::PrecedentBudgetExceeded.into())
    );
    harness.allow(1, PrecedentChoice::New(precedent(2000, &boundary)), 62);
    harness.send(1, SignalKind::ReportSuspected, 63);
    harness.allow(
        1,
        PrecedentChoice::Existing(PrecedentId::new(request(2000))),
        64,
    );
    assert_eq!(replay(&harness.events).expect("replay"), harness.state);
}
