use quartz_protocol::{ControlBody, Request};
use quartz_schema::{
    BuiltinCategory, CategoryTendency, RuleField, RuleOperator,
    browser::BrowserStateRequest,
    categories::{CategoriesCreateRequest, CategoriesListResponse, CategoriesUpdateRequest},
    query::Category,
    rules::{RuleCondition, RuleSetsGetResponse},
    selfreg,
    selfreg::{
        FocusAbandonRequest, FocusArchiveRequest, FocusChainsRequest, FocusCompleteRequest,
        FocusCreateRequest, FocusGetRequest, FocusHistoryRequest, FocusImmediateRequest,
        FocusJudgeAllowRequest, FocusJudgeFailRequest, FocusPreviewAllowRequest,
        FocusReportRequest, FocusReserveRequest, FocusSaveChainRequest, FocusStartRequest,
        FocusUpdateRequest, PolicyArchiveRequest, PolicyCreateRequest, PolicyEvaluateRequest,
        PolicyExtinguishRequest, PolicyFreezeRequest, PolicyGroupCreateRequest,
        PolicyGroupRelightMemberRequest, PolicyHistoryRequest, PolicyLibraryRequest,
        PolicyLightRequest, PolicyPreviewExtinguishRequest, PolicyReviewRequest,
        PolicySettleRequest, PolicyStrengthenRequest, PolicyTreeRequest, PolicyUnfreezeRequest,
        PolicyUpdateRequest, SelfregCondition, SelfregOpenReview, SelfregSnapshot,
        SignalHeartbeatRequest, SignalImmediateRequest, SignalPolicyEvidenceRequest,
        SignalReportRequest, SignalReserveRequest, SignalSourcesCreateRequest,
        SignalSourcesDeleteRequest, SignalSourcesListRequest, SignalSourcesRotateRequest,
        SignalSourcesUpdateRequest, SignalStartRequest,
    },
    settings, status,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

fn snapshot<T: DeserializeOwned + Serialize>(expected: &Value) {
    let decoded: T = serde_json::from_value(expected.clone()).expect("decode wire fixture");
    let mut actual = serde_json::to_value(decoded).expect("encode wire fixture");
    let mut expected = expected.clone();
    actual.sort_all_objects();
    expected.sort_all_objects();
    assert_eq!(actual, expected);
    assert_key_sets(&actual, &expected);
    assert_eq!(
        serde_json::to_vec(&actual).expect("canonical actual JSON"),
        serde_json::to_vec(&expected).expect("canonical fixture JSON")
    );
}

fn assert_key_sets(actual: &Value, expected: &Value) {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => {
            assert_eq!(
                actual.keys().collect::<std::collections::BTreeSet<_>>(),
                expected.keys().collect::<std::collections::BTreeSet<_>>()
            );
            for (key, value) in expected {
                assert_key_sets(actual.get(key).expect("indexed item"), value);
            }
        }
        (Value::Array(actual), Value::Array(expected)) => {
            assert_eq!(actual.len(), expected.len());
            for (actual, expected) in actual.iter().zip(expected) {
                assert_key_sets(actual, expected);
            }
        }
        _ => {}
    }
}

#[test]
fn shared_query_ids_preserve_message_bytes() {
    use quartz_schema::query::{QuerySegmentDetailRequest, UnclassifiedSampleRange};

    let request_json =
        br#"{"start_utc_ms":0,"end_utc_ms":10,"app":9223372036854775807,"window_instance":null}"#;
    let request: QuerySegmentDetailRequest =
        serde_json::from_slice(request_json).expect("application detail request");
    assert_eq!(
        serde_json::to_vec(&request).expect("encode application detail request"),
        request_json
    );
    for sample_json in [
        br#"{"start_utc_ms":0,"end_utc_ms":10,"clock_segment_id":-9223372036854775808}"#.as_slice(),
        br#"{"start_utc_ms":0,"end_utc_ms":10,"clock_segment_id":null}"#.as_slice(),
    ] {
        let sample: UnclassifiedSampleRange =
            serde_json::from_slice(sample_json).expect("unclassified sample");
        assert_eq!(
            serde_json::to_vec(&sample).expect("encode unclassified sample"),
            sample_json
        );
    }
}

#[test]
fn category_wire_snapshots_pin_all_builtin_tendency_and_palette_values() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/category-variants.json"))
        .expect("category fixture");
    snapshot::<CategoriesListResponse>(wire.get("list_response").expect("list_response field"));
    snapshot::<Vec<Category>>(
        wire.get("query_categories")
            .expect("query_categories field"),
    );
    let builtins: Vec<BuiltinCategory> = serde_json::from_value(
        wire.get("builtin_categories")
            .expect("builtin_categories field")
            .clone(),
    )
    .expect("builtin categories");
    assert_eq!(
        builtins,
        [
            BuiltinCategory::Development,
            BuiltinCategory::Learning,
            BuiltinCategory::Communication,
            BuiltinCategory::Entertainment,
            BuiltinCategory::System
        ]
    );
    let tendencies: Vec<CategoryTendency> =
        serde_json::from_value(wire.get("tendencies").expect("tendencies field").clone())
            .expect("tendencies");
    assert_eq!(
        tendencies,
        [
            CategoryTendency::Focus,
            CategoryTendency::Neutral,
            CategoryTendency::Distraction
        ]
    );
    snapshot::<Vec<BuiltinCategory>>(
        wire.get("builtin_categories")
            .expect("builtin_categories field"),
    );
    snapshot::<Vec<CategoryTendency>>(wire.get("tendencies").expect("tendencies field"));
    for entity in wire
        .pointer("/list_response/entities")
        .expect("/list_response/entities field")
        .as_array()
        .expect("category entities")
    {
        snapshot::<CategoriesCreateRequest>(&serde_json::json!({"entity": {
            "uuid": entity.get("uuid").expect("uuid field"), "parent_uuid": entity.get("parent_uuid").expect("parent_uuid field"), "name": entity.get("name").expect("name field"),
            "color": entity.get("color").expect("color field"), "tendency": entity.get("tendency").expect("tendency field")
        }}));
        snapshot::<CategoriesUpdateRequest>(&serde_json::json!({"entity": {
            "uuid": entity.get("uuid").expect("uuid field"), "parent_uuid": entity.get("parent_uuid").expect("parent_uuid field"), "name": entity.get("name").expect("name field"),
            "color": entity.get("color").expect("color field"), "tendency": entity.get("tendency").expect("tendency field")
        }}));
    }
}

#[test]
fn rule_wire_snapshots_pin_every_field_and_operator() {
    let wire: Value =
        serde_json::from_str(include_str!("fixtures/rule-conditions.json")).expect("rule fixture");
    let fields: Vec<RuleField> =
        serde_json::from_value(wire.get("fields").expect("fields field").clone())
            .expect("rule fields");
    assert_eq!(
        fields,
        [
            RuleField::ExeName,
            RuleField::IdentityKey,
            RuleField::DisplayName,
            RuleField::WindowClass,
            RuleField::RawTitle,
            RuleField::NormalizedTitle,
            RuleField::Document,
            RuleField::Project,
            RuleField::Profile,
            RuleField::Domain,
            RuleField::WebKind,
            RuleField::TabTitle,
            RuleField::BrowserProfile,
            RuleField::Category,
            RuleField::Tendency,
            RuleField::Activity
        ]
    );
    let operators: Vec<RuleOperator> =
        serde_json::from_value(wire.get("operators").expect("operators field").clone())
            .expect("rule operators");
    assert_eq!(
        operators,
        [
            RuleOperator::Equals,
            RuleOperator::Contains,
            RuleOperator::StartsWith,
            RuleOperator::EndsWith,
            RuleOperator::Regex,
            RuleOperator::DomainSuffix
        ]
    );
    snapshot::<Vec<RuleField>>(wire.get("fields").expect("fields field"));
    snapshot::<Vec<RuleOperator>>(wire.get("operators").expect("operators field"));
    for condition in wire
        .get("conditions")
        .expect("conditions field")
        .as_array()
        .expect("conditions")
    {
        snapshot::<RuleCondition>(condition);
        snapshot::<SelfregCondition>(condition);
    }
}

#[test]
fn selfreg_wire_snapshots_pin_uuid_requests() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/selfreg-requests.json"))
        .expect("selfreg requests");
    snapshot::<FocusChainsRequest>(wire.get("focus_chains").expect("focus_chains field"));
    snapshot::<FocusGetRequest>(wire.get("focus_get").expect("focus_get field"));
    snapshot::<FocusHistoryRequest>(wire.get("focus_history").expect("focus_history field"));
    snapshot::<FocusSaveChainRequest>(
        wire.get("focus_save_chain")
            .expect("focus_save_chain field"),
    );
    snapshot::<FocusCreateRequest>(wire.get("focus_create").expect("focus_create field"));
    snapshot::<FocusUpdateRequest>(wire.get("focus_update").expect("focus_update field"));
    snapshot::<FocusArchiveRequest>(wire.get("focus_archive").expect("focus_archive field"));
    snapshot::<FocusStartRequest>(wire.get("focus_start").expect("focus_start field"));
    snapshot::<FocusReserveRequest>(wire.get("focus_reserve").expect("focus_reserve field"));
    snapshot::<FocusImmediateRequest>(wire.get("focus_immediate").expect("focus_immediate field"));
    snapshot::<FocusCompleteRequest>(wire.get("focus_complete").expect("focus_complete field"));
    snapshot::<FocusAbandonRequest>(wire.get("focus_abandon").expect("focus_abandon field"));
    snapshot::<FocusReportRequest>(wire.get("focus_report").expect("focus_report field"));
    snapshot::<FocusJudgeFailRequest>(
        wire.get("focus_judge_fail")
            .expect("focus_judge_fail field"),
    );
    snapshot::<FocusPreviewAllowRequest>(
        wire.get("focus_preview_allow")
            .expect("focus_preview_allow field"),
    );
    snapshot::<FocusJudgeAllowRequest>(
        wire.get("focus_judge_allow")
            .expect("focus_judge_allow field"),
    );
    snapshot::<PolicyLibraryRequest>(wire.get("policy_library").expect("policy_library field"));
    snapshot::<PolicyTreeRequest>(wire.get("policy_tree").expect("policy_tree field"));
    snapshot::<PolicyHistoryRequest>(wire.get("policy_history").expect("policy_history field"));
    snapshot::<PolicyReviewRequest>(wire.get("policy_review").expect("policy_review field"));
    snapshot::<PolicyCreateRequest>(wire.get("policy_create").expect("policy_create field"));
    snapshot::<PolicyUpdateRequest>(wire.get("policy_update").expect("policy_update field"));
    snapshot::<PolicyArchiveRequest>(wire.get("policy_archive").expect("policy_archive field"));
    snapshot::<PolicyLightRequest>(wire.get("policy_light").expect("policy_light field"));
    snapshot::<PolicyPreviewExtinguishRequest>(
        wire.get("policy_preview_extinguish")
            .expect("policy_preview_extinguish field"),
    );
    snapshot::<PolicyExtinguishRequest>(
        wire.get("policy_extinguish")
            .expect("policy_extinguish field"),
    );
    snapshot::<PolicyEvaluateRequest>(wire.get("policy_evaluate").expect("policy_evaluate field"));
    snapshot::<PolicySettleRequest>(wire.get("policy_settle").expect("policy_settle field"));
    snapshot::<PolicyStrengthenRequest>(
        wire.get("policy_strengthen")
            .expect("policy_strengthen field"),
    );
    snapshot::<PolicyFreezeRequest>(wire.get("policy_freeze").expect("policy_freeze field"));
    snapshot::<PolicyUnfreezeRequest>(wire.get("policy_unfreeze").expect("policy_unfreeze field"));
    snapshot::<PolicyGroupCreateRequest>(
        wire.get("policy_group_create")
            .expect("policy_group_create field"),
    );
    snapshot::<PolicyGroupRelightMemberRequest>(
        wire.get("policy_group_relight_member")
            .expect("policy_group_relight_member field"),
    );
    snapshot::<SignalSourcesListRequest>(
        wire.get("signal_sources_list")
            .expect("signal_sources_list field"),
    );
    snapshot::<SignalSourcesCreateRequest>(
        wire.get("signal_sources_create")
            .expect("signal_sources_create field"),
    );
    snapshot::<SignalSourcesUpdateRequest>(
        wire.get("signal_sources_update")
            .expect("signal_sources_update field"),
    );
    snapshot::<SignalSourcesRotateRequest>(
        wire.get("signal_sources_rotate")
            .expect("signal_sources_rotate field"),
    );
    snapshot::<SignalSourcesDeleteRequest>(
        wire.get("signal_sources_delete")
            .expect("signal_sources_delete field"),
    );
    snapshot::<SignalStartRequest>(wire.get("signal_start").expect("signal_start field"));
    snapshot::<SignalReserveRequest>(wire.get("signal_reserve").expect("signal_reserve field"));
    snapshot::<SignalImmediateRequest>(
        wire.get("signal_immediate")
            .expect("signal_immediate field"),
    );
    snapshot::<SignalReportRequest>(wire.get("signal_report").expect("signal_report field"));
    snapshot::<SignalPolicyEvidenceRequest>(
        wire.get("signal_policy_evidence")
            .expect("signal_policy_evidence field"),
    );
    snapshot::<SignalHeartbeatRequest>(
        wire.get("signal_heartbeat")
            .expect("signal_heartbeat field"),
    );
}

#[test]
fn selfreg_wire_snapshots_pin_read_response_and_review_control() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/selfreg-snapshot.json"))
        .expect("selfreg snapshots");
    for value in wire.as_object().expect("snapshots").values() {
        snapshot::<SelfregSnapshot>(value);
    }
    let controls: Vec<Value> = serde_json::from_str(include_str!("fixtures/selfreg-control.json"))
        .expect("review controls");
    for value in controls {
        snapshot::<ControlBody>(&value);
        snapshot::<SelfregOpenReview>(value.get("selfreg_review").expect("selfreg_review field"));
    }
}

#[test]
fn browser_wire_snapshots_accept_shared_extension_contract_vectors() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/browser_contract.json"))
        .expect("shared browser contract");
    for vector in wire
        .get("cases")
        .expect("cases field")
        .as_array()
        .expect("browser cases")
    {
        let state: BrowserStateRequest =
            serde_json::from_value(vector.get("expected").expect("expected field").clone())
                .expect("decode extension state");
        state
            .validate()
            .expect("extension state passes Rust validation");
        snapshot::<BrowserStateRequest>(vector.get("expected").expect("expected field"));
    }
}

#[test]
fn rule_sets_get_wire_snapshots_pin_every_entry_and_body_kind() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/rule-sets-get.json"))
        .expect("rule sets get fixture");
    for kind in [
        "classification",
        "extraction",
        "privacy",
        "policy_check",
        "precedent",
    ] {
        // Policy checks expose their predicate and precedents their non-empty caps.
        snapshot::<RuleSetsGetResponse>(wire.get(kind).expect("indexed item"));
    }
}

#[test]
fn selfreg_wire_snapshots_pin_read_responses_and_nested_views() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/selfreg-responses.json"))
        .expect("selfreg responses");
    snapshot::<selfreg::FocusChainsResponse>(wire.get("focus_chains").expect("focus_chains field"));
    snapshot::<selfreg::FocusChainsResponse>(
        wire.get("focus_chains_empty")
            .expect("focus_chains_empty field"),
    );
    snapshot::<selfreg::FocusGetResponse>(wire.get("focus_get").expect("focus_get field"));
    snapshot::<selfreg::FocusGetResponse>(
        wire.get("focus_get_reservation")
            .expect("focus_get_reservation field"),
    );
    snapshot::<selfreg::FocusReportResponse>(wire.get("focus_report").expect("focus_report field"));
    snapshot::<selfreg::FocusPreviewAllowResponse>(
        wire.get("focus_preview_allow")
            .expect("focus_preview_allow field"),
    );
    snapshot::<selfreg::PolicyLibraryResponse>(
        wire.get("policy_library").expect("policy_library field"),
    );
    snapshot::<selfreg::PolicyLibraryResponse>(
        wire.get("policy_library_empty")
            .expect("policy_library_empty field"),
    );
    snapshot::<selfreg::PolicyTreeResponse>(wire.get("policy_tree").expect("policy_tree field"));
    snapshot::<selfreg::PolicyPreviewExtinguishResponse>(
        wire.get("policy_preview_extinguish")
            .expect("policy_preview_extinguish field"),
    );
    snapshot::<selfreg::PolicyEvaluateResponse>(
        wire.get("policy_evaluate").expect("policy_evaluate field"),
    );
    snapshot::<selfreg::PolicyEvaluateResponse>(
        wire.get("policy_evaluate_empty")
            .expect("policy_evaluate_empty field"),
    );
    snapshot::<selfreg::PolicyReviewResponse>(
        wire.get("policy_review").expect("policy_review field"),
    );
    snapshot::<selfreg::SignalSourcesListResponse>(
        wire.get("signal_sources_list")
            .expect("signal_sources_list field"),
    );
    snapshot::<selfreg::SignalSourcesListResponse>(
        wire.get("signal_sources_list_empty")
            .expect("signal_sources_list_empty field"),
    );
    snapshot::<selfreg::SignalSourcesSecretResponse>(
        wire.get("signal_sources_secret")
            .expect("signal_sources_secret field"),
    );
    snapshot::<selfreg::SignalSourcesSecretResponse>(
        wire.get("signal_sources_secret_replayed")
            .expect("signal_sources_secret_replayed field"),
    );
    snapshot::<selfreg::SignalSourcesUpdateResponse>(
        wire.get("signal_sources_update")
            .expect("signal_sources_update field"),
    );
    snapshot::<selfreg::SelfregReceipt>(wire.get("receipt").expect("receipt field"));
}

#[test]
fn selfreg_history_wire_snapshots_pin_domain_event_payloads() {
    // calls/view.rs embeds quartz-data's Event enum, including its protocol tag.
    let wire: Value = serde_json::from_str(include_str!("fixtures/selfreg-history.json"))
        .expect("selfreg history");
    snapshot::<selfreg::SelfregHistoryResponse>(&wire);
    let events = wire
        .get("events")
        .expect("events field")
        .as_array()
        .expect("history events");
    let kinds: std::collections::BTreeSet<_> = events
        .iter()
        .map(|event| {
            event
                .get("kind")
                .expect("kind field")
                .as_str()
                .expect("event kind")
        })
        .collect();
    // CTDP, RSIP and the storage redaction marker all reach history responses.
    assert_eq!(
        kinds,
        std::collections::BTreeSet::from([
            "chain_created",
            "chain_updated",
            "chain_archived",
            "reservation_created",
            "reservation_updated",
            "reservation_archived",
            "session_started",
            "session_completed",
            "session_abandoned",
            "reservation_made",
            "reservation_advanced",
            "reservation_fulfilled",
            "reservation_expired",
            "violation_suspected",
            "judged_fail",
            "judged_allow",
            "chain_reset",
            "policy_created",
            "policy_updated",
            "policy_lit",
            "policies_extinguished",
            "evidence_recorded",
            "settlement_deferred",
            "policy_settled",
            "history_redacted",
            "policy_strengthened",
            "policy_frozen",
            "policy_unfrozen",
            "policy_strength_reset",
            "policy_group_created",
            "policy_group_member_failed",
            "policy_group_member_relit",
        ])
    );
    for event in events {
        snapshot::<selfreg::SelfregEventRecord>(event);
        snapshot::<selfreg::SelfregEventPayload>(event.get("payload").expect("payload field"));
    }
    snapshot::<selfreg::SelfregHistoryResponse>(&serde_json::json!({
        "events": [], "next": null, "version": 100, "history_complete": true
    }));
}

#[test]
fn ui_open_and_settings_wire_snapshots_pin_client_bodies() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/ui-settings.json"))
        .expect("ui and settings fixture");
    for body in wire
        .get("ui_open")
        .expect("ui_open field")
        .as_object()
        .expect("ui open bodies")
        .values()
    {
        snapshot::<status::UiOpenRequest>(body);
        snapshot::<Request>(&serde_json::json!({"id": 1, "op": "ui.open", "body": body}));
    }
    snapshot::<settings::SettingsGetRequest>(wire.get("settings_get").expect("settings_get field"));
    for body in wire
        .get("settings_set")
        .expect("settings_set field")
        .as_object()
        .expect("settings updates")
        .values()
    {
        // SelfregSettingsCard sends each preference as a partial update.
        snapshot::<settings::SettingsSetRequest>(body);
        snapshot::<Request>(&serde_json::json!({"id": 2, "op": "settings.set", "body": body}));
    }
    snapshot::<settings::SettingsResponse>(
        wire.get("settings_response")
            .expect("settings_response field"),
    );
    snapshot::<settings::SettingsResponse>(
        wire.get("settings_response_disabled")
            .expect("settings_response_disabled field"),
    );
}

#[test]
fn ui_open_typed_requests_round_trip_without_changing_wire_bytes() {
    use quartz_protocol::client_request::CoreRequest;

    let wire: Value = serde_json::from_str(include_str!("fixtures/ui-settings.json"))
        .expect("ui and settings fixture");
    for body in wire["ui_open"]
        .as_object()
        .expect("UI open bodies")
        .values()
    {
        let request: status::UiOpenRequest =
            serde_json::from_value(body.clone()).expect("typed UI open request");
        let encoded = serde_json::to_vec(&request).expect("UI open bytes");
        assert_eq!(encoded, serde_json::to_vec(body).expect("fixture bytes"));
        assert_eq!(request.body().expect("request body"), *body);
        assert_eq!(
            serde_json::from_slice::<status::UiOpenRequest>(&encoded).expect("UI open round trip"),
            request
        );
    }
    assert_eq!(
        serde_json::to_string(&status::UiOpenRequest::default()).expect("plain UI open bytes"),
        "{}"
    );
}

#[test]
fn pending_judgment_preserves_field_order_with_and_without_summary() {
    for expected in [
        r#"{"target":{"object":"00000000-0000-4000-8000-000000000001","generation":1,"event_id":2},"evidence":{"kind":"none"},"at":3}"#,
        r#"{"target":{"object":"00000000-0000-4000-8000-000000000001","generation":1,"event_id":2},"evidence":{"kind":"none"},"at":3,"summary":{}}"#,
    ] {
        let pending: selfreg::FocusPendingSuspect =
            serde_json::from_str(expected).expect("pending judgment");
        assert_eq!(
            serde_json::to_string(&pending).expect("pending judgment bytes"),
            expected
        );
    }
}

#[test]
fn selfreg_page_wire_snapshot_reuses_existing_response_parts() {
    use quartz_protocol::{Op, client_request::CoreRequest};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/selfreg-page.json")).expect("page fixture");
    snapshot::<Request>(fixture.get("request").expect("request"));
    snapshot::<selfreg::SelfregPageRequest>(
        fixture
            .get("request")
            .expect("request")
            .get("body")
            .expect("body"),
    );
    snapshot::<selfreg::SelfregPageResponse>(fixture.get("response").expect("response"));
    assert_eq!(selfreg::SelfregPageRequest::OP, Op::SelfregPage);
    let mut body = fixture
        .get("request")
        .expect("request")
        .get("body")
        .expect("body")
        .clone();
    body.as_object_mut()
        .expect("object")
        .insert("extra".to_owned(), Value::Bool(true));
    assert!(serde_json::from_value::<selfreg::SelfregPageRequest>(body).is_err());
    let mut body = fixture
        .get("request")
        .expect("request")
        .get("body")
        .expect("body")
        .clone();
    body.pointer_mut("/logical_day")
        .expect("nested object")
        .as_object_mut()
        .expect("object")
        .insert("extra".to_owned(), Value::Bool(true));
    assert!(serde_json::from_value::<selfreg::SelfregPageRequest>(body).is_err());
    let mut response = fixture.get("response").expect("response").clone();
    response
        .as_object_mut()
        .expect("object")
        .insert("extra".to_owned(), Value::Bool(true));
    response
        .pointer_mut("/chains")
        .expect("nested object")
        .as_object_mut()
        .expect("object")
        .insert("extra".to_owned(), Value::Bool(true));
    assert_eq!(
        serde_json::from_value::<selfreg::SelfregPageResponse>(response).expect("future fields"),
        serde_json::from_value::<selfreg::SelfregPageResponse>(
            fixture.get("response").expect("response").clone()
        )
        .expect("response")
    );
}

#[test]
fn ui_open_abandon_confirmation_route_round_trips() {
    let review = SelfregOpenReview::Abandon {
        object: "20000000-0000-0000-0000-000000000001"
            .parse()
            .expect("object"),
        generation: selfreg::ChainGeneration(4),
        version: selfreg::SelfregVersion(9),
    };
    let body = ControlBody::with_selfreg_review(quartz_protocol::ControlOp::UiShow, review.clone())
        .expect("control");
    assert_eq!(body.selfreg_review().expect("review"), Some(review));
    snapshot::<ControlBody>(
        &serde_json::json!({"op":"ui.show", "selfreg_review":{"kind":"abandon","object":"20000000-0000-0000-0000-000000000001","generation":4,"version":9}}),
    );
}

#[test]
fn tray_confirmation_preserves_existing_abandon_request_bytes() {
    let existing = serde_json::json!({"request_uuid":"10000000-0000-0000-0000-000000000001","expected_version":9,"target":{"kind":"task","object":"20000000-0000-0000-0000-000000000001","generation":4,"session_uuid":"10000000-0000-0000-0000-000000000002"}});
    let mut request: FocusAbandonRequest =
        serde_json::from_value(existing.clone()).expect("existing request");
    assert!(!request.tray_confirmation);
    assert_eq!(serde_json::to_value(&request).expect("wire"), existing);
    request.tray_confirmation = true;
    assert!(
        serde_json::to_value(request)
            .expect("tray confirmation")
            .get("tray_confirmation")
            .expect("tray_confirmation field")
            .as_bool()
            .expect("boolean tray_confirmation field")
    );
}

#[test]
fn selfreg_evidence_wire_snapshots_and_permissions() {
    use quartz_protocol::{Op, Role, client_request::CoreRequest};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/focus-evidence.json")).expect("fixture");
    for request in fixture
        .get("requests")
        .expect("requests field")
        .as_array()
        .expect("requests")
    {
        snapshot::<selfreg::FocusEvidenceRequest>(request);
    }
    for response in fixture
        .get("responses")
        .expect("responses field")
        .as_array()
        .expect("responses")
    {
        snapshot::<selfreg::FocusEvidenceResponse>(response);
    }
    assert_eq!(selfreg::FocusEvidenceRequest::OP, Op::FocusEvidence);
    assert_eq!(
        serde_json::to_value(Op::FocusEvidence).expect("op"),
        "focus.evidence"
    );
    for role in [Role::Ui, Role::Cli, Role::Mcp] {
        assert!(role.authorize(Op::FocusEvidence).is_ok());
    }
    for role in [Role::Browser, Role::External] {
        assert!(role.authorize(Op::FocusEvidence).is_err());
    }
    assert!(
        serde_json::from_value::<selfreg::FocusEvidenceRequest>(
            serde_json::json!({"target":{"kind":"pending_list","extra":true}})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<selfreg::FocusEvidenceRequest>(
            serde_json::json!({"target":{"kind":"pending_list"},"extra":true})
        )
        .is_err()
    );
}
