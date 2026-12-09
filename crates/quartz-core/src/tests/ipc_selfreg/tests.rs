use quartz_data::store::selfreg::test_support::SelfregTestSupport;
use quartz_domain::selfreg::common;
#[cfg(windows)]
mod external_signals;
mod focus_writes;
mod policy_writes;
use super::*;
use crate::{
    core::app::selfreg::{Command, Request, Selfreg},
    ipc::{
        Services, StatusPublisher,
        connection::{Connection, ConnectionTimeouts, test_support::MemoryClient},
    },
};

use quartz_domain::selfreg::{
    ctdp, rsip,
    signal::{ObjectId, RequestId, UtcMillis},
};
use quartz_schema as wire;
use serde_json::json;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

fn id(n: u64) -> ObjectId {
    format!("00000000-0000-0000-0000-{n:012x}")
        .parse()
        .expect("id")
}
fn request(n: u64) -> RequestId {
    wire::Uuid::from(id(n)).into()
}
fn context() -> common::Context {
    common::Context {
        at: UtcMillis::new(1000),
        logical_day: common::LogicalDay {
            date: "1970-01-01".parse().expect("logical date"),
            start: UtcMillis::new(0),
            end: UtcMillis::new(86_400_000),
        },
    }
}
fn definition(n: u64) -> ctdp::ChainDefinition {
    ctdp::ChainDefinition {
        version: 1,
        id: id(n),
        name: format!("Chain {n}"),
        marker: "private marker".to_owned(),
        task: ctdp::TaskSpec::Open,
        observability: ctdp::Observability::OnComputer,
        default_unit_type: None,
        hierarchy: None,
        monitor: Default::default(),
    }
}
struct Data {
    store: Store,
    service: Selfreg,
    rules: quartz_data::rules::registry::RegistryShell,
    enabled: bool,
    next: u64,
    _directory: tempfile::TempDir,
}
impl Data {
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("database");
        let mut store =
            Store::open(&quartz_data::DataDirectory::new(directory.path())).expect("store");
        store.seed_categories().expect("categories");
        store
            .set_selfreg_enabled(quartz_data::store::selfreg::Enablement::Enabled)
            .expect("enable");
        let rules = quartz_data::rules::registry::RegistryShell::open(
            &mut store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("clock"),
        )
        .expect("rules");
        let service = Selfreg::load(&mut store.selfreg()).expect("load");
        let mut data = Self {
            store,
            service,
            rules,
            enabled: true,
            next: 100,
            _directory: directory,
        };
        data.ctdp(ctdp::UserAction::CreateChain(definition(1)));
        data.ctdp(ctdp::UserAction::CreateReservation(
            ctdp::ReservationDefinition::two_stage(id(2), id(1)),
        ));
        data.ctdp(ctdp::UserAction::Start {
            object: id(1),
            goal: Some("private goal".to_owned()),
            unit_type: None,
        });
        for n in [10, 11] {
            data.rsip(rsip::UserAction::Create(rsip::PolicyDefinition {
                version: 1,
                id: id(n),
                name: format!("Policy {n}"),
                description: "private description".to_owned(),
                kind: rsip::PolicyKind::Passive,
                evaluation: rsip::EvaluationMode::Manual,
                strengthenable: None,
            }));
        }
        data.rsip(rsip::UserAction::Light {
            policy: id(10),
            parent: None,
        });
        data.store
            .selfreg()
            .immediate(|tx| {
                tx.insert_external_source(&storage::ExternalSourceRecord {
                    id: 0,
                    uuid: id(20).to_string(),
                    name: "Sensor".to_owned(),
                    protected: Some(vec![7; 32]),
                    generation: 1,
                    scopes: storage::encode(&wire::selfreg::ExternalSourceScope {
                        kinds: vec![wire::selfreg::ExternalSignalKind::Heartbeat],
                        objects: vec![],
                    })
                    .expect("scopes"),
                    rate: storage::encode(&wire::selfreg::ExternalSourceRate {
                        max_requests: 10.try_into().expect("rate"),
                        window_seconds: 60.try_into().expect("window"),
                    })
                    .expect("rate"),
                    enabled: true,
                    created: 0,
                    rotated: None,
                    last_seen: None,
                    deleted: None,
                })
            })
            .expect("source");
        data
    }
    fn send(&mut self, command: Command) {
        self.next += 1;
        let request = Request {
            uuid: request(self.next),
            expected_version: self.service.snapshot().expect("snapshot").last_event_id,
            command,
        };
        self.service
            .handle(
                &mut self.store.selfreg(),
                &mut self.rules,
                request,
                &context(),
            )
            .expect("command");
    }
    fn ctdp(&mut self, action: ctdp::UserAction) {
        self.send(Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid: request(self.next + 1),
            action,
        })));
    }
    fn rsip(&mut self, action: rsip::UserAction) {
        self.send(Command::Rsip(rsip::Command::User(rsip::UserCommand {
            request_uuid: request(self.next + 1),
            base_version: self.service.snapshot().expect("snapshot").rsip.version(),
            action,
        })));
    }
    fn read(
        &mut self,
        request: ReadRequest,
    ) -> Result<crate::core::app::selfreg::calls::ReadResponse, quartz_protocol::ProtocolError>
    {
        use crate::core::app::selfreg::calls::{self, ReadResponse, ReadRoute};
        let snapshot = self
            .enabled
            .then(|| self.service.snapshot().expect("snapshot"));
        match ReadRoute::from(request) {
            ReadRoute::Projection(request) => {
                calls::execute(request, &mut self.store, snapshot, &context())
            }
            ReadRoute::Snapshot(instance_id) => self
                .store
                .read_selfreg(|read| {
                    calls::read_snapshot(read, snapshot.as_deref(), &context(), instance_id)
                })
                .map(|snapshot| ReadResponse::Snapshot(Arc::new(snapshot)))
                .map_err(crate::persistence::data_error::selfreg_read_error),
            ReadRoute::Preview(request) => {
                if !self.enabled {
                    return Err(error(quartz_protocol::ErrorKind::SelfregDisabled));
                }
                self.service
                    .preview_policy(request, &context())
                    .map_err(super::focus::protocol_error)
                    .map(ReadResponse::Preview)
            }
            ReadRoute::Evidence(request) => calls::evidence::execute(
                request,
                &mut self.store,
                snapshot,
                self.rules.snapshots().load(),
            )
            .map(|response| ReadResponse::Evidence(Box::new(response))),
        }
    }
    fn forbid_writes(&mut self) {
        {
            let conn = &mut self.store.selfreg();
            for table in [
                "protocol_objects",
                "protocol_events",
                "protocol_requests",
                "external_sources",
            ] {
                for action in ["INSERT", "UPDATE", "DELETE"] {
                    conn.test_execute(&format!("CREATE TRIGGER readonly_{table}_{action} BEFORE {action} ON {table} BEGIN SELECT RAISE(ABORT, 'read mutated storage'); END;")).expect("readonly guard");
                }
            }
        };
    }
}
fn port(data: Arc<Mutex<Data>>) -> SelfregPort {
    SelfregPort::test_builder(move |request| data.lock().expect("data").read(request)).build()
}
fn connection(
    port: SelfregPort,
    status: &StatusPublisher,
    database: &crate::persistence::query_dispatch::test_support::TestDatabase,
) -> Connection {
    let services = Services {
        mcp: tokio::sync::watch::channel(Default::default()).1,
        icons: crate::app_icons::IconPort::unavailable(),
        summary: crate::core::app::ports::summary::SummaryTask::channel(std::sync::Arc::new(|| {}))
            .task,
        writes: crate::ipc::WriteChannel::new().port,
        selfreg: port,
        queries: database.port.clone(),
        versions: database.versions.clone(),
        status: status.subscribe(),
        browser_streams: status.browser_streams(),
        browser: crate::ipc::browser::BrowserCapturePort::noop(),
        browser_hosts: crate::core::browser_hosts::test_support::in_memory_browser_hosts(),
        ui: Arc::new(|_| Ok(())),
        timed: crate::ipc::TimedPolicyPort::unavailable(),
    };
    let registry = crate::ipc::start_registry(&services);
    Connection {
        services,
        registry,
        timeouts: ConnectionTimeouts {
            hello: Duration::from_secs(3),
            close_flush: Duration::from_millis(20),
        },
        peer_pid: crate::ProcessId::new(std::process::id()),
    }
}
fn ui() -> quartz_protocol::HelloRole {
    quartz_protocol::HelloRole::Ui {
        ui: wire::UiHello {
            state: wire::UiState::Visible,
        },
    }
}
async fn rpc(
    client: &mut MemoryClient,
    id: u64,
    op: quartz_protocol::Op,
    body: serde_json::Value,
) -> quartz_protocol::ResponseOutcome {
    client
        .send_batch([quartz_protocol::Request {
            id: quartz_protocol::RequestId(id),
            op,
            body,
        }])
        .await;
    let quartz_protocol::Envelope::Response(response) = client.next().await else {
        panic!("response")
    };
    assert_eq!(response.id, Some(quartz_protocol::RequestId(id)));
    response.outcome
}
fn ok(outcome: quartz_protocol::ResponseOutcome) -> serde_json::Value {
    match outcome {
        quartz_protocol::ResponseOutcome::Ok { body } => body,
        other => panic!("{other:?}"),
    }
}
fn rejected(outcome: quartz_protocol::ResponseOutcome, code: quartz_protocol::ErrorKind) {
    let quartz_protocol::ResponseOutcome::Err { error } = outcome else {
        panic!("error")
    };
    assert_eq!(error, quartz_protocol::ProtocolError::new(code));
}

#[tokio::test]
async fn read_operations_round_trip_through_memory_transport_without_writes() {
    let data = Arc::new(Mutex::new(Data::new()));
    data.lock().expect("data").forbid_writes();
    let status = StatusPublisher::new(wire::InstanceId("selfreg-reads".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client =
        MemoryClient::connect(connection(port(data.clone()), &status, &database), ui()).await;
    let version = data
        .lock()
        .expect("data")
        .service
        .snapshot()
        .expect("snapshot")
        .last_event_id;
    let cases = [
        (quartz_protocol::Op::FocusChains, json!({"limit":1})),
        (quartz_protocol::Op::FocusGet, json!({"object":id(1)})),
        (quartz_protocol::Op::FocusHistory, json!({"limit":2})),
        (quartz_protocol::Op::PolicyLibrary, json!({})),
        (quartz_protocol::Op::PolicyTree, json!({})),
        (quartz_protocol::Op::PolicyHistory, json!({})),
        (
            quartz_protocol::Op::PolicyReview,
            json!({"logical_day":{"date":"1970-01-01","start_utc_ms":0,"end_utc_ms":86_400_000}}),
        ),
        (
            quartz_protocol::Op::PolicyPreviewExtinguish,
            json!({"object":id(10),"expected_version":version}),
        ),
        (quartz_protocol::Op::SignalSourcesList, json!({})),
    ];
    let mut bodies = Vec::new();
    for (index, (op, body)) in cases.into_iter().enumerate() {
        let body = ok(rpc(&mut client, index as u64 + 2, op, body).await);
        assert_eq!(body.pointer("/version").expect("/version field"), version);
        bodies.push(body);
    }
    let chains: wire::selfreg::FocusChainsResponse =
        serde_json::from_value(bodies.first().expect("fixture element 0").clone()).expect("chains");
    assert_eq!(chains.chains.len(), 1);
    assert!(chains.next.is_some());
    let state: wire::selfreg::FocusGetResponse =
        serde_json::from_value(bodies.get(1).expect("fixture element 1").clone()).expect("state");
    assert!(matches!(
        state.state.phase,
        wire::selfreg::FocusPhase::Running { .. }
    ));
    let history: wire::selfreg::SelfregHistoryResponse =
        serde_json::from_value(bodies.get(2).expect("fixture element 2").clone()).expect("history");
    assert_eq!(history.events.len(), 2);
    assert!(history.next.is_some());
    let next = ok(rpc(
        &mut client,
        20,
        quartz_protocol::Op::FocusHistory,
        json!({"after":history.next}),
    )
    .await);
    let next: wire::selfreg::SelfregHistoryResponse =
        serde_json::from_value(next).expect("next history");
    assert!(
        next.events
            .iter()
            .all(|event| event.id.0 > history.next.expect("cursor").0)
    );
    assert_eq!(
        bodies
            .get(3)
            .expect("response body")
            .pointer("/policies")
            .expect("/3/policies field")
            .as_array()
            .expect("library")
            .len(),
        1
    );
    assert_eq!(
        bodies
            .get(4)
            .expect("response body")
            .pointer("/nodes")
            .expect("/4/nodes field")
            .as_array()
            .expect("tree")
            .len(),
        1
    );
    assert_eq!(
        bodies
            .get(5)
            .expect("response body")
            .pointer("/events")
            .expect("/5/events field")
            .as_array()
            .expect("history")
            .len(),
        3
    );
    assert_eq!(
        bodies
            .get(6)
            .expect("response body")
            .pointer("/policies/0/result")
            .expect("/6/policies/0/result field"),
        "unknown"
    );
    assert_eq!(
        *bodies
            .get(7)
            .expect("response body")
            .pointer("/policies")
            .expect("/7/policies field"),
        json!([id(10)])
    );
    let sources: wire::selfreg::SignalSourcesListResponse =
        serde_json::from_value(bodies.get(8).expect("fixture element 8").clone()).expect("sources");
    assert_eq!(sources.sources.len(), 1);
    assert!(
        !bodies
            .get(8)
            .expect("fixture element 8")
            .to_string()
            .contains("secret")
    );
    assert!(
        !bodies
            .get(8)
            .expect("fixture element 8")
            .to_string()
            .contains("protected")
    );
    rejected(
        rpc(
            &mut client,
            21,
            quartz_protocol::Op::FocusGet,
            json!({"object":id(1),"extra":1}),
        )
        .await,
        quartz_protocol::ErrorKind::BadRequest,
    );
    rejected(
        rpc(
            &mut client,
            22,
            quartz_protocol::Op::PolicyPreviewExtinguish,
            json!({"object":id(10),"expected_version":0}),
        )
        .await,
        quartz_protocol::ErrorKind::VersionConflict {
            expected_version: wire::selfreg::SelfregVersion(0),
            current_version: wire::selfreg::SelfregVersion(version as u64),
        },
    );
    rejected(
        rpc(
            &mut client,
            23,
            quartz_protocol::Op::SignalSourcesCreate,
            json!({}),
        )
        .await,
        quartz_protocol::ErrorKind::BadRequest,
    );
}

#[tokio::test]
async fn cli_reads_but_cannot_subscribe_preview_or_list_sources() {
    let data = Arc::new(Mutex::new(Data::new()));
    let status = StatusPublisher::new(wire::InstanceId("selfreg-roles".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(port(data), &status, &database),
        quartz_protocol::HelloRole::Cli,
    )
    .await;
    ok(rpc(&mut client, 2, quartz_protocol::Op::FocusChains, json!({})).await);
    ok(rpc(&mut client, 3, quartz_protocol::Op::PolicyTree, json!({})).await);
    for (index, op, body) in [
        (
            4,
            quartz_protocol::Op::Subscribe,
            json!({"topics":["selfreg"]}),
        ),
        (5, quartz_protocol::Op::SignalSourcesList, json!({})),
        (
            6,
            quartz_protocol::Op::PolicyPreviewExtinguish,
            json!({"object":id(10),"expected_version":0}),
        ),
        (
            7,
            quartz_protocol::Op::Unsubscribe,
            json!({"topics":["selfreg"]}),
        ),
    ] {
        rejected(
            rpc(&mut client, index, op, body).await,
            quartz_protocol::ErrorKind::Forbidden,
        );
    }
}

#[tokio::test]
async fn disabled_reads_fail_and_subscription_returns_a_complete_disabled_snapshot() {
    let data = Arc::new(Mutex::new(Data::new()));
    {
        let mut data = data.lock().expect("data");
        data.enabled = false;
        data.forbid_writes();
    }
    let status = StatusPublisher::new(wire::InstanceId("disabled".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client =
        MemoryClient::connect(connection(port(data.clone()), &status, &database), ui()).await;
    for (index, op) in [
        (2, quartz_protocol::Op::FocusChains),
        (3, quartz_protocol::Op::PolicyTree),
        (4, quartz_protocol::Op::SignalSourcesList),
    ] {
        rejected(
            rpc(&mut client, index, op, json!({})).await,
            quartz_protocol::ErrorKind::SelfregDisabled,
        );
    }
    ok(rpc(
        &mut client,
        5,
        quartz_protocol::Op::Subscribe,
        json!({"topics":["selfreg"]}),
    )
    .await);
    let quartz_protocol::Envelope::Event(event) = client.next().await else {
        panic!("snapshot")
    };
    let snapshot: wire::selfreg::SelfregSnapshot =
        serde_json::from_value(event.body).expect("snapshot");
    assert!(!snapshot.enabled);
    assert!(snapshot.focus.is_empty());
    assert!(snapshot.policies.is_empty());
    assert_eq!(
        snapshot.version.0,
        data.lock()
            .expect("data")
            .service
            .snapshot()
            .expect("snapshot")
            .last_event_id as u64
    );
}

#[tokio::test]
async fn subscription_refreshes_latest_snapshot_and_reconnects_without_sensitive_fields() {
    let data = Arc::new(Mutex::new(Data::new()));
    {
        let mut data = data.lock().expect("data");
        let signal = quartz_domain::selfreg::signal::Signal {
            source: quartz_domain::selfreg::signal::SignalSource::User,
            kind: quartz_domain::selfreg::signal::SignalKind::ReportSuspected,
            object: Some(id(1)),
            at: context().at,
            request_uuid: request(data.next + 1),
            evidence: quartz_domain::selfreg::signal::Evidence::FactRange {
                first: quartz_domain::selfreg::signal::FactId::new(1),
                last: quartz_domain::selfreg::signal::FactId::new(2),
            },
        };
        data.send(Command::Ctdp(ctdp::Command::Signal(signal)));
    }
    let port = port(data.clone());
    let status = StatusPublisher::new(wire::InstanceId("selfreg-subscribe".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client =
        MemoryClient::connect(connection(port.clone(), &status, &database), ui()).await;
    ok(rpc(
        &mut client,
        2,
        quartz_protocol::Op::Subscribe,
        json!({"topics":["selfreg"]}),
    )
    .await);
    let quartz_protocol::Envelope::Event(event) = client.next().await else {
        panic!("first snapshot")
    };
    assert_eq!(event.topic, wire::topic::Topic::Selfreg);
    let text = event.body.to_string();
    for text_field in [
        "private goal",
        "private marker",
        "private description",
        "evidence",
        "title",
        "secret",
    ] {
        assert!(!text.contains(text_field));
    }
    let first: wire::selfreg::SelfregSnapshot =
        serde_json::from_value(event.body).expect("snapshot");
    assert_eq!(first.pending_count, 1);
    assert_eq!(first.focus.len(), 2);
    assert_eq!(first.policies.len(), 2);
    data.lock()
        .expect("data")
        .ctdp(ctdp::UserAction::CreateChain(definition(3)));
    port.notify_test_readers();
    let quartz_protocol::Envelope::Event(event) = client.next().await else {
        panic!("updated snapshot")
    };
    let latest: wire::selfreg::SelfregSnapshot =
        serde_json::from_value(event.body).expect("snapshot");
    assert!(latest.version > first.version);
    assert_eq!(latest.focus.len(), 3);
    let mut reconnected = MemoryClient::connect(connection(port, &status, &database), ui()).await;
    ok(rpc(
        &mut reconnected,
        2,
        quartz_protocol::Op::Subscribe,
        json!({"topics":["selfreg"]}),
    )
    .await);
    let quartz_protocol::Envelope::Event(event) = reconnected.next().await else {
        panic!("reconnected snapshot")
    };
    assert_eq!(
        serde_json::from_value::<wire::selfreg::SelfregSnapshot>(event.body).expect("snapshot"),
        latest
    );
}

#[tokio::test(start_paused = true)]
async fn outbox_coalesces_selfreg_after_250_ms_and_clears_unsubscriptions() {
    use futures_util::StreamExt;
    let snapshot = view::summary(
        Some(&Snapshot::default()),
        &context(),
        wire::InstanceId("outbox".to_owned()),
    )
    .expect("snapshot");
    let (write, read) = tokio::io::duplex(8192);
    let outbox = crate::ipc::outbox::OutboxTask::spawn(write);
    let mut frames = tokio_util::codec::FramedRead::new(read, quartz_protocol::frame_codec());
    outbox.handle.selfreg(Arc::new(snapshot.clone()));
    frames.next().await.expect("first").expect("frame");
    for version in 1..=20 {
        let mut snapshot = snapshot.clone();
        snapshot.version = wire::selfreg::SelfregVersion(version);
        outbox.handle.selfreg(Arc::new(snapshot));
    }
    tokio::time::advance(Duration::from_millis(249)).await;
    assert!(
        tokio::time::timeout(Duration::ZERO, frames.next())
            .await
            .is_err()
    );
    tokio::time::advance(Duration::from_millis(1)).await;
    let bytes = frames.next().await.expect("latest").expect("frame");
    let quartz_protocol::Envelope::Event(event) =
        quartz_protocol::decode_json(&bytes).expect("event")
    else {
        panic!("event")
    };
    assert_eq!(event.body.pointer("/version").expect("/version field"), 20);
    outbox.handle.selfreg(Arc::new(snapshot));
    outbox.handle.unsubscribe(wire::topic::Topic::Selfreg);
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(
        tokio::time::timeout(Duration::ZERO, frames.next())
            .await
            .is_err()
    );
}

#[test]
fn browser_sessions_reject_all_selfreg_reads_and_subscriptions() {
    let publisher = StatusPublisher::new(wire::InstanceId("roles".to_owned()));
    let status = publisher.subscribe();
    let mut session = crate::ipc::ConnectionSession::new(crate::ipc::AllowedRoles::Host);
    let hello = quartz_protocol::Envelope::Request(quartz_protocol::Request {
        id: quartz_protocol::RequestId(1),
        op: quartz_protocol::Op::Hello,
        body: json!({"proto":{"min":1,"max":1},"client_version":"test","role":"browser","browser":{"browser":"chrome","profile_instance_id":id(30)}}),
    });
    assert!(matches!(
        session.receive(hello, &status.borrow().status),
        crate::ipc::Action::BrowserHello { .. }
    ));
    for op in [
        quartz_protocol::Op::FocusChains,
        quartz_protocol::Op::FocusGet,
        quartz_protocol::Op::FocusHistory,
        quartz_protocol::Op::PolicyLibrary,
        quartz_protocol::Op::PolicyTree,
        quartz_protocol::Op::PolicyHistory,
        quartz_protocol::Op::PolicyReview,
        quartz_protocol::Op::PolicyPreviewExtinguish,
        quartz_protocol::Op::SignalSourcesList,
        quartz_protocol::Op::Subscribe,
    ] {
        let action = session.receive(
            quartz_protocol::Envelope::Request(quartz_protocol::Request {
                id: quartz_protocol::RequestId(2),
                op,
                body: json!({"topics":["selfreg"]}),
            }),
            &status.borrow().status,
        );
        let crate::ipc::Action::Reply(response) = action else {
            panic!("forbidden response")
        };
        rejected(response.outcome, quartz_protocol::ErrorKind::Forbidden);
        assert!(quartz_protocol::Role::External.authorize(op).is_err());
    }
}

#[tokio::test]
async fn publication_busy_retries_the_latest_snapshot_without_disconnecting() {
    let data = Arc::new(Mutex::new(Data::new()));
    let shared = data.clone();
    let mut reads = 0;
    let port = SelfregPort::test_builder(move |request| {
        reads += 1;
        if reads == 2 {
            return Err(error(quartz_protocol::ErrorKind::Busy));
        }
        shared.lock().expect("data").read(request)
    })
    .build();
    let status = StatusPublisher::new(wire::InstanceId("busy".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client =
        MemoryClient::connect(connection(port.clone(), &status, &database), ui()).await;
    ok(rpc(
        &mut client,
        2,
        quartz_protocol::Op::Subscribe,
        json!({"topics":["selfreg"]}),
    )
    .await);
    let quartz_protocol::Envelope::Event(_) = client.next().await else {
        panic!("first snapshot")
    };
    data.lock()
        .expect("data")
        .ctdp(ctdp::UserAction::CreateChain(definition(3)));
    port.notify_test_readers();
    let quartz_protocol::Envelope::Event(event) = client.next().await else {
        panic!("latest snapshot")
    };
    let snapshot: wire::selfreg::SelfregSnapshot =
        serde_json::from_value(event.body).expect("snapshot");
    assert_eq!(snapshot.focus.len(), 3);
}

#[test]
fn focus_chains_pages_keep_four_large_legacy_chains_readable() {
    // Legacy chains predate the precedent budget that decide enforces. The fixture decides
    // with short precedent texts, records the events, and replays them with the full legacy
    // texts, the way older event logs load.
    fn apply(state: &mut ctdp::State, log: &mut Vec<ctdp::Event>, command: ctdp::Command) {
        for event in ctdp::decide(state, &command, &context()).expect("decide") {
            *state = ctdp::apply(state, &event).expect("apply");
            log.push(event);
        }
    }
    let mut snapshot = Snapshot::default();
    let initial = snapshot.ctdp.clone();
    let mut log = Vec::new();
    for n in 1..=4 {
        let mut sequence = n * 1000;
        for action in [
            ctdp::UserAction::CreateChain(definition(n)),
            ctdp::UserAction::Start {
                object: id(n),
                goal: None,
                unit_type: None,
            },
        ] {
            sequence += 1;
            apply(
                &mut snapshot.ctdp,
                &mut log,
                ctdp::Command::User(ctdp::UserCommand {
                    request_uuid: request(sequence),
                    action,
                }),
            );
        }
        for index in 0..131 {
            sequence += 1;
            apply(
                &mut snapshot.ctdp,
                &mut log,
                ctdp::Command::Signal(quartz_domain::selfreg::signal::Signal {
                    source: quartz_domain::selfreg::signal::SignalSource::User,
                    kind: quartz_domain::selfreg::signal::SignalKind::ReportSuspected,
                    object: Some(id(n)),
                    at: context().at,
                    request_uuid: request(sequence),
                    evidence: quartz_domain::selfreg::signal::Evidence::None,
                }),
            );
            let target = snapshot
                .ctdp
                .pending(&id(n))
                .expect("pending")
                .first()
                .expect("fixture element 0")
                .target();
            sequence += 1;
            apply(
                &mut snapshot.ctdp,
                &mut log,
                ctdp::Command::User(ctdp::UserCommand {
                    request_uuid: request(sequence),
                    action: ctdp::UserAction::JudgeAllow {
                        target,
                        precedent: ctdp::PrecedentChoice::New(ctdp::Precedent {
                            id: ctdp::PrecedentId::new(request(sequence)),
                            text: format!("{index:04}"),
                            machine_condition: None,
                        }),
                    },
                }),
            );
        }
    }
    snapshot.ctdp = log.into_iter().fold(initial, |state, mut event| {
        if let ctdp::Event::JudgedAllow {
            precedent: ctdp::PrecedentChoice::New(precedent),
            ..
        } = &mut event
        {
            precedent.text = format!("{}{}", precedent.text, "x".repeat(1996));
        }
        ctdp::apply(&state, &event).expect("replay")
    });
    let mut data = Data::new();
    let snapshot = Arc::new(snapshot);
    let mut after = None;
    let mut seen = Vec::new();
    let mut pages = 0;
    loop {
        let body = crate::core::app::selfreg::calls::execute(
            ReadRequest::Chains(wire::selfreg::FocusChainsRequest {
                after: after.clone(),
                limit: None,
                archived: None,
            })
            .try_into()
            .expect("projection read"),
            &mut data.store,
            Some(snapshot.clone()),
            &context(),
        )
        .expect("page");
        assert!(serde_json::to_vec(&body).expect("encoded page").len() <= 768 * 1024);
        let crate::core::app::selfreg::calls::ReadResponse::Chains(page) = body else {
            panic!("chains response")
        };
        assert!(!page.chains.is_empty());
        for chain in page.chains {
            assert_eq!(chain.precedents.len(), 131);
            let object = view::definition_id(&chain.definition).clone();
            let body = crate::core::app::selfreg::calls::execute(
                ReadRequest::Get(wire::selfreg::FocusGetRequest {
                    object: object.clone(),
                })
                .try_into()
                .expect("projection read"),
                &mut data.store,
                Some(snapshot.clone()),
                &context(),
            )
            .expect("single object");
            assert!(
                serde_json::to_vec(&body).expect("encoded object").len()
                    < quartz_protocol::MAX_FRAME_LEN
            );
            seen.push(object);
        }
        pages += 1;
        let Some(next) = page.next else {
            break;
        };
        assert!(after.as_ref().is_none_or(|old| old < &next));
        after = Some(next);
    }
    assert!(pages > 1);
    assert_eq!(
        seen,
        (1..=4)
            .map(|n| wire::selfreg::ProtocolObjectId(id(n).into()))
            .collect::<Vec<wire::selfreg::ProtocolObjectId>>()
    );
}

#[test]
fn pending_reads_supply_task_minute_and_grace_without_writing_storage() {
    let mut data = Data::new();
    data.ctdp(ctdp::UserAction::Abandon(id(1)));
    data.forbid_writes();
    let crate::core::app::selfreg::calls::ReadResponse::Get(response) = data
        .read(ReadRequest::Get(wire::selfreg::FocusGetRequest {
            object: wire::selfreg::ProtocolObjectId(id(1).into()),
        }))
        .expect("pending read")
    else {
        panic!("focus state response")
    };
    let pending = response.state.pending.first().expect("pending event");
    let summary = pending.summary.as_ref().expect("summary facts");
    assert_eq!(summary.task_elapsed_minute, Some(1));
    assert_eq!(summary.grace_ms, Some(15_000));
    assert!(summary.trigger.is_none());
    assert!(summary.observed_ms.is_none());
}
