use super::*;
use crate::core::app::selfreg::calls::focus::{WriteRequest, protocol_error};
use quartz_protocol::selfreg::ChainId;
use std::sync::atomic::{AtomicI64, Ordering};

fn write(
    data: &mut Data,
    request: WriteRequest,
    at: i64,
) -> Result<crate::core::app::selfreg::calls::focus::Response, wire::ProtocolError> {
    let mut ctx = context();
    ctx.at = UtcMillis::new(at);
    let prepared = Selfreg::wire_request(request.clone()).map_err(protocol_error)?;
    let outcome = data
        .service
        .handle(&mut data.store.selfreg(), &mut data.rules, prepared, &ctx)
        .map_err(protocol_error)?;
    crate::core::app::selfreg::focus::response(&request, &outcome.receipt)
}
fn preview(
    data: &mut Data,
    request: wire::selfreg::FocusPreviewAllowRequest,
    at: i64,
) -> Result<wire::selfreg::FocusPreviewAllowResponse, wire::ProtocolError> {
    let mut ctx = context();
    ctx.at = UtcMillis::new(at);
    let input = data
        .service
        .preview_focus(&mut data.store, &data.rules, request, &ctx)
        .map_err(protocol_error)?;
    let mut reader = data.store.take_query_reader();
    let mut job =
        quartz_data::query::selfreg_preview::Job::start(crate::QUERY_LIMITS, &mut reader, input)
            .map_err(|e| error(e.kind()))?;
    let ready = job.ready();
    let result = loop {
        if let Some(result) = job.advance().map_err(|e| error(e.kind()))? {
            break result;
        }
    };
    data.store
        .return_query_reader(job.finish().map_err(|e| error(e.kind()))?);
    ready.store(true, Ordering::Release);
    Ok(result)
}
fn focus_port(data: Arc<Mutex<Data>>, clock: Arc<AtomicI64>) -> SelfregPort {
    let read_data = data.clone();
    let write_data = data.clone();
    let write_clock = clock.clone();
    SelfregPort::test_builder(move |request| read_data.lock().expect("data").read(request))
        .focus(move |request| {
            write(
                &mut write_data.lock().expect("data"),
                request,
                write_clock.load(Ordering::Relaxed),
            )
        })
        .focus_preview(move |request| {
            preview(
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
fn task_target(object: u64, session: u64) -> serde_json::Value {
    json!({"kind":"task","object":id(object),"generation":0,"session_uuid":request(session)})
}
fn chain(object: u64) -> serde_json::Value {
    json!({"kind":"chain","definition":{"version":1,"id":id(object),"name":"Chain","marker":"Seat","task":{"kind":"open"},"observability":"on_computer","monitor":{"version":1,"grace_ms":15000,"conditions":[]}}})
}
async fn execute(
    client: &mut MemoryClient,
    data: &Arc<Mutex<Data>>,
    request_id: u64,
    op: wire::Op,
    fields: serde_json::Value,
) -> serde_json::Value {
    let mut body = fields;
    body.as_object_mut()
        .expect("fixture object")
        .insert("request_uuid".into(), json!(request(request_id)));
    body.as_object_mut().expect("fixture object").insert(
        "expected_version".into(),
        json!(if op == wire::Op::FocusCreate {
            0
        } else {
            version(data)
        }),
    );
    ok(rpc(client, request_id, op, body).await)
}
fn precedent(machine: Option<serde_json::Value>) -> serde_json::Value {
    json!({"kind":"new","id":id(50),"text":"Allowed work","machine_condition":machine})
}
fn machine() -> serde_json::Value {
    json!({"id":"allowed","label":"Allowed work","mode":"all","when":[{"field":"app.exe_name","op":"equals","value":"code.exe"}]})
}
async fn report(client: &mut MemoryClient, data: &Arc<Mutex<Data>>, n: u64) -> serde_json::Value {
    execute(
        client,
        data,
        n,
        wire::Op::FocusReport,
        json!({"target":task_target(1,103)}),
    )
    .await
    .pointer("/suspect")
    .expect("/suspect field")
    .clone()
}

#[tokio::test]
async fn every_focus_write_round_trips_and_retries_return_the_original_receipt() {
    let data = Arc::new(Mutex::new(Data::new()));
    let clock = Arc::new(AtomicI64::new(1000));
    let status = StatusPublisher::new(wire::InstanceId("focus-writes".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(focus_port(data.clone(), clock), &status, &database),
        ui(),
    )
    .await;
    let create = json!({"request_uuid":request(900),"expected_version":0,"definition":chain(3)});
    let mut invalid_creation = create.clone();
    invalid_creation
        .as_object_mut()
        .expect("fixture object")
        .insert("request_uuid".into(), json!(request(899)));
    invalid_creation
        .as_object_mut()
        .expect("fixture object")
        .insert("expected_version".into(), json!(version(&data)));
    rejected(
        rpc(&mut client, 899, wire::Op::FocusCreate, invalid_creation).await,
        wire::ErrorKind::BadRequest,
    );
    let original = ok(rpc(&mut client, 900, wire::Op::FocusCreate, create.clone()).await);
    assert_eq!(
        ok(rpc(&mut client, 900, wire::Op::FocusCreate, create.clone()).await),
        original
    );
    let mut conflicting = create;
    conflicting
        .pointer_mut("/definition/definition")
        .expect("fixture parent")
        .as_object_mut()
        .expect("fixture object")
        .insert("name".into(), json!("Changed"));
    rejected(
        rpc(&mut client, 900, wire::Op::FocusCreate, conflicting).await,
        wire::ErrorKind::RequestConflict,
    );
    execute(
        &mut client,
        &data,
        901,
        wire::Op::FocusUpdate,
        json!({"definition":chain(3)}),
    )
    .await;
    execute(
        &mut client,
        &data,
        902,
        wire::Op::FocusStart,
        json!({"object":id(3),"goal":"Task"}),
    )
    .await;
    let reported = execute(
        &mut client,
        &data,
        903,
        wire::Op::FocusReport,
        json!({"target":task_target(3,902),"explanation":"User reported context"}),
    )
    .await;
    execute(
        &mut client,
        &data,
        904,
        wire::Op::FocusJudgeAllow,
        json!({"suspect":reported.pointer("/suspect").expect("/suspect field"),"precedent":precedent(None),"scope":"text_only"}),
    )
    .await;
    execute(
        &mut client,
        &data,
        905,
        wire::Op::FocusComplete,
        json!({"target":task_target(3,902)}),
    )
    .await;
    execute(
        &mut client,
        &data,
        906,
        wire::Op::FocusComplete,
        json!({"target":task_target(1,103)}),
    )
    .await;
    execute(
        &mut client,
        &data,
        907,
        wire::Op::FocusReserve,
        json!({"object":id(2)}),
    )
    .await;
    execute(
        &mut client,
        &data,
        908,
        wire::Op::FocusImmediate,
        json!({"object":id(2),"generation":0,"stage":0}),
    )
    .await;
    execute(
        &mut client,
        &data,
        909,
        wire::Op::FocusStart,
        json!({"object":id(1)}),
    )
    .await;
    execute(
        &mut client,
        &data,
        910,
        wire::Op::FocusStart,
        json!({"object":id(3)}),
    )
    .await;
    let abandoned = execute(
        &mut client,
        &data,
        911,
        wire::Op::FocusAbandon,
        json!({"target":task_target(3,910)}),
    )
    .await;
    execute(
        &mut client,
        &data,
        912,
        wire::Op::FocusJudgeFail,
        json!({"suspect":{"object":id(3),"generation":0,"event_id":abandoned.pointer("/event_ids/0").expect("/event_ids/0 field")}}),
    )
    .await;
    execute(
        &mut client,
        &data,
        913,
        wire::Op::FocusArchive,
        json!({"object":id(3)}),
    )
    .await;
    let state = ok(rpc(
        &mut client,
        914,
        wire::Op::FocusGet,
        json!({"object":id(3)}),
    )
    .await);
    assert_eq!(
        state
            .pointer("/state/generation")
            .expect("/state/generation field"),
        1
    );
    assert_eq!(
        state
            .pointer("/state/node_number")
            .expect("/state/node_number field"),
        0
    );
    assert_eq!(
        state
            .pointer("/state/archived")
            .expect("/state/archived field"),
        true
    );
    let history = ok(rpc(
        &mut client,
        915,
        wire::Op::FocusHistory,
        json!({"object":id(3)}),
    )
    .await);
    assert!(history.to_string().contains("User reported context"));
}

#[tokio::test]
async fn precedent_text_limit_rejects_preview_and_allow_but_accepts_the_boundary() {
    let data = Arc::new(Mutex::new(Data::new()));
    let clock = Arc::new(AtomicI64::new(1000));
    let status = StatusPublisher::new(wire::InstanceId("precedent-limit".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(focus_port(data.clone(), clock), &status, &database),
        ui(),
    )
    .await;
    let suspect = report(&mut client, &data, 960).await;
    let before = version(&data);
    for condition in [None, Some(machine())] {
        let mut candidate = precedent(condition);
        candidate
            .as_object_mut()
            .expect("fixture object")
            .insert("text".into(), json!("界".repeat(2001)));
        rejected(
            rpc(
                &mut client,
                961,
                wire::Op::FocusPreviewAllow,
                json!({
                    "expected_version":before,"suspect":suspect,
                    "precedent":candidate,"scope":"application"
                }),
            )
            .await,
            wire::ErrorKind::BadRequest,
        );
        rejected(
            rpc(
                &mut client,
                962,
                wire::Op::FocusJudgeAllow,
                json!({
                    "request_uuid":request(962),"expected_version":before,
                    "suspect":suspect,"precedent":candidate,"scope":"application"
                }),
            )
            .await,
            wire::ErrorKind::BadRequest,
        );
        assert_eq!(version(&data), before);
    }
    let mut candidate = precedent(None);
    candidate
        .as_object_mut()
        .expect("fixture object")
        .insert("text".into(), json!("界".repeat(2000)));
    let response = ok(rpc(
        &mut client,
        963,
        wire::Op::FocusPreviewAllow,
        json!({
            "expected_version":before,"suspect":suspect,
            "precedent":candidate,"scope":"text_only"
        }),
    )
    .await);
    assert_eq!(
        response.pointer("/text").expect("/text field"),
        candidate.pointer("/text").expect("/text field")
    );
    execute(
        &mut client,
        &data,
        964,
        wire::Op::FocusJudgeAllow,
        json!({
            "suspect":suspect,"precedent":candidate,"scope":"text_only",
            "preview_token":response.pointer("/token").expect("/token field")
        }),
    )
    .await;
    let state = ok(rpc(
        &mut client,
        965,
        wire::Op::FocusGet,
        json!({"object":id(1)}),
    )
    .await);
    assert_eq!(
        state
            .pointer("/state/precedents/0/text")
            .expect("/state/precedents/0/text field"),
        candidate.pointer("/text").expect("/text field")
    );
    assert_eq!(
        *state
            .pointer("/state/pending")
            .expect("/state/pending field"),
        json!([])
    );
}

#[tokio::test]
async fn machine_allow_requires_a_matching_unexpired_generation_bound_preview() {
    let data = Arc::new(Mutex::new(Data::new()));
    let clock = Arc::new(AtomicI64::new(1000));
    let status = StatusPublisher::new(wire::InstanceId("preview-token".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(focus_port(data.clone(), clock.clone()), &status, &database),
        ui(),
    )
    .await;
    let suspect = report(&mut client, &data, 920).await;
    let mut capped_machine = machine();
    capped_machine
        .as_object_mut()
        .expect("fixture object")
        .insert(
            "caps".into(),
            json!({"continuous_ms":60000,"cumulative_ms":120000}),
        );
    let mut allow = json!({"request_uuid":request(921),"expected_version":version(&data),"suspect":suspect,"precedent":precedent(Some(capped_machine.clone())),"scope":"application"});
    rejected(
        rpc(&mut client, 921, wire::Op::FocusJudgeAllow, allow.clone()).await,
        wire::ErrorKind::BadRequest,
    );
    let response=ok(rpc(&mut client,922,wire::Op::FocusPreviewAllow,json!({"expected_version":version(&data),"suspect":suspect,"precedent":precedent(Some(capped_machine.clone())),"scope":"application"})).await);
    allow.as_object_mut().expect("fixture object").insert(
        "preview_token".into(),
        response.pointer("/token").expect("/token field").clone(),
    );
    let mut changed = allow.clone();
    changed
        .pointer_mut("/precedent/machine_condition/when/0")
        .expect("fixture parent")
        .as_object_mut()
        .expect("fixture object")
        .insert("value".into(), json!("other.exe"));
    rejected(
        rpc(&mut client, 923, wire::Op::FocusJudgeAllow, changed).await,
        wire::ErrorKind::SelfregPreviewStale,
    );
    let mut changed_caps = allow.clone();
    changed_caps
        .pointer_mut("/precedent/machine_condition/caps")
        .expect("fixture parent")
        .as_object_mut()
        .expect("fixture object")
        .insert("continuous_ms".into(), json!(120000));
    rejected(
        rpc(&mut client, 9231, wire::Op::FocusJudgeAllow, changed_caps).await,
        wire::ErrorKind::SelfregPreviewStale,
    );
    let mut generation = allow.clone();
    generation
        .pointer_mut("/suspect")
        .expect("fixture parent")
        .as_object_mut()
        .expect("fixture object")
        .insert("generation".into(), json!(1));
    rejected(
        rpc(&mut client, 924, wire::Op::FocusJudgeAllow, generation).await,
        wire::ErrorKind::SelfregPreviewStale,
    );
    clock.store(601_001, Ordering::Relaxed);
    rejected(
        rpc(&mut client, 925, wire::Op::FocusJudgeAllow, allow.clone()).await,
        wire::ErrorKind::SelfregPreviewStale,
    );
    clock.store(1000, Ordering::Relaxed);
    let receipt = ok(rpc(&mut client, 926, wire::Op::FocusJudgeAllow, allow.clone()).await);
    clock.store(601_001, Ordering::Relaxed);
    assert_eq!(
        ok(rpc(&mut client, 927, wire::Op::FocusJudgeAllow, allow).await),
        receipt
    );
    let state = ok(rpc(
        &mut client,
        928,
        wire::Op::FocusGet,
        json!({"object":id(1)}),
    )
    .await);
    assert!(
        state
            .pointer("/state/precedents/0/machine_condition")
            .expect("/state/precedents/0/machine_condition field")
            .is_object()
    );
    assert_eq!(
        *state
            .pointer("/state/pending")
            .expect("/state/pending field"),
        json!([])
    );
    let data = data.lock().expect("data");
    let snapshot = data.rules.snapshots().load();
    let reference = state
        .pointer("/state/precedents/0/machine_condition")
        .expect("/state/precedents/0/machine_condition field")
        .as_object()
        .expect("reference");
    let explanation = format!(
        "{}@{}",
        reference
            .get("full_name")
            .expect("/full_name field")
            .as_str()
            .expect("name"),
        reference
            .get("version")
            .expect("/version field")
            .as_u64()
            .expect("version")
    )
    .parse()
    .expect("identity");
    let binding =
        quartz_domain::rules::registry::PrecedentBinding::new(ChainId(1), 0).expect("binding");
    let rule = snapshot
        .precedents(binding)
        .expect("precedents")
        .rule(&explanation)
        .expect("stored rule");
    assert!(
        matches!(&rule.body, quartz_domain::rules::RuleBody::Precedent { caps: Some(caps), .. } if caps.continuous_ms.expect("cap").get() == 60000 && caps.cumulative_ms.expect("cap").get() == 120000)
    );
}

#[tokio::test]
async fn cli_cannot_allow_or_modify_definitions_and_disabled_writes_fail() {
    let data = Arc::new(Mutex::new(Data::new()));
    let clock = Arc::new(AtomicI64::new(1000));
    let status = StatusPublisher::new(wire::InstanceId("focus-roles".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let port = focus_port(data.clone(), clock);
    let mut cli = MemoryClient::connect(
        connection(port.clone(), &status, &database),
        wire::HelloRole::Cli,
    )
    .await;
    for (n, op) in [
        (930, wire::Op::FocusJudgeAllow),
        (931, wire::Op::FocusCreate),
        (932, wire::Op::FocusUpdate),
        (933, wire::Op::FocusArchive),
        (934, wire::Op::FocusPreviewAllow),
        (936, wire::Op::FocusComplete),
    ] {
        rejected(
            rpc(&mut cli, n, op, json!({})).await,
            wire::ErrorKind::Forbidden,
        );
    }
    let mut client = MemoryClient::connect(connection(port, &status, &database), ui()).await;
    data.lock()
        .expect("data")
        .store
        .set_selfreg_enabled(quartz_data::store::selfreg::Enablement::Disabled)
        .expect("disable");
    rejected(
        rpc(
            &mut client,
            935,
            wire::Op::FocusStart,
            json!({"request_uuid":request(935),"expected_version":version(&data),"object":id(3)}),
        )
        .await,
        wire::ErrorKind::SelfregDisabled,
    );
}

#[tokio::test]
async fn metadata_changes_invalidate_previews_capture_appends_do_not_and_website_rules_can_be_saved()
 {
    let data = Arc::new(Mutex::new(Data::new()));
    let clock = Arc::new(AtomicI64::new(1000));
    let status = StatusPublisher::new(wire::InstanceId("preview-facts".to_owned()));
    let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
    let mut client = MemoryClient::connect(
        connection(focus_port(data.clone(), clock), &status, &database),
        ui(),
    )
    .await;
    let suspect = report(&mut client, &data, 940).await;
    let mut candidate = machine();
    *candidate
        .pointer_mut("/when")
        .expect("fixture parent")
        .get_mut(0)
        .expect("fixture element") =
        json!({"field":"web.domain","op":"domain_suffix","value":"example.com"});
    let preview_request = json!({"expected_version":version(&data),"suspect":suspect,"precedent":precedent(Some(candidate)),"scope":"website"});
    let first = ok(rpc(
        &mut client,
        941,
        wire::Op::FocusPreviewAllow,
        preview_request.clone(),
    )
    .await);
    let mut allow = json!({"request_uuid":request(942),"expected_version":version(&data),"suspect":suspect,"precedent":preview_request.pointer("/precedent").expect("/precedent field"),"scope":"website","preview_token":first.pointer("/token").expect("/token field")});
    data.lock()
        .expect("data")
        .store
        .test_metadata_write(quartz_data::store::TestCommit::Commit)
        .expect("changed query inputs");
    rejected(
        rpc(&mut client, 942, wire::Op::FocusJudgeAllow, allow.clone()).await,
        wire::ErrorKind::SelfregPreviewStale,
    );
    let second = ok(rpc(
        &mut client,
        943,
        wire::Op::FocusPreviewAllow,
        preview_request,
    )
    .await);
    allow.as_object_mut().expect("fixture object").insert(
        "preview_token".into(),
        second.pointer("/token").expect("/token field").clone(),
    );
    // Capture keeps appending while the user reads the preview; appends must not expire it.
    data.lock()
        .expect("data")
        .store
        .test_capture_append(quartz_domain::facts::QueryRange {
            start: 0,
            end: 2000,
        })
        .expect("capture append");
    ok(rpc(&mut client, 944, wire::Op::FocusJudgeAllow, allow).await);
}

#[test]
fn task_windows_include_only_the_requested_chain_and_current_generation() {
    let mut data = Data::new();
    for (n, op, at, mut body) in [
        (
            950,
            wire::Op::FocusCreate,
            2000,
            json!({"definition":chain(3)}),
        ),
        (951, wire::Op::FocusStart, 3000, json!({"object":id(3)})),
        (
            952,
            wire::Op::FocusComplete,
            5000,
            json!({"target":task_target(3,951)}),
        ),
        (953, wire::Op::FocusStart, 6000, json!({"object":id(3)})),
    ] {
        body.as_object_mut()
            .expect("fixture object")
            .insert("request_uuid".into(), json!(request(n)));
        body.as_object_mut().expect("fixture object").insert(
            "expected_version".into(),
            json!(if op == wire::Op::FocusCreate {
                0
            } else {
                data.service.snapshot().expect("snapshot").last_event_id
            }),
        );
        write(
            &mut data,
            crate::ipc::test_support::focus(op, body).expect("request"),
            at,
        )
        .expect("write");
    }
    let windows = data
        .store
        .selfreg()
        .task_windows(&id(3), 0, 7000)
        .expect("windows");
    assert_eq!(
        windows
            .iter()
            .map(|window| (window.start, window.end))
            .collect::<Vec<_>>(),
        vec![(3000, 5000), (6000, 7000)]
    );
    let other = data
        .store
        .selfreg()
        .task_windows(&id(1), 0, 7000)
        .expect("other chain");
    assert_eq!(
        (
            other.first().expect("fixture element 0").start,
            other.first().expect("fixture element 0").end
        ),
        (1000, 7000)
    );
    let current = data.service.snapshot().expect("snapshot").last_event_id;
    let report=write(&mut data,crate::ipc::test_support::focus(wire::Op::FocusReport,json!({"request_uuid":request(954),"expected_version":current,"target":task_target(3,953)})).expect("report request"),7000).expect("report");
    let report = serde_json::to_value(report).expect("report JSON");
    let current = data.service.snapshot().expect("snapshot").last_event_id;
    write(&mut data,crate::ipc::test_support::focus(wire::Op::FocusJudgeFail,json!({"request_uuid":request(955),"expected_version":current,"suspect":report.pointer("/suspect").expect("/suspect field")})).expect("judgment request"),8000).expect("reset");
    assert!(
        data.store
            .selfreg()
            .task_windows(&id(3), 0, 9000)
            .expect("new generation")
            .is_empty()
    );
}
