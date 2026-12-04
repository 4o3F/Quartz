use quartz_protocol::{Op, client_request::CoreRequest};
use quartz_schema::categories::{
    CategoriesArchiveRequest, CategoriesCreateRequest, CategoriesListRequest,
    CategoriesListResponse, CategoriesReorderRequest, CategoriesUpdateRequest, CategoryResponse,
};
use quartz_schema::status::AcceptedBody;
use serde::Serialize;

fn snapshot<T: serde::de::DeserializeOwned + Serialize>(value: &serde_json::Value) {
    let decoded: T = serde_json::from_value(value.clone()).expect("typed category wire value");
    assert_eq!(
        serde_json::to_value(decoded).expect("category JSON"),
        *value
    );
}

#[test]
fn category_colors_are_validated_when_decoding_requests_and_responses() {
    let fixtures: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/categories.json")).expect("wire snapshots");
    let variants: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/category-variants.json"))
            .expect("category variants");
    for color in [
        "", "cat.0", "cat.15", "cat.01", "cat.+1", "Neutral", "cat.1 ",
    ] {
        let mut create = fixtures["create"].clone();
        create["entity"]["color"] = serde_json::json!(color);
        assert!(serde_json::from_value::<CategoriesCreateRequest>(create).is_err());
        let mut update = fixtures["update"].clone();
        update["entity"]["color"] = serde_json::json!(color);
        assert!(serde_json::from_value::<CategoriesUpdateRequest>(update).is_err());
        let mut response = fixtures["entity_response"].clone();
        response["entity"]["color"] = serde_json::json!(color);
        assert!(serde_json::from_value::<CategoryResponse>(response).is_err());
        let mut query = variants["query_categories"][0].clone();
        query["color"] = serde_json::json!(color);
        assert!(serde_json::from_value::<quartz_schema::query::Category>(query).is_err());
    }
}

#[test]
fn category_wire_snapshots_cover_every_request_and_response() {
    let wire: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/categories.json")).expect("wire snapshots");
    snapshot::<CategoriesCreateRequest>(&wire["create"]);
    snapshot::<CategoriesUpdateRequest>(&wire["update"]);
    snapshot::<CategoriesReorderRequest>(&wire["reorder"]);
    snapshot::<CategoriesArchiveRequest>(&wire["archive"]);
    snapshot::<CategoriesListRequest>(&wire["list"]);
    snapshot::<CategoryResponse>(&wire["entity_response"]);
    snapshot::<CategoriesListResponse>(&wire["list_response"]);
    snapshot::<AcceptedBody>(&wire["accepted"]);
    assert_eq!(CategoriesListRequest::OP, Op::CategoriesList);
    assert_eq!(CategoriesCreateRequest::OP, Op::CategoriesCreate);
    assert_eq!(CategoriesUpdateRequest::OP, Op::CategoriesUpdate);
    assert_eq!(CategoriesReorderRequest::OP, Op::CategoriesReorder);
    assert_eq!(CategoriesArchiveRequest::OP, Op::CategoriesArchive);
    assert_eq!(
        CategoriesCreateRequest::response(wire["entity_response"].clone())
            .expect("typed response")
            .entity
            .name
            .as_deref(),
        Some("研究")
    );
}
