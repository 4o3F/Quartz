use quartz_protocol::{Op, client_request::CoreRequest};
use quartz_schema::data::{
    BackupEntry, DataBackupRequest, DataCompactRequest, DataCompactResponse,
    DataDeleteRangeRequest, DataDeleteRangeResponse, DataDeleteSubjectRequest, DataInfoRequest,
    DataInfoResponse,
};
use serde::Serialize;

#[test]
fn subject_delete_wire_preserves_subject_and_half_open_bounds() {
    for subject in [
        serde_json::json!({"kind":"app", "exe":"editor.exe"}),
        serde_json::json!({"kind":"domain", "domain":"example.org"}),
    ] {
        let value = serde_json::json!({"subject":subject, "start_utc_ms":10, "end_utc_ms":20});
        let request: DataDeleteSubjectRequest =
            serde_json::from_value(value.clone()).expect("request");
        assert_eq!(serde_json::to_value(request).expect("round trip"), value);
    }
    assert_eq!(DataDeleteSubjectRequest::OP, Op::DataDeleteSubject);
}

fn snapshot<T: serde::de::DeserializeOwned + Serialize>(value: &serde_json::Value) {
    let decoded: T = serde_json::from_value(value.clone()).expect("typed data wire value");
    assert_eq!(serde_json::to_value(decoded).expect("data JSON"), *value);
}

#[test]
fn data_wire_snapshots_cover_every_request_and_response() {
    let wire: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/data.json")).expect("data wire snapshots");
    snapshot::<DataInfoRequest>(&wire["info_request"]);
    snapshot::<DataInfoResponse>(&wire["info_response"]);
    snapshot::<DataBackupRequest>(&wire["backup_request"]);
    snapshot::<BackupEntry>(&wire["backup_response"]);
    snapshot::<DataCompactRequest>(&wire["compact_request"]);
    snapshot::<DataCompactResponse>(&wire["compact_response"]);
    snapshot::<DataDeleteRangeRequest>(&wire["delete_range_request"]);
    snapshot::<DataDeleteRangeResponse>(&wire["delete_range_response"]);

    assert_eq!(DataInfoRequest::OP, Op::DataInfo);
    assert_eq!(DataBackupRequest::OP, Op::DataBackup);
    assert_eq!(DataCompactRequest::OP, Op::DataCompact);
    assert_eq!(DataDeleteRangeRequest::OP, Op::DataDeleteRange);

    assert!(serde_json::from_value::<DataInfoRequest>(serde_json::json!({"extra": true})).is_err());
    assert!(
        serde_json::from_value::<DataBackupRequest>(serde_json::json!({"extra": true})).is_err()
    );
    assert!(
        serde_json::from_value::<DataCompactRequest>(serde_json::json!({"extra": true})).is_err()
    );
    assert!(
        serde_json::from_value::<DataDeleteRangeRequest>(serde_json::json!({
            "start_date": "2026-11-20",
            "end_date": "2026-11-22",
            "extra": true
        }))
        .is_err()
    );
}
