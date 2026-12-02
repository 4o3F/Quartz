use quartz_protocol::{ControlBody, ControlOp, SelfregOpenReview};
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
    for invalid in [
        Value::Null,
        json!({"kind": "pending", "object": "invalid"}),
        json!({"kind": "pending_list", "extra": true}),
    ] {
        *body.fields.values_mut().next().expect("review payload") = invalid;
        assert!(body.selfreg_review().is_err());
    }
}
