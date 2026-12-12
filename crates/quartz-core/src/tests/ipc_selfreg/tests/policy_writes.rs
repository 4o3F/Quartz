use super::*;
use crate::core::app::selfreg::calls::{focus::protocol_error, policy::WriteRequest};
use crate::core::app::selfreg::policy::StartPolicyExt;
use quartz_domain::selfreg::common;
use std::sync::atomic::{AtomicI64, Ordering};

fn now(at: i64) -> common::Context {
    let index = at / 86_400_000;
    common::Context {
        at: UtcMillis::new(at),
        logical_day: common::LogicalDay {
            date: format!("1970-01-{:02}", index + 1)
                .parse()
                .expect("logical date"),
            start: UtcMillis::new(index * 86_400_000),
            end: UtcMillis::new((index + 1) * 86_400_000),
        },
    }
}
fn logical_day(index: i64) -> serde_json::Value {
    json!({"date":format!("1970-01-{:02}", index + 1),"start_utc_ms":index*86_400_000,"end_utc_ms":(index+1)*86_400_000})
}
fn definition(n: u64) -> serde_json::Value {
    json!({"version":1,"id":id(n),"name":format!("Policy {n}"),"description":"Daily practice","kind":"passive","evaluation":{"kind":"manual"}})
}
fn write(
    data: &mut Data,
    request: WriteRequest,
    at: i64,
) -> Result<wire::selfreg::SelfregReceipt, quartz_protocol::ProtocolError> {
    let prepared = Selfreg::policy_request(request).map_err(protocol_error)?;
    let result = data
        .service
        .handle(
            &mut data.store.selfreg(),
            &mut data.rules,
            prepared,
            &now(at),
        )
        .map_err(protocol_error)?;
    crate::core::app::selfreg::calls::receipt(&result.receipt)
}
fn evaluate(
    data: &mut Data,
    request: wire::selfreg::PolicyEvaluateRequest,
    at: i64,
) -> Result<wire::selfreg::PolicyEvaluateResponse, quartz_protocol::ProtocolError> {
    if !data.enabled {
        return Err(error(quartz_protocol::ErrorKind::SelfregDisabled));
    }
    let input = data
        .service
        .policy_evaluation(request, &now(at), jiff::tz::TimeZone::UTC)
        .map_err(protocol_error)?;
    let mut runner = crate::persistence::query_runner::QueryRunner::default();
    let (reply, mut received) = tokio::sync::oneshot::channel();
    runner
        .start_policy(
            &mut data.store,
            &data.service,
            input,
            data.rules.snapshots().load(),
            reply,
        )
        .map_err(|e| crate::persistence::data_error::query_error(&e))?;
    for _ in 0..1000 {
        if let Ok(result) = received.try_recv() {
            return result;
        }
        runner
            .step(&mut data.store)
            .map_err(|e| crate::persistence::data_error::query_error(&e))?;
    }
    panic!("evaluation did not finish")
}
fn policy_port(data: Arc<Mutex<Data>>, clock: Arc<AtomicI64>) -> SelfregPort {
    let read_data = data.clone();
    let write_data = data.clone();
    let read_clock = clock.clone();
    let write_clock = clock.clone();
    SelfregPort::test_builder(move |request| {
        let mut data = read_data.lock().expect("data");
        if let ReadRequest::Preview(request) = request {
            if !data.enabled {
                return Err(error(quartz_protocol::ErrorKind::SelfregDisabled));
            }
            return data
                .service
                .preview_policy(request, &now(read_clock.load(Ordering::Relaxed)))
                .map_err(protocol_error)
                .map(crate::core::app::selfreg::calls::ReadResponse::Preview);
        }
        data.read(request)
    })
    .policy(move |request| {
        write(
            &mut write_data.lock().expect("data"),
            request,
            write_clock.load(Ordering::Relaxed),
        )
    })
    .policy_evaluate(move |request| {
        evaluate(
            &mut data.lock().expect("data"),
            request,
            clock.load(Ordering::Relaxed),
        )
    })
    .build()
}
fn version(data: &Arc<Mutex<Data>>) -> u64 {
    data.lock()
        .expect("data")
        .service
        .snapshot()
        .expect("snapshot")
        .last_event_id as u64
}
async fn execute(
    client: &mut MemoryClient,
    data: &Arc<Mutex<Data>>,
    n: u64,
    op: quartz_protocol::Op,
    mut fields: serde_json::Value,
) -> serde_json::Value {
    fields
        .as_object_mut()
        .expect("fixture object")
        .insert("request_uuid".into(), json!(request(n)));
    fields.as_object_mut().expect("fixture object").insert(
        "expected_version".into(),
        json!(if op == quartz_protocol::Op::PolicyCreate {
            0
        } else {
            version(data)
        }),
    );
    ok(rpc(client, n, op, fields).await)
}
async fn preview(
    client: &mut MemoryClient,
    data: &Arc<Mutex<Data>>,
    n: u64,
    object: u64,
) -> serde_json::Value {
    ok(rpc(
        client,
        n,
        quartz_protocol::Op::PolicyPreviewExtinguish,
        json!({"object":id(object),"expected_version":version(data)}),
    )
    .await)
}
#[test]
fn policy_creation_reuses_the_receipt_when_request_and_policy_share_an_id() {
    let mut data = Data::new();
    let mut create: wire::selfreg::PolicyCreateRequest = serde_json::from_value(json!({
        "request_uuid": id(42), "expected_version": wire::selfreg::SELFREG_CREATE_VERSION,
        "definition": definition(42),
    }))
    .expect("create request");
    let first = write(&mut data, WriteRequest::Create(create.clone()), 1000).expect("create");
    let replay = write(&mut data, WriteRequest::Create(create.clone()), 2000).expect("retry");
    assert_eq!(replay, first);
    create.definition.name = "Changed".into();
    let error = write(&mut data, WriteRequest::Create(create), 3000).expect_err("conflict");
    assert_eq!(error.kind, quartz_protocol::ErrorKind::RequestConflict);
    assert_eq!(
        data.service.snapshot().expect("snapshot").last_event_id as u64,
        first.state_version.0
    );
}

#[tokio::test]
async fn policy_writes_roundtrip_daily_limit_cascade_archive_and_replay() {
    let data = Arc::new(Mutex::new(Data::new()));
    let clock = Arc::new(AtomicI64::new(1000));
    let status = StatusPublisher::new(wire::InstanceId("policy-writes".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(policy_port(data.clone(), clock.clone()), &status, &database),
        ui(),
    )
    .await;
    execute(
        &mut client,
        &data,
        2000,
        quartz_protocol::Op::PolicyCreate,
        json!({"definition":definition(12)}),
    )
    .await;
    let mut edited = definition(12);
    edited
        .as_object_mut()
        .expect("fixture object")
        .insert("name".into(), json!("Edited"));
    execute(
        &mut client,
        &data,
        2001,
        quartz_protocol::Op::PolicyUpdate,
        json!({"definition":edited}),
    )
    .await;
    rejected(rpc(&mut client, 2002, quartz_protocol::Op::PolicyLight, json!({"request_uuid":request(2002),"expected_version":version(&data),"object":id(11),"parent":id(10)})).await, quartz_protocol::ErrorKind::BadRequest);
    clock.store(86_401_000, Ordering::Relaxed);
    execute(
        &mut client,
        &data,
        2003,
        quartz_protocol::Op::PolicyLight,
        json!({"object":id(11),"parent":id(10),"explanation":"A daily habit"}),
    )
    .await;
    let p = preview(&mut client, &data, 2004, 10).await;
    assert_eq!(
        *p.pointer("/policies").expect("/policies field"),
        json!([id(10), id(11)])
    );
    let body = json!({"request_uuid":request(2005),"expected_version":version(&data),"object":id(10),"preview_token":p.pointer("/token").expect("/token field"),"confirmation":"confirmed"});
    let receipt = ok(rpc(
        &mut client,
        2005,
        quartz_protocol::Op::PolicyExtinguish,
        body.clone(),
    )
    .await);
    assert_eq!(
        ok(rpc(
            &mut client,
            2006,
            quartz_protocol::Op::PolicyExtinguish,
            body
        )
        .await),
        receipt
    );
    execute(
        &mut client,
        &data,
        2007,
        quartz_protocol::Op::PolicyArchive,
        json!({"object":id(12)}),
    )
    .await;
    let library = ok(rpc(
        &mut client,
        2008,
        quartz_protocol::Op::PolicyLibrary,
        json!({"archived":"all"}),
    )
    .await);
    let policies = library
        .pointer("/policies")
        .expect("/policies field")
        .as_array()
        .expect("policies");
    assert_eq!(
        policies
            .iter()
            .filter(|p| p.pointer("/archived").expect("/archived field") == true)
            .count(),
        1
    );
    assert!(
        policies
            .iter()
            .all(|p| p.pointer("/lit").expect("/lit field") == false)
    );
    let mut data = data.lock().expect("data");
    let snapshot = data.service.snapshot().expect("snapshot");
    Selfreg::load(&mut data.store.selfreg())
        .map(|service| assert_eq!(service.snapshot().expect("replayed"), snapshot))
        .expect("replay");
    assert_eq!(
        snapshot.rsip.policy(&id(12)).expect("archived").status,
        rsip::PolicyStatus::Archived
    );
    let events = data.store.selfreg().load_events().expect("events");
    assert!(events.iter().any(|stored| matches!(&stored.event, storage::Event::Rsip(rsip::Event::PolicyLit { explanation: Some(text), .. }) if text == "A daily habit")));
}
#[tokio::test]
async fn extinguish_requires_an_issued_matching_current_unexpired_preview() {
    let data = Arc::new(Mutex::new(Data::new()));
    let clock = Arc::new(AtomicI64::new(1000));
    let status = StatusPublisher::new(wire::InstanceId("policy-tickets".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(policy_port(data.clone(), clock.clone()), &status, &database),
        ui(),
    )
    .await;
    let p = preview(&mut client, &data, 2100, 10).await;
    let base = json!({"request_uuid":request(2101),"expected_version":version(&data),"object":id(10),"preview_token":p.pointer("/token").expect("/token field"),"confirmation":"confirmed"});
    let mut missing = base.clone();
    missing
        .as_object_mut()
        .expect("body")
        .remove("preview_token");
    rejected(
        rpc(
            &mut client,
            2101,
            quartz_protocol::Op::PolicyExtinguish,
            missing,
        )
        .await,
        quartz_protocol::ErrorKind::BadRequest,
    );
    let mut forged = base.clone();
    forged
        .as_object_mut()
        .expect("fixture object")
        .insert("preview_token".into(), json!("unknown"));
    rejected(
        rpc(
            &mut client,
            2102,
            quartz_protocol::Op::PolicyExtinguish,
            forged,
        )
        .await,
        quartz_protocol::ErrorKind::SelfregPreviewStale,
    );
    let mut wrong = base.clone();
    wrong
        .as_object_mut()
        .expect("fixture object")
        .insert("object".into(), json!(id(11)));
    rejected(
        rpc(
            &mut client,
            2103,
            quartz_protocol::Op::PolicyExtinguish,
            wrong,
        )
        .await,
        quartz_protocol::ErrorKind::SelfregPreviewStale,
    );
    clock.store(601001, Ordering::Relaxed);
    rejected(
        rpc(
            &mut client,
            2104,
            quartz_protocol::Op::PolicyExtinguish,
            base.clone(),
        )
        .await,
        quartz_protocol::ErrorKind::SelfregPreviewStale,
    );
    clock.store(1000, Ordering::Relaxed);
    execute(
        &mut client,
        &data,
        2105,
        quartz_protocol::Op::PolicyUpdate,
        json!({"definition":definition(11)}),
    )
    .await;
    let mut changed = base;
    changed
        .as_object_mut()
        .expect("fixture object")
        .insert("expected_version".into(), json!(version(&data)));
    rejected(
        rpc(
            &mut client,
            2106,
            quartz_protocol::Op::PolicyExtinguish,
            changed,
        )
        .await,
        quartz_protocol::ErrorKind::SelfregPreviewStale,
    );
    assert_eq!(
        data.lock()
            .expect("data")
            .service
            .snapshot()
            .expect("snapshot")
            .rsip
            .tree()
            .len(),
        1
    );
}
#[tokio::test]
async fn settlement_requires_confirmation_and_ended_day_or_explicit_early_choice() {
    let data = Arc::new(Mutex::new(Data::new()));
    let clock = Arc::new(AtomicI64::new(1000));
    let status = StatusPublisher::new(wire::InstanceId("policy-settle".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(policy_port(data.clone(), clock.clone()), &status, &database),
        ui(),
    )
    .await;
    let before = version(&data);
    let evaluation = ok(rpc(
        &mut client,
        2200,
        quartz_protocol::Op::PolicyEvaluate,
        json!({"logical_day":logical_day(0)}),
    )
    .await);
    assert_eq!(
        *evaluation
            .pointer("/suggestions")
            .expect("/suggestions field"),
        json!([])
    );
    assert_eq!(version(&data), before);
    let base = json!({"request_uuid":request(2201),"expected_version":before,"object":id(10),"logical_day":logical_day(0),"result":"unsatisfied","confirmation":"confirmed"});
    rejected(
        rpc(
            &mut client,
            2201,
            quartz_protocol::Op::PolicySettle,
            base.clone(),
        )
        .await,
        quartz_protocol::ErrorKind::BadRequest,
    );
    let mut early = base.clone();
    early
        .as_object_mut()
        .expect("fixture object")
        .insert("timing".into(), json!("manual_early"));
    let mut missing = early.clone();
    missing
        .as_object_mut()
        .expect("body")
        .remove("confirmation");
    rejected(
        rpc(
            &mut client,
            2202,
            quartz_protocol::Op::PolicySettle,
            missing,
        )
        .await,
        quartz_protocol::ErrorKind::BadRequest,
    );
    let p = preview(&mut client, &data, 2203, 10).await;
    early
        .as_object_mut()
        .expect("fixture object")
        .insert("unmet_action".into(), json!("extinguish"));
    rejected(
        rpc(
            &mut client,
            2204,
            quartz_protocol::Op::PolicySettle,
            early.clone(),
        )
        .await,
        quartz_protocol::ErrorKind::BadRequest,
    );
    early.as_object_mut().expect("fixture object").insert(
        "preview_token".into(),
        p.pointer("/token").expect("/token field").clone(),
    );
    let receipt = ok(rpc(
        &mut client,
        2205,
        quartz_protocol::Op::PolicySettle,
        early.clone(),
    )
    .await);
    assert_eq!(
        ok(rpc(
            &mut client,
            2206,
            quartz_protocol::Op::PolicySettle,
            early.clone()
        )
        .await),
        receipt
    );
    let mut duplicate = early;
    duplicate
        .as_object_mut()
        .expect("fixture object")
        .insert("request_uuid".into(), json!(request(2207)));
    duplicate
        .as_object_mut()
        .expect("fixture object")
        .insert("expected_version".into(), json!(version(&data)));
    duplicate
        .as_object_mut()
        .expect("fixture object")
        .insert("unmet_action".into(), json!("keep"));
    rejected(
        rpc(
            &mut client,
            2207,
            quartz_protocol::Op::PolicySettle,
            duplicate,
        )
        .await,
        quartz_protocol::ErrorKind::SelfregStale {
            current_version: wire::selfreg::SelfregVersion(version(&data)),
        },
    );
    assert!(
        data.lock()
            .expect("data")
            .service
            .snapshot()
            .expect("snapshot")
            .rsip
            .tree()
            .is_empty()
    );
    clock.store(86_401_000, Ordering::Relaxed);
    execute(
        &mut client,
        &data,
        2208,
        quartz_protocol::Op::PolicyLight,
        json!({"object":id(11)}),
    )
    .await;
    clock.store(172_801_000, Ordering::Relaxed);
    execute(&mut client,&data,2209,quartz_protocol::Op::PolicySettle,json!({"object":id(11),"logical_day":logical_day(1),"result":"satisfied","confirmation":"confirmed"})).await;
    assert_eq!(
        data.lock()
            .expect("data")
            .service
            .snapshot()
            .expect("snapshot")
            .rsip
            .internalized_days(&id(11))
            .expect("days"),
        1
    );
}
#[tokio::test]
async fn cli_reads_evaluation_but_cannot_write_any_policy_operation() {
    let data = Arc::new(Mutex::new(Data::new()));
    let status = StatusPublisher::new(wire::InstanceId("policy-cli".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(
            policy_port(data.clone(), Arc::new(AtomicI64::new(1000))),
            &status,
            &database,
        ),
        quartz_protocol::HelloRole::Cli,
    )
    .await;
    for (index, op) in [
        quartz_protocol::Op::PolicyCreate,
        quartz_protocol::Op::PolicyUpdate,
        quartz_protocol::Op::PolicyArchive,
        quartz_protocol::Op::PolicyLight,
        quartz_protocol::Op::PolicyPreviewExtinguish,
        quartz_protocol::Op::PolicyExtinguish,
        quartz_protocol::Op::PolicySettle,
    ]
    .into_iter()
    .enumerate()
    {
        rejected(
            rpc(&mut client, index as u64 + 2300, op, json!({})).await,
            quartz_protocol::ErrorKind::Forbidden,
        );
    }
    ok(rpc(
        &mut client,
        2310,
        quartz_protocol::Op::PolicyEvaluate,
        json!({"logical_day":logical_day(0)}),
    )
    .await);
    assert_eq!(version(&data), 6);
}

#[tokio::test]
async fn automatic_modes_bind_saved_kind_five_rules_and_only_return_suggestions() {
    let mut initial = Data::new();
    quartz_data::rules::write::RuleMutation::Edit(wire::rules::RuleSetsEditRequest {
        key: "user.policy".to_owned(), base_version: 0,
        text: "format='quartz-rules/1'\n[set]\nkey='user.policy'\nkind='policy_check'\nname='First activity'\n[[rule]]\nid='first'\nlabel='First activity'\npredicate={kind='active_time',edge='first',comparison='before',time='09:00'}\n".to_owned(),
    }).execute(&mut initial.rules, &mut initial.store, quartz_domain::capture::UtcInstant::try_from(0).expect("clock"), quartz_protocol::MAX_RULE_RESPONSE_BYTES).expect("check rule");
    let data = Arc::new(Mutex::new(initial));
    let clock = Arc::new(AtomicI64::new(1000));
    let status = StatusPublisher::new(wire::InstanceId("policy-automatic".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(policy_port(data.clone(), clock.clone()), &status, &database),
        ui(),
    )
    .await;
    let mut automatic = definition(10);
    for reference in [
        json!({"full_name":"user.policy/first","version":9}),
        json!({"full_name":"user.policy/missing","version":1}),
        json!({"full_name":"builtin.privacy/redact","version":1}),
    ] {
        automatic.as_object_mut().expect("fixture object").insert(
            "evaluation".into(),
            json!({"kind":"automatic","check":reference}),
        );
        rejected(rpc(&mut client,2400,quartz_protocol::Op::PolicyUpdate,json!({"request_uuid":request(2400),"expected_version":version(&data),"definition":automatic})).await,quartz_protocol::ErrorKind::BadRequest);
    }
    automatic.as_object_mut().expect("fixture object").insert(
        "evaluation".into(),
        json!({"kind":"automatic","check":{"full_name":"user.policy/first","version":1}}),
    );
    execute(
        &mut client,
        &data,
        2401,
        quartz_protocol::Op::PolicyUpdate,
        json!({"definition":automatic}),
    )
    .await;
    let mut suggestion = definition(12);
    suggestion.as_object_mut().expect("fixture object").insert("evaluation".into(), json!({"kind":"automatic_suggestion","check":{"full_name":"user.policy/first","version":1}}));
    execute(
        &mut client,
        &data,
        2402,
        quartz_protocol::Op::PolicyCreate,
        json!({"definition":suggestion}),
    )
    .await;
    clock.store(86_401_000, Ordering::Relaxed);
    execute(
        &mut client,
        &data,
        2403,
        quartz_protocol::Op::PolicyLight,
        json!({"object":id(12)}),
    )
    .await;
    let before = data
        .lock()
        .expect("data")
        .service
        .snapshot()
        .expect("snapshot");
    let evaluated = ok(rpc(
        &mut client,
        2404,
        quartz_protocol::Op::PolicyEvaluate,
        json!({"logical_day":logical_day(1),"limit":1}),
    )
    .await);
    assert_eq!(
        evaluated
            .pointer("/suggestions")
            .expect("/suggestions field")
            .as_array()
            .expect("suggestions")
            .len(),
        1
    );
    assert_eq!(
        evaluated
            .pointer("/suggestions/0/result")
            .expect("/suggestions/0/result field"),
        "unknown"
    );
    assert_eq!(
        *evaluated.pointer("/next").expect("/next field"),
        json!(id(10))
    );
    let remaining = ok(rpc(
        &mut client,
        2405,
        quartz_protocol::Op::PolicyEvaluate,
        json!({"logical_day":logical_day(1),"after":evaluated.pointer("/next").expect("/next field")}),
    )
    .await);
    assert_eq!(
        *remaining
            .pointer("/suggestions/0/policy")
            .expect("/suggestions/0/policy field"),
        json!(id(12))
    );
    assert!(!remaining.to_string().contains("title"));
    assert_eq!(
        data.lock()
            .expect("data")
            .service
            .snapshot()
            .expect("snapshot"),
        before
    );
    let mut missing = json!({"request_uuid":request(2406),"expected_version":version(&data),"object":id(12),"logical_day":logical_day(1),"result":"satisfied","timing":"manual_early"});
    rejected(
        rpc(
            &mut client,
            2406,
            quartz_protocol::Op::PolicySettle,
            missing.clone(),
        )
        .await,
        quartz_protocol::ErrorKind::BadRequest,
    );
    missing
        .as_object_mut()
        .expect("fixture object")
        .insert("confirmation".into(), json!("confirmed"));
    ok(rpc(
        &mut client,
        2407,
        quartz_protocol::Op::PolicySettle,
        missing,
    )
    .await);
    let after = data
        .lock()
        .expect("data")
        .service
        .snapshot()
        .expect("snapshot");
    assert_eq!(after.rsip.internalized_days(&id(12)).expect("progress"), 1);
    assert_eq!(after.rsip.tree().len(), 2);
}

#[tokio::test]
async fn disabled_and_conflicting_policy_requests_leave_state_unchanged() {
    let data = Arc::new(Mutex::new(Data::new()));
    let status = StatusPublisher::new(wire::InstanceId("policy-errors".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(
            policy_port(data.clone(), Arc::new(AtomicI64::new(1000))),
            &status,
            &database,
        ),
        ui(),
    )
    .await;
    rejected(
        rpc(
            &mut client,
            2500,
            quartz_protocol::Op::PolicyUpdate,
            json!({"request_uuid":request(2500),"expected_version":0,"definition":definition(11)}),
        )
        .await,
        quartz_protocol::ErrorKind::VersionConflict {
            expected_version: wire::selfreg::SelfregVersion(0),
            current_version: wire::selfreg::SelfregVersion(6),
        },
    );
    let base = json!({"request_uuid":request(2501),"expected_version":version(&data),"definition":definition(11)});
    ok(rpc(
        &mut client,
        2501,
        quartz_protocol::Op::PolicyUpdate,
        base.clone(),
    )
    .await);
    let mut conflict = base;
    conflict
        .pointer_mut("/definition")
        .expect("fixture parent")
        .as_object_mut()
        .expect("fixture object")
        .insert("name".into(), json!("Changed request"));
    rejected(
        rpc(
            &mut client,
            2502,
            quartz_protocol::Op::PolicyUpdate,
            conflict,
        )
        .await,
        quartz_protocol::ErrorKind::RequestConflict,
    );
    let before = version(&data);
    rejected(rpc(&mut client,2503,quartz_protocol::Op::PolicySettle,json!({"request_uuid":request(2503),"expected_version":before,"object":id(10),"logical_day":logical_day(1),"result":"satisfied","confirmation":"confirmed","timing":"manual_early"})).await,quartz_protocol::ErrorKind::BadRequest);
    {
        let mut data = data.lock().expect("data");
        data.store
            .set_selfreg_enabled(quartz_data::store::selfreg::Enablement::Disabled)
            .expect("disable");
        data.enabled = false;
    }
    rejected(
        rpc(
            &mut client,
            2504,
            quartz_protocol::Op::PolicyCreate,
            json!({"request_uuid":request(2504),"expected_version":0,"definition":definition(12)}),
        )
        .await,
        quartz_protocol::ErrorKind::SelfregDisabled,
    );
    rejected(
        rpc(
            &mut client,
            2505,
            quartz_protocol::Op::PolicyEvaluate,
            json!({"logical_day":logical_day(0)}),
        )
        .await,
        quartz_protocol::ErrorKind::SelfregDisabled,
    );
    rejected(
        rpc(
            &mut client,
            2506,
            quartz_protocol::Op::PolicyPreviewExtinguish,
            json!({"object":id(10),"expected_version":before}),
        )
        .await,
        quartz_protocol::ErrorKind::SelfregDisabled,
    );
    assert_eq!(
        data.lock()
            .expect("data")
            .store
            .selfreg()
            .last_event_id()
            .expect("version"),
        before as i64
    );
}

#[test]
fn evaluation_yields_to_writes_rejects_overlap_and_returns_its_reader_on_cancel() {
    let mut data = Data::new();
    let request: wire::selfreg::PolicyEvaluateRequest =
        serde_json::from_value(json!({"logical_day":logical_day(0)})).expect("request");
    let input = data
        .service
        .policy_evaluation(request.clone(), &now(1000), jiff::tz::TimeZone::UTC)
        .expect("input");
    let version = input.version;
    let mut runner = crate::persistence::query_runner::QueryRunner::default();
    let (reply, mut received) = tokio::sync::oneshot::channel();
    runner
        .start_policy(
            &mut data.store,
            &data.service,
            input,
            data.rules.snapshots().load(),
            reply,
        )
        .expect("start");
    assert!(runner.is_running());
    let update = crate::ipc::test_support::policy(quartz_protocol::Op::PolicyUpdate, json!({"request_uuid":super::request(2600),"expected_version":version,"definition":definition(11)})).expect("update");
    write(&mut data, update, 1000).expect("write between query batches");
    let input = data
        .service
        .policy_evaluation(request.clone(), &now(1000), jiff::tz::TimeZone::UTC)
        .expect("input");
    let (reply, received_busy) = tokio::sync::oneshot::channel();
    runner
        .start_policy(
            &mut data.store,
            &data.service,
            input,
            data.rules.snapshots().load(),
            reply,
        )
        .expect("admit overlap");
    assert_eq!(
        received_busy.blocking_recv().expect("busy reply"),
        Err(error(quartz_protocol::ErrorKind::Busy))
    );
    for _ in 0..1000 {
        runner.step(&mut data.store).expect("batch");
        if !runner.is_running() {
            break;
        }
    }
    let result = received.try_recv().expect("complete").expect("evaluation");
    assert_eq!(result.version, version);
    assert_eq!(
        data.service.snapshot().expect("snapshot").last_event_id as u64,
        version.0 + 1
    );
    let input = data
        .service
        .policy_evaluation(request.clone(), &now(1000), jiff::tz::TimeZone::UTC)
        .expect("input");
    let (reply, cancelled) = tokio::sync::oneshot::channel();
    runner
        .start_policy(
            &mut data.store,
            &data.service,
            input,
            data.rules.snapshots().load(),
            reply,
        )
        .expect("start again");
    drop(cancelled);
    runner.step(&mut data.store).expect("cancel cleanup");
    assert!(!runner.is_running());
    evaluate(&mut data, request, 1000).expect("reader returned");
}

#[tokio::test]
async fn protection_commands_persist_idempotently_and_recover() {
    let data = Arc::new(Mutex::new(Data::new()));
    let clock = Arc::new(AtomicI64::new(86_400_100));
    let status = StatusPublisher::new(wire::InstanceId("policy-protection".into()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(policy_port(data.clone(), clock.clone()), &status, &database),
        ui(),
    )
    .await;
    let mut d = definition(10);
    d.as_object_mut().expect("fixture object").insert(
        "strengthenable".into(),
        json!("15 minutes earlier per level"),
    );
    execute(
        &mut client,
        &data,
        9100,
        quartz_protocol::Op::PolicyUpdate,
        json!({"definition":d}),
    )
    .await;
    execute(&mut client, &data, 9101, quartz_protocol::Op::PolicySettle, json!({"object":id(10),"logical_day":logical_day(1),"result":"satisfied","confirmation":"confirmed","timing":"manual_early"})).await;
    let fields =
        json!({"request_uuid":request(9102),"expected_version":version(&data),"object":id(10)});
    let receipt = ok(rpc(
        &mut client,
        9102,
        quartz_protocol::Op::PolicyStrengthen,
        fields.clone(),
    )
    .await);
    assert_eq!(
        ok(rpc(
            &mut client,
            9103,
            quartz_protocol::Op::PolicyStrengthen,
            fields
        )
        .await),
        receipt
    );
    rejected(
        rpc(
            &mut client,
            9104,
            quartz_protocol::Op::PolicyStrengthen,
            json!({"request_uuid":request(9104),"expected_version":version(&data),"object":id(10)}),
        )
        .await,
        quartz_protocol::ErrorKind::BadRequest,
    );
    clock.store(172_800_100, Ordering::Relaxed);
    execute(
        &mut client,
        &data,
        9105,
        quartz_protocol::Op::PolicyFreeze,
        json!({"object":id(10),"from":"1970-01-03","until":"1970-01-08","reason":"Travel"}),
    )
    .await;
    rejected(rpc(&mut client, 9106, quartz_protocol::Op::PolicySettle, json!({"request_uuid":request(9106),"expected_version":version(&data),"object":id(10),"logical_day":logical_day(2),"result":"satisfied","confirmation":"confirmed","timing":"manual_early"})).await, quartz_protocol::ErrorKind::BadRequest);
    execute(
        &mut client,
        &data,
        9107,
        quartz_protocol::Op::PolicyUnfreeze,
        json!({"object":id(10)}),
    )
    .await;
    let mut data = data.lock().expect("data");
    let before = data.service.snapshot().expect("snapshot").rsip.clone();
    assert_eq!(before.policy(&id(10)).expect("policy").strength, 1);
    assert!(
        before
            .policy(&id(10))
            .expect("policy")
            .thaw_on(&"1970-01-04".parse().expect("logical date"))
    );
    let mut events = data.store.selfreg().load_events().expect("events");
    assert!(events.iter().any(|stored| matches!(&stored.event, storage::Event::Rsip(rsip::Event::PolicyFrozen { reason, .. }) if reason == "Travel")));
    events.sort_by_key(|stored| stored.id);
    let rsip_events: Vec<_> = events
        .iter()
        .filter_map(|stored| match &stored.event {
            storage::Event::Rsip(event) => Some(event),
            _ => None,
        })
        .collect();
    assert_eq!(rsip::replay(rsip_events).expect("replay"), before);
    let recovered = Selfreg::load(&mut data.store.selfreg()).expect("reload persisted events");
    assert_eq!(
        recovered.snapshot().expect("recovered snapshot").rsip,
        before
    );
}

#[tokio::test]
async fn group_commands_snapshot_and_replay_preserve_members_and_daily_join() {
    let data = Arc::new(Mutex::new(Data::new()));
    let clock = Arc::new(AtomicI64::new(86_400_100));
    let status = StatusPublisher::new(wire::InstanceId("policy-groups".into()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(policy_port(data.clone(), clock.clone()), &status, &database),
        ui(),
    )
    .await;
    for n in [12, 13] {
        execute(
            &mut client,
            &data,
            9200 + n,
            quartz_protocol::Op::PolicyCreate,
            json!({"definition": definition(n)}),
        )
        .await;
    }
    let fields = json!({"request_uuid": request(9300), "expected_version": version(&data), "object": id(20), "name": "Daily group", "members": [id(12), id(13)], "tolerance": 1, "parent": id(10)});
    let receipt = ok(rpc(
        &mut client,
        9300,
        quartz_protocol::Op::PolicyGroupCreate,
        fields.clone(),
    )
    .await);
    assert_eq!(
        ok(rpc(
            &mut client,
            9301,
            quartz_protocol::Op::PolicyGroupCreate,
            fields
        )
        .await),
        receipt
    );
    execute(&mut client, &data, 9302, quartz_protocol::Op::PolicySettle, json!({"object":id(12),"logical_day":logical_day(1),"result":"unsatisfied","confirmation":"confirmed","timing":"manual_early"})).await;
    rejected(rpc(&mut client, 9303, quartz_protocol::Op::PolicyGroupRelightMember, json!({"request_uuid":request(9303),"expected_version":version(&data),"object":id(20),"member":id(12)})).await, quartz_protocol::ErrorKind::BadRequest);
    {
        let data = data.lock().expect("data");
        let snapshot = data.service.snapshot().expect("snapshot");
        let group = snapshot.rsip.policy(&id(20)).expect("group");
        let view = crate::ipc::selfreg::view::policy(&snapshot.rsip, group).expect("group view");
        assert_eq!(view.group.as_ref().expect("members").members.len(), 2);
        assert!(
            view.group
                .as_ref()
                .expect("members")
                .members
                .first()
                .expect("fixture element 0")
                .failed
        );
        assert!(
            !snapshot
                .rsip
                .tree()
                .iter()
                .any(|row| row.policy.definition.id == id(12))
        );
    }
    clock.store(172_800_100, Ordering::Relaxed);
    execute(
        &mut client,
        &data,
        9304,
        quartz_protocol::Op::PolicyGroupRelightMember,
        json!({"object":id(20),"member":id(12)}),
    )
    .await;
    let mut data = data.lock().expect("data");
    let before = data.service.snapshot().expect("snapshot").rsip.clone();
    let recovered = Selfreg::load(&mut data.store.selfreg()).expect("reload groups");
    assert_eq!(
        recovered.snapshot().expect("recovered snapshot").rsip,
        before
    );
}
