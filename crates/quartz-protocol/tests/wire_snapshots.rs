use quartz_protocol::{
    BuiltinCategory, CategoryTendency, ControlBody, Request, RuleField, RuleOperator,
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
                assert_key_sets(&actual[key], value);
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
fn category_wire_snapshots_pin_all_builtin_tendency_and_palette_values() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/category-variants.json"))
        .expect("category fixture");
    snapshot::<CategoriesListResponse>(&wire["list_response"]);
    snapshot::<Vec<Category>>(&wire["query_categories"]);
    let builtins: Vec<BuiltinCategory> =
        serde_json::from_value(wire["builtin_categories"].clone()).expect("builtin categories");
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
        serde_json::from_value(wire["tendencies"].clone()).expect("tendencies");
    assert_eq!(
        tendencies,
        [
            CategoryTendency::Focus,
            CategoryTendency::Neutral,
            CategoryTendency::Distraction
        ]
    );
    snapshot::<Vec<BuiltinCategory>>(&wire["builtin_categories"]);
    snapshot::<Vec<CategoryTendency>>(&wire["tendencies"]);
    for entity in wire["list_response"]["entities"]
        .as_array()
        .expect("category entities")
    {
        snapshot::<CategoriesCreateRequest>(&serde_json::json!({"entity": {
            "uuid": entity["uuid"], "parent_uuid": entity["parent_uuid"], "name": entity["name"],
            "color": entity["color"], "tendency": entity["tendency"]
        }}));
        snapshot::<CategoriesUpdateRequest>(&serde_json::json!({"entity": {
            "uuid": entity["uuid"], "parent_uuid": entity["parent_uuid"], "name": entity["name"],
            "color": entity["color"], "tendency": entity["tendency"]
        }}));
    }
}

#[test]
fn rule_wire_snapshots_pin_every_field_and_operator() {
    let wire: Value =
        serde_json::from_str(include_str!("fixtures/rule-conditions.json")).expect("rule fixture");
    let fields: Vec<RuleField> =
        serde_json::from_value(wire["fields"].clone()).expect("rule fields");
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
            RuleField::TabTitle,
            RuleField::BrowserProfile,
            RuleField::Category,
            RuleField::Tendency,
            RuleField::Activity
        ]
    );
    let operators: Vec<RuleOperator> =
        serde_json::from_value(wire["operators"].clone()).expect("rule operators");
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
    snapshot::<Vec<RuleField>>(&wire["fields"]);
    snapshot::<Vec<RuleOperator>>(&wire["operators"]);
    for condition in wire["conditions"].as_array().expect("conditions") {
        snapshot::<RuleCondition>(condition);
        snapshot::<SelfregCondition>(condition);
    }
}

#[test]
fn selfreg_wire_snapshots_pin_uuid_requests() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/selfreg-requests.json"))
        .expect("selfreg requests");
    snapshot::<FocusChainsRequest>(&wire["focus_chains"]);
    snapshot::<FocusGetRequest>(&wire["focus_get"]);
    snapshot::<FocusHistoryRequest>(&wire["focus_history"]);
    snapshot::<FocusSaveChainRequest>(&wire["focus_save_chain"]);
    snapshot::<FocusCreateRequest>(&wire["focus_create"]);
    snapshot::<FocusUpdateRequest>(&wire["focus_update"]);
    snapshot::<FocusArchiveRequest>(&wire["focus_archive"]);
    snapshot::<FocusStartRequest>(&wire["focus_start"]);
    snapshot::<FocusReserveRequest>(&wire["focus_reserve"]);
    snapshot::<FocusImmediateRequest>(&wire["focus_immediate"]);
    snapshot::<FocusCompleteRequest>(&wire["focus_complete"]);
    snapshot::<FocusAbandonRequest>(&wire["focus_abandon"]);
    snapshot::<FocusReportRequest>(&wire["focus_report"]);
    snapshot::<FocusJudgeFailRequest>(&wire["focus_judge_fail"]);
    snapshot::<FocusPreviewAllowRequest>(&wire["focus_preview_allow"]);
    snapshot::<FocusJudgeAllowRequest>(&wire["focus_judge_allow"]);
    snapshot::<PolicyLibraryRequest>(&wire["policy_library"]);
    snapshot::<PolicyTreeRequest>(&wire["policy_tree"]);
    snapshot::<PolicyHistoryRequest>(&wire["policy_history"]);
    snapshot::<PolicyReviewRequest>(&wire["policy_review"]);
    snapshot::<PolicyCreateRequest>(&wire["policy_create"]);
    snapshot::<PolicyUpdateRequest>(&wire["policy_update"]);
    snapshot::<PolicyArchiveRequest>(&wire["policy_archive"]);
    snapshot::<PolicyLightRequest>(&wire["policy_light"]);
    snapshot::<PolicyPreviewExtinguishRequest>(&wire["policy_preview_extinguish"]);
    snapshot::<PolicyExtinguishRequest>(&wire["policy_extinguish"]);
    snapshot::<PolicyEvaluateRequest>(&wire["policy_evaluate"]);
    snapshot::<PolicySettleRequest>(&wire["policy_settle"]);
    snapshot::<PolicyStrengthenRequest>(&wire["policy_strengthen"]);
    snapshot::<PolicyFreezeRequest>(&wire["policy_freeze"]);
    snapshot::<PolicyUnfreezeRequest>(&wire["policy_unfreeze"]);
    snapshot::<PolicyGroupCreateRequest>(&wire["policy_group_create"]);
    snapshot::<PolicyGroupRelightMemberRequest>(&wire["policy_group_relight_member"]);
    snapshot::<SignalSourcesListRequest>(&wire["signal_sources_list"]);
    snapshot::<SignalSourcesCreateRequest>(&wire["signal_sources_create"]);
    snapshot::<SignalSourcesUpdateRequest>(&wire["signal_sources_update"]);
    snapshot::<SignalSourcesRotateRequest>(&wire["signal_sources_rotate"]);
    snapshot::<SignalSourcesDeleteRequest>(&wire["signal_sources_delete"]);
    snapshot::<SignalStartRequest>(&wire["signal_start"]);
    snapshot::<SignalReserveRequest>(&wire["signal_reserve"]);
    snapshot::<SignalImmediateRequest>(&wire["signal_immediate"]);
    snapshot::<SignalReportRequest>(&wire["signal_report"]);
    snapshot::<SignalPolicyEvidenceRequest>(&wire["signal_policy_evidence"]);
    snapshot::<SignalHeartbeatRequest>(&wire["signal_heartbeat"]);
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
        snapshot::<SelfregOpenReview>(&value["selfreg_review"]);
    }
}

#[test]
fn browser_wire_snapshots_accept_shared_extension_contract_vectors() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/browser_contract.json"))
        .expect("shared browser contract");
    for vector in wire["cases"].as_array().expect("browser cases") {
        let state: BrowserStateRequest =
            serde_json::from_value(vector["expected"].clone()).expect("decode extension state");
        state
            .validate()
            .expect("extension state passes Rust validation");
        snapshot::<BrowserStateRequest>(&vector["expected"]);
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
        snapshot::<RuleSetsGetResponse>(&wire[kind]);
    }
}

#[test]
fn selfreg_wire_snapshots_pin_read_responses_and_nested_views() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/selfreg-responses.json"))
        .expect("selfreg responses");
    snapshot::<selfreg::FocusChainsResponse>(&wire["focus_chains"]);
    snapshot::<selfreg::FocusChainsResponse>(&wire["focus_chains_empty"]);
    snapshot::<selfreg::FocusGetResponse>(&wire["focus_get"]);
    snapshot::<selfreg::FocusGetResponse>(&wire["focus_get_reservation"]);
    snapshot::<selfreg::FocusReportResponse>(&wire["focus_report"]);
    snapshot::<selfreg::FocusPreviewAllowResponse>(&wire["focus_preview_allow"]);
    snapshot::<selfreg::PolicyLibraryResponse>(&wire["policy_library"]);
    snapshot::<selfreg::PolicyLibraryResponse>(&wire["policy_library_empty"]);
    snapshot::<selfreg::PolicyTreeResponse>(&wire["policy_tree"]);
    snapshot::<selfreg::PolicyPreviewExtinguishResponse>(&wire["policy_preview_extinguish"]);
    snapshot::<selfreg::PolicyEvaluateResponse>(&wire["policy_evaluate"]);
    snapshot::<selfreg::PolicyEvaluateResponse>(&wire["policy_evaluate_empty"]);
    snapshot::<selfreg::PolicyReviewResponse>(&wire["policy_review"]);
    snapshot::<selfreg::SignalSourcesListResponse>(&wire["signal_sources_list"]);
    snapshot::<selfreg::SignalSourcesListResponse>(&wire["signal_sources_list_empty"]);
    snapshot::<selfreg::SignalSourcesSecretResponse>(&wire["signal_sources_secret"]);
    snapshot::<selfreg::SignalSourcesSecretResponse>(&wire["signal_sources_secret_replayed"]);
    snapshot::<selfreg::SignalSourcesUpdateResponse>(&wire["signal_sources_update"]);
    snapshot::<selfreg::SelfregReceipt>(&wire["receipt"]);
}

#[test]
fn selfreg_history_wire_snapshots_pin_domain_event_payloads() {
    // calls/view.rs embeds quartz-data's Event enum, including its protocol tag.
    let wire: Value = serde_json::from_str(include_str!("fixtures/selfreg-history.json"))
        .expect("selfreg history");
    snapshot::<selfreg::SelfregHistoryResponse>(&wire);
    let events = wire["events"].as_array().expect("history events");
    let kinds: std::collections::BTreeSet<_> = events
        .iter()
        .map(|event| event["kind"].as_str().expect("event kind"))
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
        snapshot::<selfreg::SelfregEventPayload>(&event["payload"]);
    }
    snapshot::<selfreg::SelfregHistoryResponse>(&serde_json::json!({
        "events": [], "next": null, "version": 100, "history_complete": true
    }));
}

#[test]
fn ui_open_and_settings_wire_snapshots_pin_client_bodies() {
    let wire: Value = serde_json::from_str(include_str!("fixtures/ui-settings.json"))
        .expect("ui and settings fixture");
    snapshot::<status::UiOpenRequest>(&wire["ui_open"]["open"]);
    for body in wire["ui_open"]
        .as_object()
        .expect("ui open bodies")
        .values()
    {
        // toast::ForwardRequest lives in quartz-core until A11 moves it into protocol.
        snapshot::<Request>(&serde_json::json!({"id": 1, "op": "ui.open", "body": body}));
        if body.get("toast").is_some() {
            snapshot::<std::collections::BTreeMap<String, String>>(body);
        }
    }
    snapshot::<settings::SettingsGetRequest>(&wire["settings_get"]);
    for body in wire["settings_set"]
        .as_object()
        .expect("settings updates")
        .values()
    {
        // SelfregSettingsCard sends each preference as a partial update.
        snapshot::<settings::SettingsSetRequest>(body);
        snapshot::<Request>(&serde_json::json!({"id": 2, "op": "settings.set", "body": body}));
    }
    snapshot::<settings::SettingsResponse>(&wire["settings_response"]);
    snapshot::<settings::SettingsResponse>(&wire["settings_response_disabled"]);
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
    assert_eq!(
        serde_json::to_value(request).expect("tray confirmation")["tray_confirmation"],
        true
    );
}

#[test]
fn selfreg_evidence_wire_snapshots_and_permissions() {
    use quartz_protocol::{Op, Role, client_request::CoreRequest};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/focus-evidence.json")).expect("fixture");
    for request in fixture["requests"].as_array().expect("requests") {
        snapshot::<selfreg::FocusEvidenceRequest>(request);
    }
    for response in fixture["responses"].as_array().expect("responses") {
        snapshot::<selfreg::FocusEvidenceResponse>(response);
    }
    assert_eq!(selfreg::FocusEvidenceRequest::OP, Op::FocusEvidence);
    assert_eq!(
        serde_json::to_value(Op::FocusEvidence).expect("op"),
        "focus.evidence"
    );
    for role in [Role::Ui, Role::Cli] {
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
