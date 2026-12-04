//! Request types bind each operation to its response schema.

use crate::{Hello, Op};
use quartz_schema::{
    HelloResponse,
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
    const INVALIDATES_DAY: bool = false;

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
    ($($request:ty => $op:ident => $response:ty $(; invalidates_day = $invalidates_day:expr)?),* $(,)?) => {$ (
        impl CoreRequest for $request {
            type Response = $response;
            const OP: Op = Op::$op;
            $(const INVALIDATES_DAY: bool = $invalidates_day;)?
        }
    )*};
}
requests! {
    quartz_schema::app_icon::AppIconRequest => AppIcon => quartz_schema::app_icon::AppIconResponse,
    quartz_schema::rules::RulesPreviewRequest => RulesPreview => quartz_schema::rules::RulesPreviewResponse,
    quartz_schema::rules::RulesTextValidateRequest => RulesTextValidate => quartz_schema::rules::RulesTextValidateResponse,
    quartz_schema::rules::RulesTextExportRequest => RulesTextExport => quartz_schema::rules::RulesTextExportResponse,
    quartz_schema::rules::RulesTextImportRequest => RulesTextImport => quartz_schema::rules::RuleSetsWriteResponse; invalidates_day = true,
    quartz_schema::rules::RuleSetsTreeRequest => RuleSetsTree => quartz_schema::rules::RuleSetsTreeResponse,
    quartz_schema::rules::RuleSetsGetRequest => RuleSetsGet => quartz_schema::rules::RuleSetsGetResponse,
    quartz_schema::rules::RuleSetsEditRequest => RuleSetsEdit => quartz_schema::rules::RuleSetsWriteResponse; invalidates_day = true,
    quartz_schema::rules::RuleSetsSetEnabledRequest => RuleSetsSetEnabled => quartz_schema::rules::RuleSetsWriteResponse; invalidates_day = true,
    quartz_schema::rules::RuleSetsDeleteRequest => RuleSetsDelete => quartz_schema::rules::RuleSetsWriteResponse; invalidates_day = true,
    quartz_schema::categories::CategoriesListRequest => CategoriesList => quartz_schema::categories::CategoriesListResponse,
    quartz_schema::categories::CategoriesCreateRequest => CategoriesCreate => quartz_schema::categories::CategoryResponse; invalidates_day = true,
    quartz_schema::categories::CategoriesUpdateRequest => CategoriesUpdate => quartz_schema::categories::CategoryResponse; invalidates_day = true,
    quartz_schema::categories::CategoriesReorderRequest => CategoriesReorder => AcceptedBody; invalidates_day = true,
    quartz_schema::categories::CategoriesArchiveRequest => CategoriesArchive => quartz_schema::categories::CategoryResponse; invalidates_day = true,
    Hello => Hello => HelloResponse,
    CoreStatusRequest => CoreStatus => CoreStatusResponse,
    UiOpenRequest => UiOpen => AcceptedBody,
    UiFirstFrameRequest => UiFirstFrame => AcceptedBody,
    UiHiddenRequest => UiHidden => AcceptedBody,
    Subscribe => Subscribe => SubscribeResponse,
    Unsubscribe => Unsubscribe => SubscribeResponse,
    quartz_schema::annotations::QueryAnnotationsRequest => QueryAnnotations => quartz_schema::annotations::QueryAnnotationsResponse,
    QueryFactsRequest => QueryFacts => QueryFactsResponse,
    QueryDayRequest => QueryDay => QueryDayResponse,
    QueryRangeRequest => QueryRange => QueryRangeResponse,
    QueryUnclassifiedRequest => QueryUnclassified => QueryUnclassifiedResponse,
    QuerySegmentDetailRequest => QuerySegmentDetail => QuerySegmentDetailResponse,
    QueryEntityDetailRequest => QueryEntityDetail => QueryEntityDetailResponse,
    QueryTimelineRequest => QueryTimeline => QueryTimelineResponse,
    QueryPendingAwayRequest => QueryPendingAway => QueryPendingAwayResponse,
    SettingsGetRequest => SettingsGet => SettingsResponse,
    SettingsSetRequest => SettingsSet => SettingsResponse; invalidates_day = true,
    TrackingPauseRequest => TrackingPause => TimedPolicyResponse; invalidates_day = true,
    TrackingResumeRequest => TrackingResume => TimedPolicyResponse; invalidates_day = true,
    TrackingKeepAliveRequest => TrackingKeepAlive => TimedPolicyResponse; invalidates_day = true,
    PrivacyModeSetRequest => PrivacyModeSet => TimedPolicyResponse; invalidates_day = true,
    AnnotationsCreateRequest => AnnotationsCreate => AnnotationsResponse; invalidates_day = true,
    AnnotationsUpdateRequest => AnnotationsUpdate => AnnotationsResponse; invalidates_day = true,
    AnnotationsDeleteRequest => AnnotationsDelete => AcceptedBody; invalidates_day = true,
    quartz_schema::data::DataInfoRequest => DataInfo => quartz_schema::data::DataInfoResponse,
    quartz_schema::data::DataBackupRequest => DataBackup => quartz_schema::data::BackupEntry,
    quartz_schema::data::DataCompactRequest => DataCompact => quartz_schema::data::DataCompactResponse,
    quartz_schema::data::DataDeleteSubjectRequest => DataDeleteSubject => quartz_schema::data::DataDeleteRangeResponse; invalidates_day = true,
    quartz_schema::data::DataDeleteRangeRequest => DataDeleteRange => quartz_schema::data::DataDeleteRangeResponse; invalidates_day = true,
    quartz_schema::browser::BrowserStateRequest => BrowserState => AcceptedBody,
    quartz_schema::browser_hosts::BrowserHostsStatusRequest => BrowserHostsStatus => quartz_schema::browser_hosts::BrowserHostsStatusResponse,
    quartz_schema::selfreg::FocusChainsRequest => FocusChains => quartz_schema::selfreg::FocusChainsResponse,
    quartz_schema::selfreg::FocusGetRequest => FocusGet => quartz_schema::selfreg::FocusGetResponse,
    quartz_schema::selfreg::FocusHistoryRequest => FocusHistory => quartz_schema::selfreg::SelfregHistoryResponse,
    quartz_schema::selfreg::FocusSaveChainRequest => FocusSaveChain => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::FocusCreateRequest => FocusCreate => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::FocusUpdateRequest => FocusUpdate => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::FocusArchiveRequest => FocusArchive => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::FocusStartRequest => FocusStart => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::FocusReserveRequest => FocusReserve => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::FocusImmediateRequest => FocusImmediate => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::FocusCompleteRequest => FocusComplete => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::FocusAbandonRequest => FocusAbandon => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::FocusReportRequest => FocusReport => quartz_schema::selfreg::FocusReportResponse,
    quartz_schema::selfreg::FocusJudgeFailRequest => FocusJudgeFail => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::FocusPreviewAllowRequest => FocusPreviewAllow => quartz_schema::selfreg::FocusPreviewAllowResponse,
    quartz_schema::selfreg::FocusJudgeAllowRequest => FocusJudgeAllow => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::FocusEvidenceRequest => FocusEvidence => quartz_schema::selfreg::FocusEvidenceResponse,
    quartz_schema::selfreg::SelfregPageRequest => SelfregPage => quartz_schema::selfreg::SelfregPageResponse,
    quartz_schema::selfreg::PolicyLibraryRequest => PolicyLibrary => quartz_schema::selfreg::PolicyLibraryResponse,
    quartz_schema::selfreg::PolicyTreeRequest => PolicyTree => quartz_schema::selfreg::PolicyTreeResponse,
    quartz_schema::selfreg::PolicyHistoryRequest => PolicyHistory => quartz_schema::selfreg::SelfregHistoryResponse,
    quartz_schema::selfreg::PolicyReviewRequest => PolicyReview => quartz_schema::selfreg::PolicyReviewResponse,
    quartz_schema::selfreg::PolicyCreateRequest => PolicyCreate => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::PolicyUpdateRequest => PolicyUpdate => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::PolicyArchiveRequest => PolicyArchive => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::PolicyLightRequest => PolicyLight => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::PolicyPreviewExtinguishRequest => PolicyPreviewExtinguish => quartz_schema::selfreg::PolicyPreviewExtinguishResponse,
    quartz_schema::selfreg::PolicyExtinguishRequest => PolicyExtinguish => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::PolicyEvaluateRequest => PolicyEvaluate => quartz_schema::selfreg::PolicyEvaluateResponse,
    quartz_schema::selfreg::PolicySettleRequest => PolicySettle => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::PolicyStrengthenRequest => PolicyStrengthen => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::PolicyFreezeRequest => PolicyFreeze => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::PolicyUnfreezeRequest => PolicyUnfreeze => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::PolicyGroupCreateRequest => PolicyGroupCreate => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::PolicyGroupRelightMemberRequest => PolicyGroupRelightMember => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::SignalSourcesListRequest => SignalSourcesList => quartz_schema::selfreg::SignalSourcesListResponse,
    quartz_schema::selfreg::SignalSourcesCreateRequest => SignalSourcesCreate => quartz_schema::selfreg::SignalSourcesSecretResponse,
    quartz_schema::selfreg::SignalSourcesUpdateRequest => SignalSourcesUpdate => quartz_schema::selfreg::SignalSourcesUpdateResponse,
    quartz_schema::selfreg::SignalSourcesRotateRequest => SignalSourcesRotate => quartz_schema::selfreg::SignalSourcesSecretResponse,
    quartz_schema::selfreg::SignalSourcesDeleteRequest => SignalSourcesDelete => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::SignalStartRequest => SignalStart => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::SignalReserveRequest => SignalReserve => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::SignalImmediateRequest => SignalImmediate => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::SignalReportRequest => SignalReport => quartz_schema::selfreg::FocusReportResponse,
    quartz_schema::selfreg::SignalPolicyEvidenceRequest => SignalPolicyEvidence => quartz_schema::selfreg::SelfregReceipt,
    quartz_schema::selfreg::SignalHeartbeatRequest => SignalHeartbeat => quartz_schema::selfreg::SelfregReceipt,
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_schema::query::{DetailEntity, QueryVersions};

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
                id: quartz_schema::query::ApplicationId(3),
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
            daily: (0..quartz_schema::query::ENTITY_DETAIL_DAYS)
                .map(|index| quartz_schema::query::EntityDailyDuration {
                    local_date: entity
                        .local_date
                        .checked_sub(
                            jiff::Span::new().days(
                                i64::try_from(quartz_schema::query::ENTITY_DETAIL_DAYS - index - 1)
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
        AdditiveFields::response::<quartz_schema::annotations::QueryAnnotationsRequest>(
            include_str!("../tests/fixtures/annotations-normal.json"),
        );
        let mut categories: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/categories.json"))
                .expect("categories");
        AdditiveFields::insert(&mut categories);
        assert!(
            quartz_schema::categories::CategoriesListRequest::response(
                categories["list_response"].clone()
            )
            .is_ok()
        );
        assert!(
            quartz_schema::categories::CategoriesCreateRequest::response(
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
        assert!(
            quartz_schema::data::DataInfoRequest::response(data["info_response"].clone()).is_ok()
        );
        assert!(
            quartz_schema::data::DataBackupRequest::response(data["backup_response"].clone())
                .is_ok()
        );
        assert!(
            quartz_schema::data::DataCompactRequest::response(data["compact_response"].clone())
                .is_ok()
        );
        assert!(
            quartz_schema::data::DataDeleteRangeRequest::response(
                data["delete_range_response"].clone()
            )
            .is_ok()
        );
        let mut browser_hosts: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/browser_hosts.json"))
                .expect("browser_hosts");
        AdditiveFields::insert(&mut browser_hosts);
        assert!(
            quartz_schema::browser_hosts::BrowserHostsStatusRequest::response(
                browser_hosts["status_response"].clone()
            )
            .is_ok()
        );
    }
}
