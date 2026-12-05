use super::*;
use crate::{
    core::app::selfreg::{
        adapters::signal::Request as ExternalRequest, calls::focus::protocol_error,
    },
    selfreg_external::{self as external, crypto::SecretKey},
};
use quartz_data::store::selfreg::test_support::SelfregTestSupport;
use quartz_domain::capture::MonoInstant;

struct Harness {
    data: Data,
    registry: external::Registry<external::crypto::test_support::FakeSecrets>,
    now: i64,
}
impl Harness {
    fn new() -> Self {
        let mut data = Data::new();
        data.ctdp(ctdp::UserAction::CreateChain(definition(3)));
        let mut reservation = ctdp::ReservationDefinition::two_stage(id(4), id(3));
        reservation.per_count = Some(Duration::from_secs(300));
        data.ctdp(ctdp::UserAction::CreateReservation(reservation));
        Self {
            data,
            registry: external::Registry::new(
                external::crypto::test_support::FakeSecrets::default(),
            )
            .expect("registry"),
            now: 1000,
        }
    }
    fn version(&self) -> u64 {
        self.data
            .service
            .snapshot()
            .expect("snapshot")
            .last_event_id as u64
    }
    fn receive(
        &mut self,
        request: ExternalRequest,
    ) -> Result<crate::core::app::selfreg::adapters::signal::Response, quartz_protocol::ProtocolError>
    {
        match &request {
            ExternalRequest::Sources(source) => {
                if !self.data.enabled {
                    return Err(error(quartz_protocol::ErrorKind::SelfregDisabled));
                }
                source.execute(&mut self.data.store.selfreg(), &mut self.registry, self.now)
            }
            ExternalRequest::Signal { op, envelope } => {
                let verified = self
                    .registry
                    .verify(
                        &mut self.data.store.selfreg().read(),
                        *op,
                        envelope,
                        external::AuthTime {
                            utc_ms: self.now,
                            mono: MonoInstant::from_millis(self.now as u64),
                        },
                    )
                    .map_err(|e| e.protocol_error())?;
                if !self.data.enabled {
                    return Err(error(quartz_protocol::ErrorKind::SelfregDisabled));
                }
                let command = crate::core::app::selfreg::external::request(verified)
                    .map_err(protocol_error)?;
                let mut context = context();
                context.at = UtcMillis::new(self.now);
                let result = self
                    .data
                    .service
                    .handle(
                        &mut self.data.store.selfreg(),
                        &mut self.data.rules,
                        command,
                        &context,
                    )
                    .map_err(protocol_error)?;
                crate::core::app::selfreg::adapters::signal::response(&request, &result.receipt)
            }
        }
    }
    fn focus(
        &mut self,
        request: crate::core::app::selfreg::calls::focus::WriteRequest,
    ) -> Result<crate::core::app::selfreg::calls::focus::Response, quartz_protocol::ProtocolError>
    {
        let command = Selfreg::wire_request(request.clone()).map_err(protocol_error)?;
        let result = self
            .data
            .service
            .handle(
                &mut self.data.store.selfreg(),
                &mut self.data.rules,
                command,
                &context(),
            )
            .map_err(protocol_error)?;
        crate::core::app::selfreg::focus::response(&request, &result.receipt)
    }
}
fn port(data: Arc<Mutex<Harness>>) -> SelfregPort {
    let read = data.clone();
    let signal = data.clone();
    SelfregPort::test_builder(move |r| read.lock().expect("data").data.read(r))
        .external(move |r| signal.lock().expect("data").receive(r))
        .focus(move |r| data.lock().expect("data").focus(r))
        .build()
}
fn signature(
    source: &serde_json::Value,
    n: u64,
    at: i64,
    body: serde_json::Value,
) -> wire::selfreg::SignedSignal {
    let mut value = body;
    value.as_object_mut().expect("fixture object").insert(
        "source_id".into(),
        source
            .pointer("/source/id")
            .expect("/source/id field")
            .clone(),
    );
    value
        .as_object_mut()
        .expect("fixture object")
        .insert("request_uuid".into(), json!(request(n)));
    value
        .as_object_mut()
        .expect("fixture object")
        .insert("at".into(), json!(at));
    value
        .as_object_mut()
        .expect("fixture object")
        .insert("evidence".into(), json!({"kind":"count","value":1}));
    let payload: wire::selfreg::ExternalSignal = serde_json::from_value(value).expect("payload");
    let key = SecretKey::from_hex(
        source
            .pointer("/secret")
            .expect("/secret field")
            .as_str()
            .expect("one-time secret"),
    )
    .expect("key");
    let kind = payload.signal_kind();
    let op = match kind {
        wire::selfreg::ExternalSignalKind::Start => quartz_protocol::Op::SignalStart,
        wire::selfreg::ExternalSignalKind::Reserve => quartz_protocol::Op::SignalReserve,
        wire::selfreg::ExternalSignalKind::Immediate => quartz_protocol::Op::SignalImmediate,
        wire::selfreg::ExternalSignalKind::Report => quartz_protocol::Op::SignalReport,
        wire::selfreg::ExternalSignalKind::PolicyEvidence => {
            quartz_protocol::Op::SignalPolicyEvidence
        }
        wire::selfreg::ExternalSignalKind::Heartbeat => quartz_protocol::Op::SignalHeartbeat,
    };
    crate::tests::sign_signal(op, &payload, at, &key).expect("signature")
}
async fn create(client: &mut MemoryClient, n: u64, rate: u32) -> serde_json::Value {
    ok(rpc(client,n,quartz_protocol::Op::SignalSourcesCreate,json!({"request_uuid":request(n),"expected_version":0,"name":"Automation","scopes":{"kinds":["start","reserve","immediate","report","policy_evidence","heartbeat"],"objects":[id(1),id(2),id(3),id(4),id(10)]},"rate":{"max_requests":rate,"window_seconds":60}})).await)
}
async fn send(
    client: &mut MemoryClient,
    n: u64,
    op: quartz_protocol::Op,
    envelope: &wire::selfreg::SignedSignal,
) -> quartz_protocol::ResponseOutcome {
    rpc(client, n, op, json!(envelope)).await
}
fn version(data: &Arc<Mutex<Harness>>) -> u64 {
    data.lock().expect("data").version()
}

#[tokio::test]
async fn all_external_signals_persist_the_source_and_reports_wait_for_user_judgment() {
    let data = Arc::new(Mutex::new(Harness::new()));
    let status = StatusPublisher::new(wire::InstanceId("external-e2e".into()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let port = port(data.clone());
    let mut ui_client =
        MemoryClient::connect(connection(port.clone(), &status, &database), ui()).await;
    let mut client = MemoryClient::connect(
        connection(port, &status, &database),
        quartz_protocol::HelloRole::External,
    )
    .await;
    let source = create(&mut ui_client, 3000, 100).await;
    for (n, op, body) in [
        (
            3001,
            quartz_protocol::Op::SignalReserve,
            json!({"kind":"reserve","object":id(4),"count":2}),
        ),
        (
            3002,
            quartz_protocol::Op::SignalImmediate,
            json!({"kind":"immediate","object":id(4),"generation":0,"stage":0}),
        ),
        (
            3003,
            quartz_protocol::Op::SignalStart,
            json!({"kind":"start","object":id(3),"goal":"Practice","unit_type":"running"}),
        ),
    ] {
        let mut body = body;
        body.as_object_mut()
            .expect("fixture object")
            .insert("expected_version".into(), json!(version(&data)));
        let signed = signature(&source, n, 1000, body);
        ok(send(&mut client, n, op, &signed).await);
    }
    let body = json!({"kind":"report","object":id(3),"expected_version":version(&data),"target":{"kind":"task","object":id(3),"generation":0,"session_uuid":request(3003)}});
    let signed = signature(&source, 3004, 1000, body);
    let report = ok(send(
        &mut client,
        3004,
        quartz_protocol::Op::SignalReport,
        &signed,
    )
    .await);
    assert_eq!(
        ok(send(
            &mut client,
            3005,
            quartz_protocol::Op::SignalReport,
            &signed
        )
        .await),
        report
    );
    {
        let data = data.lock().expect("data");
        let snapshot = data.data.service.snapshot().expect("snapshot");
        assert_eq!(snapshot.ctdp.generation(&id(3)).expect("generation"), 0);
        assert_eq!(snapshot.ctdp.pending(&id(3)).expect("pending").len(), 1);
        assert!(
            matches!(&snapshot.ctdp.chains()[&id(3)].phase,ctdp::ChainPhase::AwaitingJudgment(s) if s.unit_type.as_deref()==Some("running"))
        );
    }
    rejected(
        rpc(
            &mut client,
            3006,
            quartz_protocol::Op::FocusJudgeFail,
            json!({}),
        )
        .await,
        quartz_protocol::ErrorKind::Forbidden,
    );
    ok(rpc(&mut ui_client,3007,quartz_protocol::Op::FocusJudgeFail,json!({"request_uuid":request(3007),"expected_version":version(&data),"suspect":report.pointer("/suspect").expect("/suspect field")})).await);
    let body = json!({"kind":"policy_evidence","object":id(10),"expected_version":version(&data),"logical_day":{"date":"1970-01-01","start_utc_ms":0,"end_utc_ms":86400000},"anchor":"first_active","suggestion":"unsatisfied"});
    let signed = signature(&source, 3008, 1000, body);
    ok(send(
        &mut client,
        3008,
        quartz_protocol::Op::SignalPolicyEvidence,
        &signed,
    )
    .await);
    let before = version(&data);
    data.lock().expect("data").now = 2000;
    let signed = signature(
        &source,
        3009,
        2000,
        json!({"kind":"heartbeat","expected_version":before}),
    );
    let first = ok(send(
        &mut client,
        3009,
        quartz_protocol::Op::SignalHeartbeat,
        &signed,
    )
    .await);
    data.lock().expect("data").now = 3000;
    assert_eq!(
        ok(send(
            &mut client,
            3010,
            quartz_protocol::Op::SignalHeartbeat,
            &signed
        )
        .await),
        first
    );
    assert_eq!(version(&data), before);
    let mut data = data.lock().expect("data");
    let snapshot = data.data.service.snapshot().expect("snapshot");
    assert_eq!(snapshot.ctdp.generation(&id(3)).expect("generation"), 1);
    assert_eq!(snapshot.rsip.tree().len(), 1);
    assert_eq!(snapshot.rsip.internalized_days(&id(10)).expect("days"), 0);
    let events = data.data.store.selfreg().load_events().expect("events");
    let expected = quartz_domain::selfreg::signal::SignalSource::External(
        source
            .pointer("/source/id")
            .expect("/source/id field")
            .as_str()
            .expect("source")
            .parse()
            .expect("uuid"),
    );
    let external: Vec<_> = events
        .iter()
        .filter(|e| e.event.metadata().source == &expected)
        .collect();
    assert_eq!(external.len(), 6);
    assert!(external.iter().any(|e| matches!(&e.event,storage::Event::Rsip(rsip::Event::EvidenceRecorded { day:Some(day),anchor:Some(anchor),.. }) if day.date=="1970-01-01".parse::<jiff::civil::Date>().expect("logical date") && anchor=="first_active")));
    let row = data
        .data
        .store
        .selfreg()
        .load_external_source(
            source
                .pointer("/source/id")
                .expect("/source/id field")
                .as_str()
                .expect("id"),
        )
        .expect("source")
        .expect("row");
    assert_eq!(row.last_seen, Some(2000));
}
#[tokio::test]
async fn source_management_returns_secrets_once_and_revokes_old_credentials() {
    let data = Arc::new(Mutex::new(Harness::new()));
    let status = StatusPublisher::new(wire::InstanceId("sources".into()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let port = port(data.clone());
    let mut ui_client =
        MemoryClient::connect(connection(port.clone(), &status, &database), ui()).await;
    let mut client = MemoryClient::connect(
        connection(port, &status, &database),
        quartz_protocol::HelloRole::External,
    )
    .await;
    let source = create(&mut ui_client, 3100, 100).await;
    let retry = create(&mut ui_client, 3100, 100).await;
    assert!(retry.get("secret").is_none());
    assert_eq!(
        retry.pointer("/receipt").expect("/receipt field"),
        source.pointer("/receipt").expect("/receipt field")
    );
    let list = ok(rpc(
        &mut ui_client,
        3101,
        quartz_protocol::Op::SignalSourcesList,
        json!({}),
    )
    .await);
    assert!(
        !list.to_string().contains(
            source
                .pointer("/secret")
                .expect("/secret field")
                .as_str()
                .expect("secret")
        )
    );
    assert!(!list.to_string().contains("protected"));
    rejected(
        rpc(
            &mut client,
            3102,
            quartz_protocol::Op::SignalSourcesList,
            json!({}),
        )
        .await,
        quartz_protocol::ErrorKind::Forbidden,
    );
    for (n, enabled) in [(3103, false), (3105, true)] {
        ok(rpc(&mut ui_client,n,quartz_protocol::Op::SignalSourcesUpdate,json!({"request_uuid":request(n),"expected_version":version(&data),"source_id":source.pointer("/source/id").expect("/source/id field"),"expected_generation":1,"enabled":enabled,"name":"Updated"})).await);
        if !enabled {
            let signed = signature(
                &source,
                3104,
                1000,
                json!({"kind":"heartbeat","expected_version":version(&data)}),
            );
            rejected(
                send(
                    &mut client,
                    3104,
                    quartz_protocol::Op::SignalHeartbeat,
                    &signed,
                )
                .await,
                quartz_protocol::ErrorKind::SignalRejected,
            );
        }
    }
    let rotate = json!({"request_uuid":request(3106),"expected_version":version(&data),"source_id":source.pointer("/source/id").expect("/source/id field"),"expected_generation":1});
    let newer = ok(rpc(
        &mut ui_client,
        3106,
        quartz_protocol::Op::SignalSourcesRotate,
        rotate.clone(),
    )
    .await);
    assert_eq!(
        newer
            .pointer("/source/generation")
            .expect("/source/generation field"),
        2
    );
    assert!(
        ok(rpc(
            &mut ui_client,
            3107,
            quartz_protocol::Op::SignalSourcesRotate,
            rotate
        )
        .await)
        .get("secret")
        .is_none()
    );
    let old = signature(
        &source,
        3108,
        1000,
        json!({"kind":"heartbeat","expected_version":version(&data)}),
    );
    rejected(
        send(
            &mut client,
            3108,
            quartz_protocol::Op::SignalHeartbeat,
            &old,
        )
        .await,
        quartz_protocol::ErrorKind::SignalRejected,
    );
    let signed = signature(
        &newer,
        3109,
        1000,
        json!({"kind":"heartbeat","expected_version":version(&data)}),
    );
    ok(send(
        &mut client,
        3109,
        quartz_protocol::Op::SignalHeartbeat,
        &signed,
    )
    .await);
    ok(rpc(&mut ui_client,3110,quartz_protocol::Op::SignalSourcesDelete,json!({"request_uuid":request(3110),"expected_version":version(&data),"source_id":newer.pointer("/source/id").expect("/source/id field"),"expected_generation":2})).await);
    rejected(
        send(
            &mut client,
            3111,
            quartz_protocol::Op::SignalHeartbeat,
            &signed,
        )
        .await,
        quartz_protocol::ErrorKind::SignalRejected,
    );
}
#[tokio::test]
async fn authentication_scope_rate_and_disabled_errors_follow_the_required_order() {
    let data = Arc::new(Mutex::new(Harness::new()));
    let status = StatusPublisher::new(wire::InstanceId("signal-security".into()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let port = port(data.clone());
    let mut ui_client =
        MemoryClient::connect(connection(port.clone(), &status, &database), ui()).await;
    let mut client = MemoryClient::connect(
        connection(port, &status, &database),
        quartz_protocol::HelloRole::External,
    )
    .await;
    let source = create(&mut ui_client, 3200, 1).await;
    let signed = signature(
        &source,
        3201,
        1000,
        json!({"kind":"heartbeat","expected_version":version(&data)}),
    );
    let mut tampered = signed.clone();
    tampered.body.push(' ');
    rejected(
        send(
            &mut client,
            3201,
            quartz_protocol::Op::SignalHeartbeat,
            &tampered,
        )
        .await,
        quartz_protocol::ErrorKind::SignalRejected,
    );
    rejected(
        send(&mut client, 3202, quartz_protocol::Op::SignalStart, &signed).await,
        quartz_protocol::ErrorKind::SignalRejected,
    );
    let outside = signature(
        &source,
        3203,
        1000,
        json!({"kind":"start","object":id(99),"expected_version":version(&data)}),
    );
    rejected(
        send(
            &mut client,
            3203,
            quartz_protocol::Op::SignalStart,
            &outside,
        )
        .await,
        quartz_protocol::ErrorKind::SignalRejected,
    );
    let key = SecretKey::from_hex(
        source
            .pointer("/secret")
            .expect("/secret field")
            .as_str()
            .expect("secret"),
    )
    .expect("key");
    let forged_body = signed.body.replace("heartbeat", "judge_fail");
    let mut forbidden = signed.clone();
    forbidden.body = forged_body;
    {
        use hmac::Mac;
        forbidden.signature = quartz_domain::text::encode_hex(
            &external::auth::mac(
                &key,
                "/signal/heartbeat",
                forbidden.timestamp.as_str(),
                &forbidden.body,
            )
            .finalize()
            .into_bytes(),
        )
        .try_into()
        .expect("signature");
    }
    rejected(
        send(
            &mut client,
            3204,
            quartz_protocol::Op::SignalHeartbeat,
            &forbidden,
        )
        .await,
        quartz_protocol::ErrorKind::SignalRejected,
    );
    let mut expired = signed.clone();
    expired.timestamp = "-301".to_owned().try_into().expect("timestamp");
    rejected(
        send(
            &mut client,
            3205,
            quartz_protocol::Op::SignalHeartbeat,
            &expired,
        )
        .await,
        quartz_protocol::ErrorKind::SignalRejected,
    );
    ok(send(
        &mut client,
        3206,
        quartz_protocol::Op::SignalHeartbeat,
        &signed,
    )
    .await);
    rejected(
        send(
            &mut client,
            3207,
            quartz_protocol::Op::SignalHeartbeat,
            &signed,
        )
        .await,
        quartz_protocol::ErrorKind::SignalRateLimited,
    );
    let second = create(&mut ui_client, 3208, 10).await;
    let before = version(&data);
    {
        let mut data = data.lock().expect("data");
        data.data.enabled = false;
        data.data
            .store
            .set_selfreg_enabled(quartz_data::store::selfreg::Enablement::Disabled)
            .expect("disable");
    }
    let valid = signature(
        &second,
        3209,
        1000,
        json!({"kind":"heartbeat","expected_version":before}),
    );
    rejected(
        send(
            &mut client,
            3209,
            quartz_protocol::Op::SignalHeartbeat,
            &valid,
        )
        .await,
        quartz_protocol::ErrorKind::SelfregDisabled,
    );
    let mut unknown = valid.clone();
    unknown.source_id = wire::selfreg::ExternalSourceId(id(99).into());
    rejected(
        send(
            &mut client,
            3210,
            quartz_protocol::Op::SignalHeartbeat,
            &unknown,
        )
        .await,
        quartz_protocol::ErrorKind::SignalRejected,
    );
    assert_eq!(version(&data), before);
}

#[test]
fn a_failed_last_seen_write_rolls_back_signal_events_receipt_and_cache() {
    let mut harness = Harness::new();
    let source_request=crate::ipc::test_support::signal(quartz_protocol::Op::SignalSourcesCreate,json!({"request_uuid":request(3300),"expected_version":0,"name":"Atomic","scopes":{"kinds":["start"],"objects":[id(3)]},"rate":{"max_requests":10,"window_seconds":60}})).expect("source request");
    let source = serde_json::to_value(harness.receive(source_request).expect("source"))
        .expect("source JSON");
    let signed = signature(
        &source,
        3301,
        1000,
        json!({"kind":"start","object":id(3),"expected_version":harness.version()}),
    );
    let before = harness.data.service.snapshot().expect("snapshot");
    harness.data.store.selfreg().test_execute("CREATE TRIGGER fail_last_seen BEFORE UPDATE ON external_sources BEGIN SELECT RAISE(ABORT,'fail last seen'); END;").expect("trigger");
    let command = crate::ipc::test_support::signal(quartz_protocol::Op::SignalStart, json!(signed))
        .expect("signal");
    assert_eq!(
        harness.receive(command.clone()).expect_err("rollback"),
        error(quartz_protocol::ErrorKind::Internal)
    );
    assert_eq!(
        harness.data.service.snapshot().expect("unchanged cache"),
        before
    );
    assert!(
        harness
            .data
            .store
            .selfreg()
            .request(&request(3301))
            .expect("request lookup")
            .is_none()
    );
    assert_eq!(
        harness
            .data
            .store
            .selfreg()
            .last_event_id()
            .expect("event version"),
        before.last_event_id
    );
    harness
        .data
        .store
        .selfreg()
        .test_execute("DROP TRIGGER fail_last_seen;")
        .expect("remove trigger");
    harness.receive(command).expect("retry succeeds");
}
