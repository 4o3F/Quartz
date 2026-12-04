use quartz_schema::annotations::AnnotationId;
use quartz_schema::query::{
    Activity, ApplicationId, ApplicationRank, ApplicationRef, Category, CategoryDuration,
    CategoryId, CategoryRef, CategorySource, CategoryUuid, ClockSegmentId, DayMetrics,
    DetailEntity, DocumentRef, ExtractionStatus, HourStack, PendingAway, QueryDayResponse,
    QueryEntityDetailRequest, QueryEntityDetailResponse, QueryFactsRequest, QueryFactsResponse,
    QueryPendingAwayResponse, QueryRangeRequest, QueryRangeResponse, QueryTimelineResponse,
    QueryUnclassifiedRequest, QueryUnclassifiedResponse, QueryVersions, RangeBucket,
    RangeDimension, RangeEntity, ReferenceRange, TimelineSegment, TitleExtraction,
    UnclassifiedGroupBy, UnclassifiedItem, WebsiteRank, WindowInstanceRef, WorkEntity,
};
use quartz_schema::{BuiltinCategory, CategoryTendency};

#[test]
fn website_work_entity_debug_redacts_domains_in_unclassified_responses() {
    let domain = "private.example";
    let entity = WorkEntity::Website {
        domain: domain.into(),
    };
    assert_eq!(format!("{entity:?}"), "Website { domain: \"[redacted]\" }");
    let response = QueryUnclassifiedResponse {
        time_zone: "UTC".into(),
        day_start_offset_min: 0,
        reference_range: None,
        items: vec![UnclassifiedItem {
            entity,
            active_ms: 123,
            sample_ranges: Vec::new(),
        }],
        versions: QueryVersions("test".into()),
        truncated: false,
    };
    for debug in [format!("{response:?}"), format!("{response:#?}")] {
        assert!(!debug.contains(domain));
        assert!(debug.contains("[redacted]"));
        assert!(debug.contains("active_ms: 123"));
        assert!(debug.contains("UTC"));
    }
    let app = WorkEntity::App {
        id: ApplicationId(7),
        exe_name: Some("editor.exe".into()),
        display_name: "Editor".into(),
    };
    assert_eq!(
        format!("{app:?}"),
        "App { id: ApplicationId(7), exe_name: Some(\"editor.exe\"), display_name: \"Editor\" }"
    );
}

#[test]
fn facts_request_response_and_after_cursor_preserve_raw_wire_fields() {
    let request: QueryFactsRequest =
        serde_json::from_value(serde_json::json!({"local_date":"2025-01-02"}))
            .expect("facts request");
    assert!(request.after.is_none());
    assert!(request.limit.is_none());
    let after = quartz_schema::facts::FactsCursor {
        start_utc_ms: 0,
        kind: quartz_schema::facts::FactKind::Run,
        id: quartz_schema::facts::FactRowId(1),
    };
    let after_json = serde_json::json!({"start_utc_ms":0,"kind":"run","id":1});
    assert_eq!(
        serde_json::to_value(after).expect("cursor JSON"),
        after_json
    );
    assert_eq!(
        serde_json::from_value::<quartz_schema::facts::FactsCursor>(after_json)
            .expect("cursor round trip"),
        after
    );
    let body = serde_json::json!({
        "facts":[{"kind":"run","id":1,"run_id":1,"segment_id":null,
        "start_utc_ms":0,"end_utc_ms":null,"confirmed_utc_ms":1000,
        "start_mono_ms":null,"end_mono_ms":null,"confirmed_mono_ms":null,
        "duration_ms":1000,"end_reason":null,"device_id":"test-device",
        "win_session_id":1,"app_version":"test"}],
        "next_after":after
    });
    let page: QueryFactsResponse =
        serde_json::from_value(body.clone()).expect("typed facts response");
    assert_eq!(serde_json::to_value(page).expect("facts round trip"), body);
}
#[test]
fn unclassified_wire_snapshots_preserve_groups_samples_and_ranges() {
    let request_wire: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/unclassified-request.json"))
            .expect("request snapshot");
    let request: QueryUnclassifiedRequest =
        serde_json::from_value(request_wire.clone()).expect("request");
    assert_eq!(
        serde_json::to_value(&request).expect("request wire"),
        request_wire
    );
    assert_eq!(
        <QueryUnclassifiedRequest as quartz_protocol::client_request::CoreRequest>::OP,
        quartz_protocol::Op::QueryUnclassified
    );
    for (group_by, name) in [
        (UnclassifiedGroupBy::App, "app"),
        (UnclassifiedGroupBy::Document, "document"),
        (UnclassifiedGroupBy::Website, "website"),
    ] {
        let mut request = request.clone();
        request.group_by = group_by;
        let encoded = serde_json::to_value(&request).expect("group request");
        assert_eq!(encoded["group_by"], name);
        assert_eq!(
            serde_json::from_value::<QueryUnclassifiedRequest>(encoded).expect("decode group"),
            request
        );
    }
    for fixture in [
        include_str!("fixtures/unclassified-app.json"),
        include_str!("fixtures/unclassified-document.json"),
        include_str!("fixtures/unclassified-website.json"),
    ] {
        let wire: serde_json::Value = serde_json::from_str(fixture).expect("response snapshot");
        let response: QueryUnclassifiedResponse =
            serde_json::from_value(wire.clone()).expect("response");
        assert_eq!(
            serde_json::to_value(&response).expect("response wire"),
            wire
        );
        assert!(!response.truncated);
    }
}
#[test]
fn range_wire_snapshots_preserve_entities_and_dimensions() {
    let wire: serde_json::Value = serde_json::from_str(include_str!("fixtures/range-request.json"))
        .expect("request snapshot");
    let request: QueryRangeRequest = serde_json::from_value(wire.clone()).expect("typed range");
    assert_eq!(serde_json::to_value(&request).expect("encode"), wire);
    assert_eq!(request.bucket, RangeBucket::Week);
    assert_eq!(
        request.dimensions,
        [
            RangeDimension::Document,
            RangeDimension::Category,
            RangeDimension::App
        ]
    );
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/range-first.json")).expect("snapshot");
    let response: QueryRangeResponse = serde_json::from_value(expected.clone()).expect("response");
    assert_eq!(serde_json::to_value(&response).expect("encode"), expected);
    assert_eq!(
        response
            .buckets
            .first()
            .expect("snapshot contains buckets")
            .active_ms,
        1000
    );
    assert!(matches!(
        response
            .buckets
            .first()
            .expect("snapshot contains buckets")
            .groups
            .first()
            .expect("snapshot contains groups")
            .entity,
        RangeEntity::Work(WorkEntity::Document { .. })
    ));
    assert_eq!(
        <QueryRangeRequest as quartz_protocol::client_request::CoreRequest>::OP,
        quartz_protocol::Op::QueryRange
    );
}
fn golden_category() -> CategoryRef {
    CategoryRef::Classified {
        category: Category {
            id: CategoryId(7),
            uuid: CategoryUuid("71f5a800-423a-4000-8000-000000000001".into()),
            builtin_key: Some(BuiltinCategory::Development),
            name: None,
            color: "cat.8".parse().expect("valid category color"),
            tendency: CategoryTendency::Focus,
        }
        .into(),
    }
}
fn golden_app() -> ApplicationRef {
    ApplicationRef {
        id: ApplicationId(3),
        exe_name: Some("code.exe".into()),
        display_name: "Code".into(),
        aumid: None,
    }
}
#[test]
fn day_response_matches_golden_json() {
    let response = QueryDayResponse {
        reference_range: None,
        documents: Vec::new(),
        metrics: DayMetrics {
            active_ms: 1000,
            focus_ratio: 1.0,
            distract_ratio: 0.0,
            unclassified_ms: 0,
            longest_focus_ms: 1000,
            switches_per_hour: 0.0,
        },
        hours: vec![HourStack {
            start_utc_ms: 0,
            end_utc_ms: 3600000,
            local_start: "1970-01-01T00:00:00+00:00[UTC]".into(),
            categories: vec![CategoryDuration {
                category: golden_category(),
                duration_ms: 1000,
            }],
        }],
        applications: vec![ApplicationRank {
            app: golden_app(),
            active_ms: 1000,
        }],
        websites: Vec::new(),
        versions: QueryVersions("version-token".into()),
        truncated: false,
    };
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/day.json")).expect("day golden JSON");
    assert_eq!(serde_json::to_value(&response).expect("day JSON"), expected);
    assert_eq!(
        serde_json::from_value::<QueryDayResponse>(expected).expect("day response"),
        response
    );
}
#[test]
fn timeline_response_matches_golden_json() {
    let response = QueryTimelineResponse {
        reference_range: Some(ReferenceRange {
            start_utc_ms: 0,
            end_utc_ms: 2000,
        }),
        segments: vec![
            TimelineSegment {
                domain: None,
                extraction: Some(TitleExtraction {
                    document: Some("document".into()),
                    dirty: Some(false),
                    normalized_title: Some("document".into()),
                    status: Some(ExtractionStatus::Fallback),
                    ..Default::default()
                }),
                document_ref: Some(DocumentRef::from_encoded("doc:opaque".into())),
                start_utc_ms: 0,
                end_utc_ms: 1000,
                duration_ms: 1000,
                clock_segment_id: Some(ClockSegmentId(2)),
                activity: Activity::Active,
                category: golden_category(),
                category_source: CategorySource::Rule {
                    rule: "builtin.classification/vscode@2"
                        .parse()
                        .expect("rule revision"),
                },
                app: Some(golden_app()),
                window_instance: Some(WindowInstanceRef::from_stored_id(
                    quartz_schema::facts::WindowInstanceId(5),
                )),
                title: Some("document".into()),
            },
            TimelineSegment {
                domain: None,
                extraction: Some(TitleExtraction::default()),
                document_ref: None,
                start_utc_ms: 1000,
                end_utc_ms: 2000,
                duration_ms: 1000,
                clock_segment_id: Some(ClockSegmentId(2)),
                activity: Activity::Excluded,
                category: CategoryRef::Unclassified,
                category_source: CategorySource::Unclassified,
                app: None,
                window_instance: None,
                title: None,
            },
        ],
        versions: QueryVersions("version-token".into()),
        truncated: false,
    };
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/timeline.json")).expect("timeline golden JSON");
    assert_eq!(
        serde_json::to_value(&response).expect("timeline JSON"),
        expected
    );
    assert_eq!(
        serde_json::from_value::<QueryTimelineResponse>(expected).expect("timeline response"),
        response
    );
}
#[test]
fn annotated_timeline_and_pending_away_match_new_golden_json() {
    let id = |number: u32| {
        AnnotationId(
            format!("abcdef00-0000-4000-8000-{number:012x}")
                .parse()
                .expect("UUID"),
        )
    };
    let response = QueryTimelineResponse {
        reference_range: None,
        segments: vec![
            TimelineSegment {
                domain: None,
                extraction: None,
                document_ref: None,
                start_utc_ms: 0,
                end_utc_ms: 1000,
                duration_ms: 1000,
                clock_segment_id: Some(ClockSegmentId(2)),
                activity: Activity::ActiveOverride { annotation: id(1) },
                category: CategoryRef::Unclassified,
                category_source: CategorySource::Annotation { annotation: id(1) },
                app: None,
                window_instance: None,
                title: None,
            },
            TimelineSegment {
                domain: None,
                extraction: None,
                document_ref: None,
                start_utc_ms: 1000,
                end_utc_ms: 2000,
                duration_ms: 1000,
                clock_segment_id: None,
                activity: Activity::OfflineActivity { annotation: id(2) },
                category: CategoryRef::Unclassified,
                category_source: CategorySource::Annotation { annotation: id(2) },
                app: None,
                window_instance: None,
                title: None,
            },
        ],
        versions: QueryVersions("version-token".into()),
        truncated: false,
    };
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/timeline-annotations.json"))
            .expect("annotated golden");
    assert_eq!(serde_json::to_value(&response).expect("encode"), expected);
    assert_eq!(
        serde_json::from_value::<QueryTimelineResponse>(expected).expect("decode"),
        response
    );
    let response = QueryPendingAwayResponse {
        ranges: vec![PendingAway {
            start_utc_ms: 0,
            end_utc_ms: 1_200_000,
            duration_ms: 1_200_000,
        }],
        versions: QueryVersions("version-token".into()),
        truncated: false,
    };
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/pending-away.json")).expect("pending golden");
    assert_eq!(serde_json::to_value(&response).expect("encode"), expected);
    assert_eq!(
        serde_json::from_value::<QueryPendingAwayResponse>(expected).expect("decode"),
        response
    );
}
#[test]
fn document_wire_snapshots_preserve_identity_range_and_provenance() {
    let wire: serde_json::Value = serde_json::from_str(include_str!("fixtures/document-day.json"))
        .expect("document day snapshot");
    let day: QueryDayResponse = serde_json::from_value(wire.clone()).expect("document ranking");
    assert_eq!(
        day.documents
            .first()
            .expect("snapshot contains documents")
            .app,
        ApplicationId(3)
    );
    assert_eq!(
        day.documents
            .first()
            .expect("snapshot contains documents")
            .project
            .as_deref(),
        Some("Quartz")
    );
    assert_eq!(serde_json::to_value(day).expect("day wire"), wire);
    let wire: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/document-entity-request.json"))
            .expect("document request snapshot");
    let request: QueryEntityDetailRequest =
        serde_json::from_value(wire.clone()).expect("document request");
    assert!(matches!(request.entity, DetailEntity::Document { .. }));
    assert_eq!(serde_json::to_value(&request).expect("request wire"), wire);
    let wire: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/document-entity.json"))
            .expect("document detail snapshot");
    let detail: QueryEntityDetailResponse =
        serde_json::from_value(wire.clone()).expect("document detail");
    assert!(!detail.extraction.is_empty());
    assert_eq!(serde_json::to_value(detail).expect("detail wire"), wire);
}
#[test]
fn reference_range_is_strict_in_requests_and_extensible_in_responses() {
    let range = serde_json::json!({"start_utc_ms":0,"end_utc_ms":1,"extra":true});
    assert!(serde_json::from_value::<ReferenceRange>(range.clone()).is_ok());
    assert!(serde_json::from_value::<QueryEntityDetailRequest>(serde_json::json!({
            "entity":{"kind":"document","document_ref":"opaque"},"local_date":"2025-01-02","reference_range":range
        })).is_err());
}
#[test]
fn day_response_websites_round_trip_and_legacy_payload_without_websites_parses() {
    let mut wire: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/day.json")).expect("day golden JSON");
    let object = wire.as_object_mut().expect("day JSON object");
    object.remove("websites");
    let legacy: QueryDayResponse =
        serde_json::from_value(wire.clone()).expect("legacy day payload without websites");
    assert!(legacy.websites.is_empty());

    let populated = QueryDayResponse {
        websites: vec![
            WebsiteRank {
                domain: "github.com".into(),
                active_ms: 900,
            },
            WebsiteRank {
                domain: quartz_schema::browser::INTERNAL_BROWSER_DOMAIN.into(),
                active_ms: 400,
            },
            WebsiteRank {
                domain: quartz_schema::browser::LOCAL_FILE_BROWSER_DOMAIN.into(),
                active_ms: 100,
            },
        ],
        ..legacy
    };
    let encoded = serde_json::to_value(&populated).expect("encode websites");
    let decoded: QueryDayResponse = serde_json::from_value(encoded).expect("decode websites");
    assert_eq!(decoded, populated);
    let debug = format!(
        "{:?}",
        populated
            .websites
            .first()
            .expect("snapshot contains websites")
    );
    assert!(
        !debug.contains("github.com"),
        "debug output must redact domains"
    );
}
