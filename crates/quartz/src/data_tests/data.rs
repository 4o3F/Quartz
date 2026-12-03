use diesel::connection::SimpleConnection;
use quartz_data::store::data::test_support::{
    insert_closed_interval, open_test_store, seed_parents,
};
use quartz_data::store::enums::CaptureLevel;
use quartz_domain::{
    capture::{UtcInstant, limits::UTC_DAY_MS},
    facts::QueryRange,
};
#[test]
fn delete_subject_marks_selfreg_evidence_redacted_and_appends_history_marker() {
    use crate::{
        core::app::selfreg::{Command, Request, Selfreg},
        rules::registry::RegistryShell,
        store::selfreg as storage,
    };
    use quartz_domain::selfreg::{
        ctdp,
        signal::{
            Evidence, FactId, ObjectId, RequestId, Signal, SignalKind, SignalSource, UtcMillis,
        },
    };
    let (_temp, _directory, mut store) = open_test_store();
    let (run, clock, app) = seed_parents(&mut store);
    let fact = insert_closed_interval(
        &mut store,
        run,
        clock,
        app,
        None,
        10..50,
        CaptureLevel::Full,
    );
    store.writer.batch_execute("INSERT INTO settings(key,value) VALUES('selfreg.enabled','true') ON CONFLICT(key) DO UPDATE SET value='true';").expect("enable");
    let now = UtcInstant::try_from(UTC_DAY_MS).expect("now");
    store.seed_categories().expect("categories");
    let mut registry = RegistryShell::open(&mut store, now).expect("registry");
    let mut service = store.with_selfreg_writer(Selfreg::load).expect("selfreg");
    let object: ObjectId = "00000000-0000-4000-8000-000000000001"
        .parse()
        .expect("object");
    let context = ctdp::Context {
        at: UtcMillis::new(25),
        logical_day: ctdp::LogicalDay {
            date: "1970-01-01".into(),
            start: UtcMillis::new(0),
            end: UtcMillis::new(UTC_DAY_MS),
        },
    };
    let actions = [
        ctdp::UserAction::CreateChain(ctdp::ChainDefinition {
            version: 1,
            id: object.clone(),
            name: "Chain".into(),
            marker: "Desk".into(),
            task: ctdp::TaskSpec::Open,
            observability: ctdp::Observability::OnComputer,
            default_unit_type: None,
            hierarchy: None,
            monitor: Default::default(),
        }),
        ctdp::UserAction::Start {
            object: object.clone(),
            goal: None,
            unit_type: None,
        },
    ];
    for (index, action) in actions.into_iter().enumerate() {
        let uuid: RequestId = format!("00000000-0000-4000-8000-{:012}", index + 10)
            .parse()
            .expect("request");
        let request = Request {
            uuid: uuid.clone(),
            expected_version: service.snapshot().expect("snapshot").last_event_id,
            command: Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                request_uuid: uuid,
                action,
            })),
        };
        store
            .with_selfreg_writer(|conn| service.handle(conn, &mut registry, request, &context))
            .expect("command");
    }
    let uuid: RequestId = "00000000-0000-4000-8000-000000000020"
        .parse()
        .expect("report");
    let evidence = Evidence::FactRange {
        first: FactId::new(fact as u64),
        last: FactId::new(fact as u64),
    };
    let request = Request {
        uuid: uuid.clone(),
        expected_version: service.snapshot().expect("snapshot").last_event_id,
        command: Command::Ctdp(ctdp::Command::Signal(Signal {
            source: SignalSource::User,
            kind: SignalKind::ReportSuspected,
            object: Some(object),
            at: context.at,
            request_uuid: uuid.clone(),
            evidence: evidence.clone(),
        })),
    };
    store
        .with_selfreg_writer(|conn| service.handle(conn, &mut registry, request, &context))
        .expect("report");
    assert!(
        storage::redaction::evidence_available(&mut store.writer, &uuid, &evidence)
            .expect("available")
    );
    store
        .delete_subject(
            QueryRange { start: 20, end: 30 },
            now,
            &quartz_protocol::data::DataDeleteSubject::App {
                exe: "editor.exe".into(),
            },
        )
        .expect("delete");
    assert!(
        !storage::redaction::evidence_available(&mut store.writer, &uuid, &evidence)
            .expect("redacted despite retained fact id")
    );
    assert!(
        storage::load_events(&mut store.writer)
            .expect("events")
            .iter()
            .any(|row| matches!(
                row.event,
                storage::Event::HistoryRedacted {
                    affected: false,
                    ..
                }
            ))
    );
    store
        .with_selfreg_writer(|conn| service.rebuild(conn))
        .expect("replay");
    assert!(service.snapshot().expect("state").incomplete.is_empty());
}
