use super::*;
use crate::signal::{
    Evidence, ObjectId, Observation, RequestId, Signal, SignalKind, SignalSource, SourceId,
    UtcMillis,
};
use std::{num::NonZeroU32, time::Duration};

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
            date: "1970-01-01".to_owned(),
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
        let ReservationPhase::Waiting(active) = &self.state.reservations()[&object(2)].phase else {
            panic!("test reservation must be waiting")
        };
        let command = Command::Deadline(DeadlineCommand {
            request_uuid: request(900),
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
        Err(Error::TaskNotComplete)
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
        Err(Error::PendingJudgment)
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
        Err(Error::UnexpectedSignal)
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
        Err(Error::ReservationOverdue)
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
        Err(Error::NotDue)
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
    let command = harness.command(UserAction::JudgeFail(object(1)));
    assert_eq!(
        decide(&harness.state, &command, &context(20)),
        Err(Error::AdjudicationNotImplemented)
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
        Err(Error::Busy)
    );
    let command = harness.command(UserAction::ArchiveReservation(object(2)));
    assert_eq!(
        decide(&harness.state, &command, &context(200)),
        Err(Error::Busy)
    );
}

#[test]
fn invalid_configuration_and_parameter_counts_are_rejected() {
    let mut definition = chain(1, TaskSpec::Open);
    definition.version = 99;
    assert_eq!(
        definition.validate(),
        Err(Error::UnsupportedVersion { version: 99 })
    );
    definition.version = 1;
    definition.marker = " ".to_owned();
    assert_eq!(definition.validate(), Err(Error::InvalidDefinition));
    definition.marker = "开始".to_owned();
    definition.task = TaskSpec::Fixed {
        duration: Duration::ZERO,
    };
    assert_eq!(definition.validate(), Err(Error::InvalidDuration));
    definition.task = TaskSpec::Fixed {
        duration: Duration::from_nanos(1),
    };
    assert_eq!(definition.validate(), Err(Error::InvalidDuration));
    let mut reservation = ReservationDefinition::new(object(2), object(1));
    reservation.stages.clear();
    assert_eq!(reservation.validate(), Err(Error::InvalidDefinition));
    reservation = ReservationDefinition::two_stage(object(2), object(1));
    reservation.stages[0].signal = StageSignal::StartTask;
    assert_eq!(reservation.validate(), Err(Error::InvalidDefinition));
    reservation = ReservationDefinition::new(object(2), object(1));
    reservation.per_count = Some(Duration::from_secs(7));
    assert_eq!(
        reservation.task(&TaskSpec::Open, None),
        Err(Error::InvalidCount)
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
            date: "1970-01-01".to_owned(),
            start: UtcMillis::new(i64::MAX - 2),
            end: UtcMillis::new(i64::MAX),
        },
    };
    let signal = harness.signal(1, SignalKind::Start { goal: None }, i64::MAX - 1);
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &signal.into(), &near_limit),
        Err(Error::Overflow)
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
    invalid.logical_day.date = "1970-02-30".to_owned();
    assert_eq!(
        decide(&harness.state, &command, &invalid),
        Err(Error::InvalidContext)
    );
    invalid = context(0);
    invalid.logical_day.end = UtcMillis::new(0);
    assert_eq!(
        decide(&harness.state, &command, &invalid),
        Err(Error::InvalidContext)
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
        Err(Error::ObjectExists)
    );
    harness.start(1, 100);
    let command = harness.command(UserAction::Complete(object(1)));
    let mut events = decide(&harness.state, &command, &context(200)).expect("completion event");
    let Event::SessionCompleted { node, .. } = &mut events[0] else {
        panic!("completion event")
    };
    *node = 99;
    let before = harness.state.clone();
    assert_eq!(apply(&harness.state, &events[0]), Err(Error::InvalidEvent));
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
        Err(Error::InvalidSignal)
    );
    harness.send(1, SignalKind::ReportSuspected, 300);
    assert!(matches!(
        harness.state.chains()[&object(1)].phase,
        ChainPhase::AwaitingJudgment(_)
    ));
}
