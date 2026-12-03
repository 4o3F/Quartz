use super::*;
use crate::core::app::selfreg::{CaptureBarrier, CaptureFactKind};
use crate::store::selfreg as storage;
use quartz_domain::{
    capture::{AvailabilityReason, MonoInstant, RunId, StopReason, Timestamp, UtcInstant},
    selfreg::{
        ctdp,
        signal::{ObjectId, RequestId, UtcMillis},
    },
};
use std::collections::BTreeSet;

fn object(value: u64) -> ObjectId {
    format!("00000000-0000-0000-0000-{value:012x}")
        .parse()
        .expect("object")
}
fn request(value: u64) -> RequestId {
    format!("00000000-0000-0000-0000-{value:012x}")
        .parse()
        .expect("request")
}
fn at(ms: u64) -> Timestamp {
    Timestamp {
        mono: MonoInstant::from_millis(ms),
        utc: UtcInstant::try_from(i64::try_from(ms).expect("time")).expect("utc"),
    }
}
fn running_fixture(
    observability: ctdp::Observability,
) -> (
    crate::data_tests::capture_fixture::Fixture,
    crate::rules::registry::RegistryShell,
    super::super::Selfreg,
) {
    use super::super::{Command, Request, Selfreg};
    let mut fixture = crate::data_tests::capture_fixture::Fixture::new(at(0));
    fixture.store.seed_categories().expect("categories");
    fixture
        .store
        .set_selfreg_enabled(crate::store::selfreg::Enablement::Enabled)
        .expect("enable");
    let mut registry = crate::rules::registry::RegistryShell::open(&mut fixture.store, at(0).utc)
        .expect("registry");
    let mut service = fixture
        .store
        .with_selfreg_writer(Selfreg::load)
        .expect("service");
    let definition = ctdp::ChainDefinition {
        version: 1,
        id: object(1),
        name: "Desk".to_owned(),
        marker: "Desk".to_owned(),
        task: ctdp::TaskSpec::Open,
        observability,
        default_unit_type: None,
        hierarchy: None,
        monitor: ctdp::MonitorSettings::default(),
    };
    for (uuid, action) in [
        (request(11), ctdp::UserAction::CreateChain(definition)),
        (
            request(10),
            ctdp::UserAction::Start {
                object: object(1),
                goal: None,
                unit_type: None,
            },
        ),
    ] {
        let command = Request {
            uuid: uuid.clone(),
            expected_version: service.snapshot().expect("snapshot").last_event_id,
            command: Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                request_uuid: uuid,
                action,
            })),
        };
        fixture
            .store
            .with_selfreg_writer(|connection| {
                service.handle(connection, &mut registry, command, &context(0))
            })
            .expect("start task");
    }
    (fixture, registry, service)
}
fn context(ms: i64) -> ctdp::Context {
    ctdp::Context {
        at: UtcMillis::new(ms),
        logical_day: ctdp::LogicalDay {
            date: "1970-01-01".to_owned(),
            start: UtcMillis::new(0),
            end: UtcMillis::new(86_400_000),
        },
    }
}

#[test]
fn plan_builder_ignores_off_computer_and_awaiting_judgment_tasks() {
    use super::super::{Command, Request};
    for observability in [
        ctdp::Observability::OffComputer,
        ctdp::Observability::OnComputer,
    ] {
        let (mut fixture, mut registry, mut service) = running_fixture(observability);
        let snapshot = service.snapshot().expect("snapshot");
        let plan =
            Plan::build(&mut fixture.store, &snapshot, registry.snapshots().load()).expect("plan");
        assert_eq!(
            plan.is_active(),
            observability == ctdp::Observability::OnComputer
        );
        let report = quartz_domain::selfreg::signal::Signal {
            source: quartz_domain::selfreg::signal::SignalSource::User,
            kind: quartz_domain::selfreg::signal::SignalKind::ReportSuspected,
            object: Some(object(1)),
            at: UtcMillis::new(1),
            request_uuid: request(12),
            evidence: quartz_domain::selfreg::signal::Evidence::None,
        };
        fixture
            .store
            .with_selfreg_writer(|connection| {
                service.handle(
                    connection,
                    &mut registry,
                    Request {
                        uuid: request(12),
                        expected_version: snapshot.last_event_id,
                        command: Command::Ctdp(ctdp::Command::Signal(report)),
                    },
                    &context(1),
                )
            })
            .expect("report");
        assert!(
            !Plan::build(
                &mut fixture.store,
                &service.snapshot().expect("pending"),
                registry.snapshots().load()
            )
            .expect("plan")
            .is_active()
        );
    }
}

#[test]
fn availability_evidence_survives_close_and_is_stored_as_fact_ids() {
    use super::super::{Command, MonitorCandidate, Request};
    use quartz_domain::capture::{CaptureEvent, SessionStatus, StopChange};
    use quartz_domain::selfreg::signal::{Evidence, Signal, SignalKind, SignalSource};
    let (mut fixture, mut registry, mut service) = running_fixture(ctdp::Observability::OnComputer);
    fixture.shell.enable_monitor_evidence();
    fixture.persist(
        at(0),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    fixture.persist(
        at(1),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    let row = fixture
        .core
        .monitoring_input()
        .availability
        .into_iter()
        .find(|row| row.reason == AvailabilityReason::Stopped(StopReason::Locked))
        .expect("locked row")
        .id;
    let run = RunId::new(1);
    let ids = fixture
        .shell
        .availability_evidence(run, row, row)
        .expect("committed mapping");
    fixture.persist(
        at(2),
        CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
    );
    assert_eq!(
        fixture.shell.availability_evidence(run, row, row),
        Some(ids)
    );
    assert!(
        fixture
            .store
            .with_selfreg_writer(|connection| storage::availability_evidence(
                connection,
                RunId::new(99),
                ids.0,
                ids.1
            ))
            .expect("wrong run")
            .is_none()
    );
    let candidate = MonitorCandidate {
        kind: CaptureFactKind::Availability,
        task: None,
        committed_ids: Some(ids),
        barrier: CaptureBarrier { run, sequence: 1 },
        first: row,
        last: row,
        signal: Signal {
            source: SignalSource::Monitor,
            kind: SignalKind::ReportSuspected,
            object: Some(object(1)),
            at: UtcMillis::new(1),
            request_uuid: request(20),
            evidence: Evidence::None,
        },
        expected_version: 2,
    };
    fixture
        .store
        .with_selfreg_writer(|connection| {
            service.handle(
                connection,
                &mut registry,
                Request {
                    uuid: request(20),
                    expected_version: 2,
                    command: Command::Monitor(Box::new(candidate)),
                },
                &context(2),
            )
        })
        .expect("monitor report");
    let snapshot = service.snapshot().expect("reported");
    let evidence = &snapshot.ctdp.pending(&object(1)).expect("pending")[0].evidence;
    assert_eq!(
        evidence,
        &Evidence::AvailabilityRange {
            first: quartz_domain::selfreg::signal::FactId::new(ids.0),
            last: quartz_domain::selfreg::signal::FactId::new(ids.1)
        }
    );
    let plan = Plan::build(&mut fixture.store, &snapshot, registry.snapshots().load())
        .expect("restart plan");
    assert!(!plan.is_active());
    assert_eq!(plan.sessions.values().next(), Some(&Some(request(20))));
    fixture.shell.disable_monitor_evidence();
    assert!(fixture.shell.availability_evidence(run, row, row).is_none());
}
