use quartz_protocol::{
    BuiltinCategory, CategoryTendency, ControlBody, RuleField, RuleOperator,
    browser::BrowserStateRequest,
    categories::{CategoriesCreateRequest, CategoriesListResponse, CategoriesUpdateRequest},
    query::Category,
    rules::RuleCondition,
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
