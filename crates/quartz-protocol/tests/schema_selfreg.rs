use quartz_protocol::{ErrorKind, Hello, HelloRole, Op, Role, client_request::CoreRequest};
use quartz_schema::selfreg::{
    ChainId, ExternalSignal, FocusAbandonRequest, FocusArchiveRequest, FocusChainsRequest,
    FocusCompleteRequest, FocusCreateRequest, FocusDefinitionView, FocusEventSummary,
    FocusEventTrigger, FocusEvidenceRequest, FocusGetRequest, FocusHistoryRequest,
    FocusImmediateRequest, FocusJudgeAllowRequest, FocusJudgeFailRequest, FocusPendingSuspect,
    FocusPreviewAllowRequest, FocusReportRequest, FocusReserveRequest, FocusSaveChainRequest,
    FocusStartRequest, FocusUpdateRequest, OneTimeSourceSecret, PolicyArchiveRequest,
    PolicyCheckResult, PolicyCreateRequest, PolicyDefinitionView, PolicyEvaluateRequest,
    PolicyExtinguishRequest, PolicyFreezeRequest, PolicyGroupCreateRequest,
    PolicyGroupRelightMemberRequest, PolicyHistoryRequest, PolicyLibraryRequest,
    PolicyLightRequest, PolicyPreviewExtinguishRequest, PolicyReviewRequest, PolicySettleRequest,
    PolicySettlementTiming, PolicyStrengthenRequest, PolicyTreeRequest, PolicyUnfreezeRequest,
    PolicyUnmetAction, PolicyUpdateRequest, PrecedentText, SelfregEventPayload,
    SelfregHistoryResponse, SelfregPageRequest, SelfregReceipt, SelfregSnapshot, SelfregVersion,
    SignalHeartbeatRequest, SignalImmediateRequest, SignalPolicyEvidenceRequest,
    SignalReportRequest, SignalReserveRequest, SignalSignature, SignalSourcesCreateRequest,
    SignalSourcesDeleteRequest, SignalSourcesListRequest, SignalSourcesRotateRequest,
    SignalSourcesSecretResponse, SignalSourcesUpdateRequest, SignalStartRequest, SignalTimestamp,
};
use quartz_schema::topic::Topic;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::fmt;
use strum::VariantArray;

const ID: &str = "00000000-0000-0000-0000-000000000001";
fn round_trip<T: Serialize + DeserializeOwned + PartialEq + fmt::Debug>(value: Value) -> T {
    let parsed: T = serde_json::from_value(value).expect("decode");
    let copy: T =
        serde_json::from_value(serde_json::to_value(&parsed).expect("encode")).expect("round trip");
    assert_eq!(parsed, copy);
    parsed
}
fn write(mut value: Value) -> Value {
    let fields = value.as_object_mut().expect("request object");
    fields.insert("request_uuid".to_owned(), json!(ID));
    fields.insert("expected_version".to_owned(), json!(0));
    value
}
fn target() -> Value {
    json!({"kind":"task","object":ID,"generation":0,"session_uuid":ID})
}
fn suspect() -> Value {
    json!({"object":ID,"generation":0,"event_id":3})
}
fn day() -> Value {
    json!({"date":"2026-11-28","start_utc_ms":0,"end_utc_ms":86400000})
}
fn chain() -> Value {
    json!({"kind":"chain","definition":{"version":1,"id":ID,"name":"Desk","marker":"Desk","task":{"kind":"open"},"observability":"on_computer","default_unit_type":null,"hierarchy":{"version":1,"arities":[3,3],"requirements":[]},"monitor":{"version":1,"grace_ms":15000,"conditions":[{"kind":"distraction"},{"kind":"locked","after_ms":300000}]}}})
}
fn precedent() -> Value {
    json!({"kind":"new","id":ID,"text":"Allow this task","machine_condition":{"id":"allowed","label":"Allowed","priority":0,"mode":"all","when":[{"field":"app.exe_name","op":"equals","value":"editor.exe"}]}})
}
fn policy() -> Value {
    json!({"version":1,"id":ID,"name":"Walk","description":"Daily walk","kind":"active","evaluation":{"kind":"automatic_suggestion","check":{"full_name":"user.check/one","version":1}}})
}
fn signed() -> Value {
    json!({"source_id":ID,"timestamp":"1795824000","request_uuid":ID,"body":"{ \"kind\": \"heartbeat\", \"message\": \"\\u4e2d\" }\n","signature":"a".repeat(64)})
}

#[test]
fn every_new_operation_has_a_typed_round_trip_request_and_response_binding() {
    let mut tested = std::collections::HashSet::new();
    macro_rules! request {
        ($ty:ty,$op:ident,$value:expr) => {{
            let request = round_trip::<$ty>($value);
            assert_eq!(<$ty>::OP, Op::$op);
            assert_eq!(
                request.body().expect("body"),
                serde_json::to_value(&request).expect("value")
            );
            tested.insert(Op::$op);
        }};
    }
    request!(
        SelfregPageRequest,
        SelfregPage,
        json!({"logical_day":day(),"after":1,"policy_after":2})
    );
    request!(FocusChainsRequest, FocusChains, json!({}));
    request!(FocusGetRequest, FocusGet, json!({"object":ID}));
    request!(
        FocusEvidenceRequest,
        FocusEvidence,
        json!({"target":{"kind":"suspect","suspect":suspect()}})
    );
    request!(
        FocusHistoryRequest,
        FocusHistory,
        json!({"object":ID,"after":1,"limit":20})
    );
    request!(
        FocusSaveChainRequest,
        FocusSaveChain,
        write(
            json!({"chain":chain().get("definition").expect("definition"), "booking":null, "archive_booking":null})
        )
    );
    request!(
        FocusCreateRequest,
        FocusCreate,
        write(json!({"definition":chain()}))
    );
    request!(
        FocusUpdateRequest,
        FocusUpdate,
        write(
            json!({"definition":{"kind":"reservation","definition":{"version":1,"id":ID,"target_chain":ID,"stages":[{"signal":"immediate","within_ms":870000},{"signal":"start_task","within_ms":null}],"per_count_ms":300000}}})
        )
    );
    request!(
        FocusArchiveRequest,
        FocusArchive,
        write(json!({"object":ID}))
    );
    request!(
        FocusStartRequest,
        FocusStart,
        write(
            json!({"object":ID,"goal":"Review","unit_type":"custom","history_choice":"start_new_generation"})
        )
    );
    request!(
        FocusReserveRequest,
        FocusReserve,
        write(json!({"object":ID,"count":5,"stage":0}))
    );
    request!(
        FocusImmediateRequest,
        FocusImmediate,
        write(json!({"object":ID,"generation":0,"stage":0}))
    );
    request!(
        FocusCompleteRequest,
        FocusComplete,
        write(json!({"target":target()}))
    );
    request!(
        FocusAbandonRequest,
        FocusAbandon,
        write(json!({"target":target()}))
    );
    request!(
        FocusReportRequest,
        FocusReport,
        write(
            json!({"target":target(),"explanation":"Review","evidence":{"kind":"facts","fact_kind":"foreground","first":1,"last":2}})
        )
    );
    request!(
        FocusJudgeFailRequest,
        FocusJudgeFail,
        write(json!({"suspect":suspect()}))
    );
    request!(
        FocusPreviewAllowRequest,
        FocusPreviewAllow,
        json!({"expected_version":1,"suspect":suspect(),"precedent":precedent(),"scope":"application"})
    );
    request!(
        FocusJudgeAllowRequest,
        FocusJudgeAllow,
        write(
            json!({"suspect":suspect(),"precedent":{"kind":"existing","id":ID},"scope":"text_only","preview_token":"opaque-token"})
        )
    );
    request!(PolicyLibraryRequest, PolicyLibrary, json!({}));
    request!(PolicyTreeRequest, PolicyTree, json!({}));
    request!(PolicyHistoryRequest, PolicyHistory, json!({}));
    request!(
        PolicyReviewRequest,
        PolicyReview,
        json!({"logical_day":day()})
    );
    request!(
        PolicyCreateRequest,
        PolicyCreate,
        write(json!({"definition":policy()}))
    );
    request!(
        PolicyUpdateRequest,
        PolicyUpdate,
        write(json!({"definition":policy()}))
    );
    request!(
        PolicyArchiveRequest,
        PolicyArchive,
        write(json!({"object":ID}))
    );
    request!(
        PolicyLightRequest,
        PolicyLight,
        write(json!({"object":ID,"parent":null,"explanation":"Ready"}))
    );
    request!(
        PolicyPreviewExtinguishRequest,
        PolicyPreviewExtinguish,
        json!({"object":ID,"expected_version":1})
    );
    request!(
        PolicyExtinguishRequest,
        PolicyExtinguish,
        write(json!({"object":ID,"preview_token":"token","confirmation":"confirmed"}))
    );
    request!(
        PolicyEvaluateRequest,
        PolicyEvaluate,
        json!({"logical_day":day()})
    );
    request!(
        PolicySettleRequest,
        PolicySettle,
        write(
            json!({"object":ID,"logical_day":day(),"result":"unknown","confirmation":"confirmed","history_choice":"keep_unknown"})
        )
    );
    request!(
        PolicyStrengthenRequest,
        PolicyStrengthen,
        write(json!({"object":ID}))
    );
    request!(
        PolicyFreezeRequest,
        PolicyFreeze,
        write(json!({"object":ID,"from":"2026-11-20","until":"2026-11-22","reason":"travel"}))
    );
    request!(
        PolicyUnfreezeRequest,
        PolicyUnfreeze,
        write(json!({"object":ID}))
    );
    request!(
        PolicyGroupCreateRequest,
        PolicyGroupCreate,
        write(json!({"object":ID,"name":"Evening","members":[ID,ID],"tolerance":1,"parent":null}))
    );
    request!(
        PolicyGroupRelightMemberRequest,
        PolicyGroupRelightMember,
        write(json!({"object":ID,"member":ID}))
    );
    request!(SignalSourcesListRequest, SignalSourcesList, json!({}));
    request!(
        SignalSourcesCreateRequest,
        SignalSourcesCreate,
        write(
            json!({"name":"Detector","scopes":{"kinds":["start","report"],"objects":[ID]},"rate":{"max_requests":10,"window_seconds":60}})
        )
    );
    request!(
        SignalSourcesUpdateRequest,
        SignalSourcesUpdate,
        write(json!({"source_id":ID,"expected_generation":1,"enabled":false}))
    );
    request!(
        SignalSourcesRotateRequest,
        SignalSourcesRotate,
        write(json!({"source_id":ID,"expected_generation":1}))
    );
    request!(
        SignalSourcesDeleteRequest,
        SignalSourcesDelete,
        write(json!({"source_id":ID,"expected_generation":1}))
    );
    request!(SignalStartRequest, SignalStart, signed());
    request!(SignalReserveRequest, SignalReserve, signed());
    request!(SignalImmediateRequest, SignalImmediate, signed());
    request!(SignalReportRequest, SignalReport, signed());
    request!(SignalPolicyEvidenceRequest, SignalPolicyEvidence, signed());
    request!(SignalHeartbeatRequest, SignalHeartbeat, signed());
    let expected = Op::VARIANTS
        .iter()
        .filter(|op| {
            matches!(
                op.family(),
                quartz_protocol::OpFamily::Selfreg
                    | quartz_protocol::OpFamily::Focus
                    | quartz_protocol::OpFamily::Policy
                    | quartz_protocol::OpFamily::Signal
                    | quartz_protocol::OpFamily::SignalSources
            )
        })
        .copied()
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(tested, expected);
    round_trip::<SelfregReceipt>(json!({"request_uuid":ID,"event_ids":[1,2],"state_version":2}));
}

#[test]
fn roles_cover_each_selfreg_prefix_and_sources_never_authorize_external() {
    for role in [
        Role::Ui,
        Role::Cli,
        Role::External,
        Role::Browser,
        Role::Mcp,
    ] {
        for (op, ui, cli, external, mcp) in [
            (Op::SelfregPage, true, true, false, true),
            (Op::FocusGet, true, true, false, true),
            (Op::FocusStart, true, true, false, false),
            (Op::FocusJudgeFail, true, true, false, false),
            (Op::FocusJudgeAllow, true, false, false, false),
            (Op::FocusCreate, true, false, false, false),
            (Op::FocusAbandon, true, false, false, false),
            (Op::PolicyTree, true, true, false, true),
            (Op::PolicyEvaluate, true, true, false, true),
            (Op::PolicySettle, true, false, false, false),
            (Op::SignalStart, true, false, true, false),
            (Op::SignalSourcesList, true, false, false, false),
            (Op::SignalSourcesCreate, true, false, false, false),
        ] {
            let expected = match role {
                Role::Ui => ui,
                Role::Cli => cli,
                Role::External => external,
                Role::Browser => false,
                Role::Mcp => mcp,
            };
            assert_eq!(role.authorize(op).is_ok(), expected, "{role:?} {op:?}");
        }
        assert_eq!(
            role.authorize_topic(&Topic::Selfreg).is_ok(),
            role == Role::Ui
        );
    }
    let hello = round_trip::<Hello>(
        json!({"proto":{"min":1,"max":1},"client_version":"test","role":"external"}),
    );
    assert_eq!(hello.role, HelloRole::External);
    assert!(serde_json::from_value::<Hello>(json!({"proto":{"min":1,"max":1},"client_version":"test","role":"external","browser":null})).is_err());
}

#[test]
fn signed_body_keeps_every_byte_and_debug_output_redacts_credentials() {
    let input = signed();
    let expected = input
        .get("body")
        .expect("body")
        .as_str()
        .expect("text")
        .to_owned();
    let request = round_trip::<SignalStartRequest>(input);
    assert_eq!(request.0.body.as_bytes(), expected.as_bytes());
    assert!(!format!("{request:?}").contains(&expected));
    assert!(!format!("{request:?}").contains(&"a".repeat(64)));
    assert!(
        !format!("{:?}", OneTimeSourceSecret("secret-value".to_owned())).contains("secret-value")
    );
    for text in ["01", "+1", "-0", "1.0", "1e3", ""] {
        assert!(SignalTimestamp::try_from(text.to_owned()).is_err());
    }
    for text in ["A".repeat(64), "g".repeat(64), "a".repeat(63)] {
        assert!(SignalSignature::try_from(text).is_err());
    }
    for &op in Op::VARIANTS {
        assert_eq!(
            op.signal_path().is_some(),
            op.family() == quartz_protocol::OpFamily::Signal
        );
    }
}

#[test]
fn external_signal_kinds_exclude_adjudication_and_evidence_excludes_titles() {
    for kind in [
        "start",
        "reserve",
        "immediate",
        "report",
        "policy_evidence",
        "heartbeat",
    ] {
        let mut value = json!({"kind":kind,"source_id":ID,"request_uuid":ID,"expected_version":0,"object":ID,"at":1,"evidence":{"kind":"present"}});
        match kind {
            "immediate" => {
                value
                    .as_object_mut()
                    .expect("object")
                    .insert("generation".to_owned(), json!(0));
                value
                    .as_object_mut()
                    .expect("object")
                    .insert("stage".to_owned(), json!(0));
            }
            "report" => {
                value
                    .as_object_mut()
                    .expect("signal object")
                    .insert("target".to_owned(), target());
            }
            "policy_evidence" => {
                value
                    .as_object_mut()
                    .expect("signal object")
                    .insert("suggestion".to_owned(), json!("unsatisfied"));
            }
            "heartbeat" => {
                value
                    .as_object_mut()
                    .expect("signal object")
                    .insert("object".to_owned(), Value::Null);
            }
            _ => {}
        }
        round_trip::<ExternalSignal>(value.clone());
        value
            .pointer_mut("/evidence")
            .expect("nested object")
            .as_object_mut()
            .expect("object")
            .insert("title".to_owned(), json!("not allowed"));
        assert!(serde_json::from_value::<ExternalSignal>(value).is_err());
    }
    for kind in ["judge_fail", "judge_allow", "complete", "extinguish"] {
        assert!(serde_json::from_value::<ExternalSignal>(json!({"kind":kind})).is_err());
    }
}
fn additive(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for child in object.values_mut() {
                additive(child);
            }
            object.insert("future_field".to_owned(), json!(true));
        }
        Value::Array(items) => {
            for item in items {
                additive(item);
            }
        }
        _ => {}
    }
}
#[test]
fn requests_are_strict_and_response_views_accept_nested_additive_fields() {
    let mut request = write(json!({"definition":chain()}));
    request
        .as_object_mut()
        .expect("object")
        .insert("future_field".to_owned(), json!(true));
    assert!(serde_json::from_value::<FocusCreateRequest>(request).is_err());
    let mut request = write(json!({"definition":chain()}));
    request
        .pointer_mut("/definition/definition")
        .expect("nested object")
        .as_object_mut()
        .expect("object")
        .insert("future_field".to_owned(), json!(true));
    assert!(serde_json::from_value::<FocusCreateRequest>(request).is_err());
    for text in ["", "  ", "\n\t"] {
        assert!(serde_json::from_value::<PrecedentText>(json!(text)).is_err());
    }
    let mut view = chain();
    additive(&mut view);
    round_trip::<FocusDefinitionView>(view);
    let mut response = json!({"instance_id":"core","version":1,"enabled":true,"focus":[{"object":ID,"generation":0,"node_number":1,"deadline":null,"pending_count":0}],"policies":[],"pending_count":0,"logical_day":day()});
    additive(&mut response);
    round_trip::<SelfregSnapshot>(response);
    let mut policy = policy();
    additive(&mut policy);
    round_trip::<PolicyDefinitionView>(policy);
    let response:SignalSourcesSecretResponse=serde_json::from_value(json!({"source":{"id":ID,"name":"Detector","scopes":{"kinds":[],"objects":[]},"rate":{"max_requests":1,"window_seconds":60},"enabled":false,"generation":2,"created_at":0,"rotated_at":1,"last_seen":null},"receipt":{"request_uuid":ID,"event_ids":[],"state_version":2}})).expect("retry without secret");
    assert!(response.secret.is_none());
    assert!(
        serde_json::to_value(response)
            .expect("response")
            .get("secret")
            .is_none()
    );
}
#[test]
fn new_error_codes_round_trip_without_disclosing_source_state() {
    for kind in [
        ErrorKind::SignalRejected,
        ErrorKind::SignalRateLimited,
        ErrorKind::RequestConflict,
        ErrorKind::RequestDeleted,
        ErrorKind::SelfregDisabled,
        ErrorKind::SelfregPreviewStale,
        ErrorKind::SelfregStale {
            current_version: SelfregVersion(3),
        },
        ErrorKind::VersionConflict {
            expected_version: SelfregVersion(2),
            current_version: SelfregVersion(3),
        },
    ] {
        let code = kind.code();
        let value = serde_json::to_value(&kind).expect("error");
        assert_eq!(value.get("code").expect("code"), code);
        round_trip::<ErrorKind>(value);
    }
    assert_eq!(
        serde_json::to_value(ErrorKind::SignalRejected).expect("rejected"),
        json!({"code":"signal_rejected"})
    );
    let update = round_trip::<quartz_schema::settings::SettingsSetRequest>(
        json!({"selfreg":{"enabled":true}}),
    );
    assert_eq!(
        update.selfreg.expect("update").enabled,
        Some(quartz_schema::settings::SelfregEnabled::Enabled)
    );
    for value in [
        json!({"selfreg":null}),
        json!({"selfreg":{"enabled":null}}),
        json!({"selfreg":{"enabled":true},"future_setting":1}),
    ] {
        assert!(
            serde_json::from_value::<quartz_schema::settings::SettingsSetRequest>(value).is_err()
        );
    }
}

#[test]
fn policy_settlement_defaults_preserve_old_requests_and_early_extinguish_round_trips() {
    let value = write(
        json!({"object":ID,"logical_day":day(),"result":"unsatisfied","confirmation":"confirmed"}),
    );
    let request: PolicySettleRequest =
        serde_json::from_value(value.clone()).expect("legacy request");
    assert_eq!(request.timing, PolicySettlementTiming::CompletedDay);
    assert_eq!(request.unmet_action, PolicyUnmetAction::Keep);
    assert!(request.preview_token.is_none());
    let mut early = value;
    early
        .as_object_mut()
        .expect("object")
        .insert("timing".to_owned(), json!("manual_early"));
    early
        .as_object_mut()
        .expect("object")
        .insert("unmet_action".to_owned(), json!("extinguish"));
    early
        .as_object_mut()
        .expect("object")
        .insert("preview_token".to_owned(), json!("preview"));
    let request = round_trip::<PolicySettleRequest>(early.clone());
    assert_eq!(request.timing, PolicySettlementTiming::ManualEarly);
    assert_eq!(request.unmet_action, PolicyUnmetAction::Extinguish);
    early
        .as_object_mut()
        .expect("object")
        .remove("confirmation");
    assert!(serde_json::from_value::<PolicySettleRequest>(early).is_err());
}

#[test]
fn pending_event_summary_is_optional_and_round_trips() {
    let old = json!({"target":suspect(),"evidence":{"kind":"none"},"at":1935000});
    let pending = round_trip::<FocusPendingSuspect>(old.clone());
    assert!(pending.summary.is_none());
    let mut value = old;
    value.as_object_mut().expect("object").insert("summary".to_owned(), json!({"task_elapsed_minute":31,"trigger":{"kind":"domain","host":"bilibili.com"},"observed_ms":135000,"grace_ms":15000}));
    let pending = round_trip::<FocusPendingSuspect>(value);
    let summary = pending.summary.expect("summary");
    assert_eq!(summary.task_elapsed_minute, Some(31));
    assert_eq!(summary.observed_ms, Some(135000));
    assert_eq!(summary.grace_ms, Some(15000));
    for trigger in [
        json!({"kind":"application","name":"Editor"}),
        json!({"kind":"title","title":"Research"}),
        json!({"kind":"external","name":"Timer"}),
    ] {
        round_trip::<FocusEventTrigger>(trigger);
    }
    let partial: FocusEventSummary = serde_json::from_value(json!({})).expect("partial facts");
    assert!(partial.trigger.is_none());
}

#[test]
fn selfreg_payload_accessors_preserve_wire_data_and_handle_unknown_values() {
    let history: SelfregHistoryResponse =
        serde_json::from_str(include_str!("fixtures/selfreg-history.json"))
            .expect("history fixture");
    for record in history.events {
        let before = serde_json::to_vec(&record.payload).expect("payload bytes");
        assert_ne!(record.payload.kind(), None, "{}", record.kind);
        let _ = record.payload.policy_result();
        assert_eq!(
            serde_json::to_vec(&record.payload).expect("payload bytes"),
            before
        );
    }
    for data in [
        json!(null),
        json!({}),
        json!({"event":{"kind":"future_event"}}),
        json!({"event":{"kind":7}}),
    ] {
        let payload = SelfregEventPayload { version: 1, data };
        assert_eq!(payload.kind(), None);
        assert_eq!(payload.policy_result(), PolicyCheckResult::Unknown);
    }
    for (value, expected) in [
        (json!("satisfied"), PolicyCheckResult::Satisfied),
        (json!("unsatisfied"), PolicyCheckResult::Unsatisfied),
        (json!("unknown"), PolicyCheckResult::Unknown),
        (json!("pending"), PolicyCheckResult::Unknown),
        (json!("future_result"), PolicyCheckResult::Unknown),
        (json!(false), PolicyCheckResult::Unknown),
    ] {
        let payload = SelfregEventPayload {
            version: 1,
            data: json!({"event":{"result":value}}),
        };
        assert_eq!(payload.policy_result(), expected);
    }
}

#[test]
fn chain_ids_preserve_signed_integer_json() {
    for value in [i64::MIN, -1, 0, 1, i64::MAX] {
        let json = value.to_string();
        let id: ChainId = serde_json::from_str(&json).expect("integer chain ID");
        assert_eq!(id, ChainId(value));
        assert_eq!(serde_json::to_string(&id).expect("encode chain ID"), json);
    }
    for json in [
        "9223372036854775808",
        "-9223372036854775809",
        "1.0",
        "\"1\"",
    ] {
        assert!(serde_json::from_str::<ChainId>(json).is_err(), "{json}");
    }
}
