//! Request types bind each operation to its response schema.

use crate::{
    Hello, HelloResponse, Op,
    annotations::{
        AnnotationsCreateRequest, AnnotationsDeleteRequest, AnnotationsResponse,
        AnnotationsUpdateRequest,
    },
    query::{
        QueryDayRequest, QueryDayResponse, QueryEntityDetailRequest, QueryEntityDetailResponse,
        QueryFactsRequest, QueryFactsResponse, QueryPendingAwayRequest, QueryPendingAwayResponse,
        QueryRangeRequest, QueryRangeResponse, QuerySegmentDetailRequest,
        QuerySegmentDetailResponse, QueryTimelineRequest, QueryTimelineResponse,
        QueryUnclassifiedRequest, QueryUnclassifiedResponse,
    },
    settings::{SettingsGetRequest, SettingsResponse, SettingsSetRequest},
    status::{
        AcceptedBody, CoreStatusRequest, CoreStatusResponse, UiFirstFrameRequest, UiHiddenRequest,
        UiOpenRequest,
    },
    timed::{
        PrivacyModeSetRequest, TimedPolicyResponse, TrackingKeepAliveRequest, TrackingPauseRequest,
        TrackingResumeRequest,
    },
    topic::{Subscribe, SubscribeResponse, Unsubscribe},
};
use serde::{Serialize, de::DeserializeOwned};

/// A request with a fixed operation and response type.
pub trait CoreRequest: Serialize {
    /// Response encoded by the server and decoded after request identity correlation.
    type Response: Serialize + DeserializeOwned;
    /// Wire operation for this body.
    const OP: Op;

    /// Encodes a request body without exposing serialization to the transport.
    ///
    /// # Errors
    /// Returns a JSON encoding failure.
    fn body(&self) -> Result<serde_json::Value, serde_json::Error> {
        serde_json::to_value(self)
    }

    /// Decodes the correlated successful response.
    ///
    /// # Errors
    /// Rejects a body that does not match the response schema.
    fn response(body: serde_json::Value) -> Result<Self::Response, serde_json::Error> {
        serde_json::from_value(body)
    }
}

macro_rules! requests {
    ($($request:ty => $op:ident => $response:ty),* $(,)?) => {$ (
        impl CoreRequest for $request {
            type Response = $response;
            const OP: Op = Op::$op;
        }
    )*};
}
requests! {
    crate::app_icon::AppIconRequest => AppIcon => crate::app_icon::AppIconResponse,
    crate::rules::RulesPreviewRequest => RulesPreview => crate::rules::RulesPreviewResponse,
    crate::rules::RulesTextValidateRequest => RulesTextValidate => crate::rules::RulesTextValidateResponse,
    crate::rules::RulesTextExportRequest => RulesTextExport => crate::rules::RulesTextExportResponse,
    crate::rules::RulesTextImportRequest => RulesTextImport => crate::rules::RuleSetsWriteResponse,
    crate::rules::RuleSetsTreeRequest => RuleSetsTree => crate::rules::RuleSetsTreeResponse,
    crate::rules::RuleSetsGetRequest => RuleSetsGet => crate::rules::RuleSetsGetResponse,
    crate::rules::RuleSetsEditRequest => RuleSetsEdit => crate::rules::RuleSetsWriteResponse,
    crate::rules::RuleSetsSetEnabledRequest => RuleSetsSetEnabled => crate::rules::RuleSetsWriteResponse,
    crate::rules::RuleSetsDeleteRequest => RuleSetsDelete => crate::rules::RuleSetsWriteResponse,
    crate::categories::CategoriesListRequest => CategoriesList => crate::categories::CategoriesListResponse,
    crate::categories::CategoriesCreateRequest => CategoriesCreate => crate::categories::CategoryResponse,
    crate::categories::CategoriesUpdateRequest => CategoriesUpdate => crate::categories::CategoryResponse,
    crate::categories::CategoriesReorderRequest => CategoriesReorder => AcceptedBody,
    crate::categories::CategoriesArchiveRequest => CategoriesArchive => crate::categories::CategoryResponse,
    Hello => Hello => HelloResponse,
    CoreStatusRequest => CoreStatus => CoreStatusResponse,
    UiOpenRequest => UiOpen => AcceptedBody,
    UiFirstFrameRequest => UiFirstFrame => AcceptedBody,
    UiHiddenRequest => UiHidden => AcceptedBody,
    Subscribe => Subscribe => SubscribeResponse,
    Unsubscribe => Unsubscribe => SubscribeResponse,
    crate::annotations::QueryAnnotationsRequest => QueryAnnotations => crate::annotations::QueryAnnotationsResponse,
    QueryFactsRequest => QueryFacts => QueryFactsResponse,
    QueryDayRequest => QueryDay => QueryDayResponse,
    QueryRangeRequest => QueryRange => QueryRangeResponse,
    QueryUnclassifiedRequest => QueryUnclassified => QueryUnclassifiedResponse,
    QuerySegmentDetailRequest => QuerySegmentDetail => QuerySegmentDetailResponse,
    QueryEntityDetailRequest => QueryEntityDetail => QueryEntityDetailResponse,
    QueryTimelineRequest => QueryTimeline => QueryTimelineResponse,
    QueryPendingAwayRequest => QueryPendingAway => QueryPendingAwayResponse,
    SettingsGetRequest => SettingsGet => SettingsResponse,
    SettingsSetRequest => SettingsSet => SettingsResponse,
    TrackingPauseRequest => TrackingPause => TimedPolicyResponse,
    TrackingResumeRequest => TrackingResume => TimedPolicyResponse,
    TrackingKeepAliveRequest => TrackingKeepAlive => TimedPolicyResponse,
    PrivacyModeSetRequest => PrivacyModeSet => TimedPolicyResponse,
    AnnotationsCreateRequest => AnnotationsCreate => AnnotationsResponse,
    AnnotationsUpdateRequest => AnnotationsUpdate => AnnotationsResponse,
    AnnotationsDeleteRequest => AnnotationsDelete => AcceptedBody,
    crate::data::DataInfoRequest => DataInfo => crate::data::DataInfoResponse,
    crate::data::DataBackupRequest => DataBackup => crate::data::BackupEntry,
    crate::data::DataCompactRequest => DataCompact => crate::data::DataCompactResponse,
    crate::data::DataDeleteSubjectRequest => DataDeleteSubject => crate::data::DataDeleteRangeResponse,
    crate::data::DataDeleteRangeRequest => DataDeleteRange => crate::data::DataDeleteRangeResponse,
    crate::browser::BrowserStateRequest => BrowserState => AcceptedBody,
    crate::browser_hosts::BrowserHostsStatusRequest => BrowserHostsStatus => crate::browser_hosts::BrowserHostsStatusResponse,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{DetailEntity, QueryVersions};

    #[test]
    fn detail_requests_bind_operations_and_round_trip_typed_responses() {
        let segment = QuerySegmentDetailRequest {
            start_utc_ms: 100,
            end_utc_ms: 200,
            app: None,
            window_instance: None,
        };
        assert_eq!(QuerySegmentDetailRequest::OP, Op::QuerySegmentDetail);
        assert_eq!(
            serde_json::from_value::<QuerySegmentDetailRequest>(
                segment.body().expect("segment request JSON")
            )
            .expect("typed segment request"),
            segment
        );
        let response = QuerySegmentDetailResponse {
            evidence: Vec::new(),
            reference_range: None,
            intervals: Vec::new(),
            versions: QueryVersions("segment".into()),
            truncated: false,
        };
        assert_eq!(
            QuerySegmentDetailRequest::response(
                serde_json::to_value(&response).expect("segment response JSON")
            )
            .expect("typed segment response"),
            response
        );
        let entity = QueryEntityDetailRequest {
            reference_range: None,
            entity: DetailEntity::App {
                id: crate::query::ApplicationId(3),
            },
            local_date: "2026-11-21".parse().expect("date"),
        };
        assert_eq!(QueryEntityDetailRequest::OP, Op::QueryEntityDetail);
        assert_eq!(
            serde_json::from_value::<QueryEntityDetailRequest>(
                entity.body().expect("entity request JSON")
            )
            .expect("typed entity request"),
            entity
        );
        let response = QueryEntityDetailResponse {
            extraction: Vec::new(),
            daily: (0..crate::query::ENTITY_DETAIL_DAYS)
                .map(|index| crate::query::EntityDailyDuration {
                    local_date: entity
                        .local_date
                        .checked_sub(
                            jiff::Span::new().days(
                                i64::try_from(crate::query::ENTITY_DETAIL_DAYS - index - 1)
                                    .expect("seven day offset"),
                            ),
                        )
                        .expect("daily date"),
                    active_ms: 0,
                })
                .collect(),
            titles: Vec::new(),
            rules: Vec::new(),
            versions: QueryVersions("entity".into()),
            truncated: false,
        };
        assert_eq!(
            QueryEntityDetailRequest::response(
                serde_json::to_value(&response).expect("entity response JSON")
            )
            .expect("typed entity response"),
            response
        );
    }
    struct AdditiveFields;
    impl AdditiveFields {
        fn insert(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(fields) => {
                    for child in fields.values_mut() {
                        Self::insert(child);
                    }
                    fields.insert(
                        "future_field".into(),
                        serde_json::json!({"nested":[1,true,null]}),
                    );
                }
                serde_json::Value::Array(items) => {
                    for child in items {
                        Self::insert(child);
                    }
                }
                _ => {}
            }
        }
        fn response<R: CoreRequest>(fixture: &str) {
            let mut wire = serde_json::from_str(fixture).expect("fixture JSON");
            Self::insert(&mut wire);
            assert!(R::response(wire).is_ok(), "additive fields for {:?}", R::OP);
        }
    }
    #[test]
    fn typed_responses_accept_additive_fields_at_every_nested_object() {
        AdditiveFields::response::<crate::annotations::QueryAnnotationsRequest>(include_str!(
            "../tests/fixtures/annotations-normal.json"
        ));
        let mut categories: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/categories.json"))
                .expect("categories");
        AdditiveFields::insert(&mut categories);
        assert!(
            crate::categories::CategoriesListRequest::response(categories["list_response"].clone())
                .is_ok()
        );
        assert!(
            crate::categories::CategoriesCreateRequest::response(
                categories["entity_response"].clone()
            )
            .is_ok()
        );
        AdditiveFields::response::<QueryDayRequest>(include_str!(
            "../tests/fixtures/document-day.json"
        ));
        AdditiveFields::response::<QueryTimelineRequest>(include_str!(
            "../tests/fixtures/timeline-annotations.json"
        ));
        AdditiveFields::response::<QueryRangeRequest>(include_str!(
            "../tests/fixtures/range-first.json"
        ));
        AdditiveFields::response::<QueryEntityDetailRequest>(include_str!(
            "../tests/fixtures/document-entity.json"
        ));
        AdditiveFields::response::<QueryPendingAwayRequest>(include_str!(
            "../tests/fixtures/pending-away.json"
        ));
        AdditiveFields::response::<QueryUnclassifiedRequest>(include_str!(
            "../tests/fixtures/unclassified-document.json"
        ));
        AdditiveFields::response::<SettingsGetRequest>(include_str!(
            "../tests/fixtures/settings.json"
        ));
        AdditiveFields::response::<SettingsSetRequest>(include_str!(
            "../tests/fixtures/settings.json"
        ));
        let mut data: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/data.json")).expect("data");
        AdditiveFields::insert(&mut data);
        assert!(crate::data::DataInfoRequest::response(data["info_response"].clone()).is_ok());
        assert!(crate::data::DataBackupRequest::response(data["backup_response"].clone()).is_ok());
        assert!(
            crate::data::DataCompactRequest::response(data["compact_response"].clone()).is_ok()
        );
        assert!(
            crate::data::DataDeleteRangeRequest::response(data["delete_range_response"].clone())
                .is_ok()
        );
        let mut browser_hosts: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/browser_hosts.json"))
                .expect("browser_hosts");
        AdditiveFields::insert(&mut browser_hosts);
        assert!(
            crate::browser_hosts::BrowserHostsStatusRequest::response(
                browser_hosts["status_response"].clone()
            )
            .is_ok()
        );
    }
}
