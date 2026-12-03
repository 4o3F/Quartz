use quartz_protocol::{ControlBody, ControlOp, selfreg::SelfregOpenReview};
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
    use quartz_protocol::selfreg::{SelfregEvidence, SelfregEvidenceView};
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
