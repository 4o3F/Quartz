use quartz_protocol::{ControlBody, ControlOp};
use quartz_schema::selfreg::SelfregOpenReview;
use serde_json::{Value, json};

#[test]
fn review_constructor_and_accessor_preserve_wire_snapshots() {
    let controls: Vec<Value> = serde_json::from_str(include_str!("fixtures/selfreg-control.json"))
        .expect("review controls");
    for expected in controls {
        let body: ControlBody = serde_json::from_value(expected.clone()).expect("control body");
        let review = body
            .selfreg_review()
            .expect("review payload")
            .expect("review");
        let constructed =
            ControlBody::with_selfreg_review(body.op, review.clone()).expect("review control");
        assert_eq!(
            constructed.selfreg_review().expect("review payload"),
            Some(review)
        );
        assert_eq!(constructed, body);
        let actual = serde_json::to_value(constructed).expect("control JSON");
        assert_eq!(actual, expected);
        assert_eq!(
            serde_json::to_vec(&actual).expect("canonical control"),
            serde_json::to_vec(&expected).expect("canonical fixture")
        );
    }
}

#[test]
fn review_accessor_distinguishes_missing_and_invalid_payloads() {
    let mut body = ControlBody {
        op: ControlOp::UiShow,
        fields: serde_json::Map::new(),
    };
    assert_eq!(body.selfreg_review().expect("no review"), None);
    body = ControlBody::with_selfreg_review(body.op, SelfregOpenReview::PendingList)
        .expect("review control");
    for invalid in [Value::Null, json!({"kind": "pending", "object": "invalid"})] {
        *body.fields.values_mut().next().expect("review payload") = invalid;
        assert!(body.selfreg_review().is_err());
    }
}

#[test]
fn evidence_ranges_round_trip_max_sqlite_id_and_reject_overflow() {
    use quartz_schema::selfreg::{SelfregEvidence, SelfregEvidenceView};
    for kind in ["foreground", "availability"] {
        let text = format!(
            r#"{{"kind":"facts","fact_kind":"{kind}","first":9223372036854775807,"last":9223372036854775807}}"#
        );
        let evidence: SelfregEvidence = serde_json::from_str(&text).expect("max SQLite ID");
        assert_eq!(
            serde_json::to_string(&evidence).expect("encode request"),
            text
        );
        let view: SelfregEvidenceView =
            serde_json::from_str(&text).expect("max SQLite response ID");
        assert_eq!(serde_json::to_string(&view).expect("encode response"), text);
        for field in ["first", "last"] {
            for invalid in [
                json!(-1),
                json!(9_223_372_036_854_775_808_u64),
                json!(u64::MAX),
            ] {
                let mut value: Value = serde_json::from_str(&text).expect("range JSON");
                value[field] = invalid;
                assert!(serde_json::from_value::<SelfregEvidence>(value.clone()).is_err());
                assert!(serde_json::from_value::<SelfregEvidenceView>(value).is_err());
            }
        }
    }
}

#[test]
fn selfreg_focus_definition_families_preserve_bytes_and_field_strictness() {
    use quartz_schema::selfreg::{
        FocusChainDefinition, FocusChainDefinitionView, FocusDefinition, FocusDefinitionView,
        FocusGroupRequirement, FocusGroupRequirementView, FocusHierarchy, FocusHierarchyView,
        FocusLevelRequirements, FocusLevelRequirementsView, FocusMonitorCondition,
        FocusMonitorConditionView, FocusMonitorSettings, FocusMonitorSettingsView,
        FocusReservationDefinition, FocusReservationDefinitionView, FocusReservationStage,
        FocusReservationStageView, FocusSuspectRef, FocusSuspectRefView, FocusTaskSpec,
        FocusTaskSpecView,
    };
    use serde::{Serialize, de::DeserializeOwned};

    fn check<Request: DeserializeOwned + Serialize, View: DeserializeOwned + Serialize>(
        value: Value,
    ) {
        let request: Request = serde_json::from_value(value.clone()).expect("strict request");
        let view: View = serde_json::from_value(value.clone()).expect("tolerant view");
        assert_eq!(
            serde_json::to_vec(&request).expect("request bytes"),
            serde_json::to_vec(&view).expect("view bytes")
        );
        let mut extended = value;
        extended
            .as_object_mut()
            .expect("object")
            .insert("future_field".into(), json!(true));
        assert!(serde_json::from_value::<Request>(extended.clone()).is_err());
        assert!(serde_json::from_value::<View>(extended).is_ok());
    }

    let task = json!({"kind": "open"});
    let condition = json!({"kind": "distraction"});
    let monitor = json!({"version": 1, "grace_ms": 1, "conditions": [condition]});
    let group = json!({"kind": "unit_type_target", "unit_type": "page", "count": 1});
    let level = json!({"level": 1, "requirements": [group]});
    let hierarchy = json!({"version": 1, "arities": [2], "requirements": [level]});
    let chain = json!({
        "version": 1, "id": "00000000-0000-4000-8000-000000000001",
        "name": "Read", "marker": "book", "task": task,
        "observability": "on_computer", "default_unit_type": null,
        "hierarchy": hierarchy, "monitor": monitor
    });
    let stage = json!({"signal": "immediate", "within_ms": null});
    let reservation = json!({
        "version": 1, "id": "00000000-0000-4000-8000-000000000002",
        "target_chain": "00000000-0000-4000-8000-000000000001",
        "stages": [stage], "per_count_ms": null
    });
    check::<FocusTaskSpec, FocusTaskSpecView>(task);
    check::<FocusMonitorCondition, FocusMonitorConditionView>(condition);
    check::<FocusMonitorSettings, FocusMonitorSettingsView>(monitor);
    check::<FocusGroupRequirement, FocusGroupRequirementView>(group);
    check::<FocusLevelRequirements, FocusLevelRequirementsView>(level);
    check::<FocusHierarchy, FocusHierarchyView>(hierarchy);
    check::<FocusChainDefinition, FocusChainDefinitionView>(chain.clone());
    check::<FocusReservationStage, FocusReservationStageView>(stage);
    check::<FocusReservationDefinition, FocusReservationDefinitionView>(reservation);
    check::<FocusDefinition, FocusDefinitionView>(json!({"kind": "chain", "definition": chain}));
    check::<FocusSuspectRef, FocusSuspectRefView>(json!({
        "object": "00000000-0000-4000-8000-000000000001", "generation": 0, "event_id": 1
    }));
}
