use quartz_schema::annotations::{
    AnnotationCategory, AnnotationsCreateRequest, AnnotationsDeleteRequest,
    AnnotationsUpdateRequest, CreateAnnotation, QueryAnnotationsRequest, UpdateAnnotation,
};

#[test]
fn saved_annotation_wire_snapshots_round_trip() {
    use quartz_protocol::{Op, client_request::CoreRequest};
    let request_wire: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/annotations-request.json"))
            .expect("request snapshot");
    let request: QueryAnnotationsRequest =
        serde_json::from_value(request_wire.clone()).expect("request");
    assert_eq!(request.body().expect("request body"), request_wire);
    assert_eq!(QueryAnnotationsRequest::OP, Op::QueryAnnotations);
    let wire: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/annotations-normal.json")).expect("snapshot");
    let response = QueryAnnotationsRequest::response(wire.clone()).expect("typed response");
    assert_eq!(
        serde_json::to_value(&response).expect("encode response"),
        wire
    );
    assert!(!response.truncated);
}

#[test]
fn typed_write_bodies_round_trip_and_canonicalize_uuid_identity() {
    let wire = serde_json::json!({"entities":[{"uuid":"ABCDEF00-0000-4000-8000-000000000001","kind":"offline_activity","start_utc_ms":-1000,"end_utc_ms":1000,"category":{"kind":"builtin","key":"communication"},"label":"会议","note":null}]});
    let request: AnnotationsCreateRequest = serde_json::from_value(wire).expect("create body");
    assert_eq!(
        request
            .entities
            .first()
            .expect("snapshot contains entities")
            .uuid
            .0
            .to_string(),
        "abcdef00-0000-4000-8000-000000000001"
    );
    assert_eq!(
        request,
        serde_json::from_value(serde_json::to_value(&request).expect("encode"))
            .expect("round trip")
    );
    let update: AnnotationsUpdateRequest = serde_json::from_value(serde_json::json!({"entities":[{"uuid":"abcdef00-0000-4000-8000-000000000001","start_utc_ms":0,"end_utc_ms":1}]})).expect("update without kind");
    assert_eq!(
        update
            .entities
            .first()
            .expect("snapshot contains entities")
            .kind,
        None
    );
    assert_eq!(
        update
            .entities
            .first()
            .expect("snapshot contains entities")
            .values
            .category,
        None
    );
    assert_eq!(
        update
            .entities
            .first()
            .expect("snapshot contains entities")
            .values
            .label,
        None
    );
    assert_eq!(
        update
            .entities
            .first()
            .expect("snapshot contains entities")
            .values
            .label_preset,
        None
    );
    assert_eq!(
        update
            .entities
            .first()
            .expect("snapshot contains entities")
            .values
            .note,
        None
    );
    let delete: AnnotationsDeleteRequest = serde_json::from_value(
        serde_json::json!({"uuids":["abcdef00-0000-4000-8000-000000000001"]}),
    )
    .expect("delete body");
    assert_eq!(
        *delete.uuids.first().expect("snapshot contains uuids"),
        request
            .entities
            .first()
            .expect("snapshot contains entities")
            .uuid
    );
    for invalid in [
        serde_json::json!({"uuids":["invalid"]}),
        serde_json::json!({"uuids":[null]}),
    ] {
        assert!(serde_json::from_value::<AnnotationsDeleteRequest>(invalid).is_err());
    }
}
#[test]
fn annotation_category_rejects_unknown_request_fields_but_accepts_response_fields() {
    let category = serde_json::json!({"kind":"builtin","key":"communication","future":true});
    assert!(serde_json::from_value::<AnnotationCategory>(category.clone()).is_ok());
    let entity = serde_json::json!({"uuid":"abcdef00-0000-4000-8000-000000000001","kind":"note","start_utc_ms":0,"end_utc_ms":1,"category":category});
    assert!(serde_json::from_value::<CreateAnnotation>(entity.clone()).is_err());
    assert!(serde_json::from_value::<UpdateAnnotation>(entity).is_err());
}
