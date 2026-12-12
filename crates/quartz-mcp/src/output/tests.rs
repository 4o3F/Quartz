use quartz_schema::query::{DocumentRef, QueryDayResponse, QueryTimelineResponse, ReferenceRange};

use super::{handles::HANDLE_CAPACITY, *};
use crate::tools;

fn day_fixture() -> QueryDayResponse {
    read(json!({
            "reference_range":{"start_utc_ms":-518400000, "end_utc_ms":86400000},
            "metrics":{"active_ms":123456, "focus_ratio":0.5, "distract_ratio":0.2, "unclassified_ms":60000, "longest_focus_ms":65432, "switches_per_hour":2.0},
            "applications":[{"app":{"id":1, "exe_name":"code.exe", "display_name":"Code", "aumid":null}, "active_ms":123456}],
            "documents":[{"document_ref":"SECRET_REFERENCE", "app":1, "document":"SECRET_DOCUMENT", "project":"SECRET_PROJECT", "profile":"SECRET_PROFILE", "active_ms":1000}],
            "websites":[{"domain":"SECRET_DOMAIN", "active_ms":1000}],
            "hours":[{"start_utc_ms":0, "end_utc_ms":3600000, "local_start":"00:00", "categories":[{"category":{"kind":"classified", "id":1, "uuid":"11111111-1111-4111-8111-111111111111", "builtin_key":null, "name":"SECRET_CATEGORY", "color":"neutral", "tendency":"neutral"}, "duration_ms":123456}]}],
            "versions":"v",
            "truncated":false,
        }))
        .expect("day fixture")
}

#[test]
fn aggregate_output_has_no_titles_domains_or_document_refs() {
    let mut handles = Handles::default();
    let call = tools::parse(
        "day_summary",
        json!({
            "date":"2026-01-01",
            "include_hours":true,
        }),
    )
    .expect("args");
    let result = project(&call, json!(day_fixture()), McpPrivacy::Aggregate)
        .expect("projection")
        .finish(McpPrivacy::Aggregate, 24576, &mut handles)
        .expect("budget");
    let encoded = serde_json::to_string(&result).expect("json");
    for marker in [
        "SECRET_REFERENCE",
        "SECRET_DOCUMENT",
        "SECRET_PROJECT",
        "SECRET_PROFILE",
        "SECRET_DOMAIN",
        "SECRET_CATEGORY",
        "document_ref",
    ] {
        assert!(!encoded.contains(marker), "{marker}");
    }
    let call = tools::parse(
        "timeline",
        json!({
            "start_utc_ms":0,
            "end_utc_ms":1000,
        }),
    )
    .expect("timeline");
    let r: QueryTimelineResponse = read(json!({
            "segments":[{"start_utc_ms":0, "end_utc_ms":1000, "duration_ms":1000, "clock_segment_id":null, "activity":{"kind":"active"}, "category":{"kind":"unclassified"}, "category_source":{"kind":"unclassified"}, "title":"SECRET_TITLE", "domain":"SECRET_DOMAIN", "document_ref":"SECRET_REFERENCE", "extraction":{"document":"SECRET_DOCUMENT", "project":"SECRET_PROJECT", "profile":"SECRET_PROFILE"}}],
            "versions":"v",
        }))
        .expect("timeline fixture");
    let result = project(&call, json!(r), McpPrivacy::Aggregate)
        .expect("projection")
        .finish(McpPrivacy::Aggregate, 24576, &mut handles)
        .expect("budget");
    let encoded = serde_json::to_string(&result).expect("json");
    assert!(!encoded.contains("SECRET_"));
    assert!(!encoded.contains("document_ref"));
    assert!(handles.documents.is_empty());
}

#[test]
fn aggregate_rule_policy_and_history_projections_exclude_free_text() {
    let id = "11111111-1111-4111-8111-111111111111";
    let policy = json!({
        "definition":{"version":1, "id":id, "name":"SECRET_NAME", "description":"SECRET_DESCRIPTION", "kind":"passive", "evaluation":{"kind":"automatic", "check":{"full_name":"SECRET_CHECK", "version":1}}, "strengthenable":"SECRET_STRENGTH"},
        "configuration_version":1,
        "generation":1,
        "parent":null,
        "lit":true,
        "archived":false,
        "internalized_days":2,
    });
    let day = json!({
        "date":"2026-01-01",
        "start_utc_ms":0,
        "end_utc_ms":86400000,
    });
    let cases = [
        (
            "list_policies",
            json!({}),
            json!({
                "policies":[policy],
                "next":null,
                "version":1,
            }),
        ),
        (
            "list_rule_sets",
            json!({"kind":"classification"}),
            json!({
                "kind":"classification",
                "effective_version":"SECRET_VERSION",
                "nodes":[{"key":"SECRET_KEY", "name":"SECRET_NAME", "parent":null, "version":1, "enabled":true, "sibling_order":0, "source":"user", "counts":{"added":1, "overridden":0, "disabled":0}, "warnings":[]}],
                "versions":"v",
                "truncated":false,
            }),
        ),
        (
            "get_rule_set",
            json!({"key":"user.rules"}),
            json!({
                "key":"SECRET_KEY",
                "name":"SECRET_NAME",
                "version":1,
                "parent_version":null,
                "entries":[{"entry_kind":"rule", "state":"effective", "provenance":[], "content":{"id":"SECRET_ID", "label":"SECRET_LABEL", "reason":"SECRET_REASON", "when":[{"field":"title.raw", "op":"contains", "value":"SECRET_CONDITION", "case_sensitive":false, "negate":false}]}}],
                "versions":"v",
                "truncated":false,
            }),
        ),
        (
            "selfreg_history",
            json!({"kind":"policy"}),
            json!({
                "events":[{"payload":{"version":1, "data":{"event":{"kind":"policy_settled", "result":"unknown", "explanation":"SECRET_EXPLANATION", "reason":"SECRET_REASON", "document_ref":"SECRET_REFERENCE"}}}, "id":1, "object":id, "kind":"SECRET_EVENT_KIND", "at":1000, "logical_day":day, "configuration_version":1, "generation":1, "source":{"kind":"user"}, "evidence":{"kind":"none"}}],
                "next":null,
                "version":1,
                "history_complete":true,
            }),
        ),
    ];
    for (name, args, fixture) in cases {
        let call = tools::parse(name, args).expect("args");
        let result = project(&call, fixture, McpPrivacy::Aggregate)
            .expect("schema projection")
            .finish(McpPrivacy::Aggregate, 24576, &mut Handles::default())
            .expect("budget");
        let encoded = serde_json::to_string(&result).expect("json");
        assert!(!encoded.contains("SECRET_"), "{name}");
        assert!(!encoded.contains("document_ref"), "{name}");
    }
}

#[test]
fn aggregate_validation_redacts_unknown_field_names() {
    let private = "https://private.example/path";
    let call = tools::parse(
        "validate_rules",
        json!({
            "key":"user.rules",
            "text":r#"format = "quartz-rules/1"
"https://private.example/path" = true
[set]
key = "user.rules"
kind = "classification"
name = "Test"
"#,
        }),
    )
    .expect("args");
    let result = project(
        &call,
        json!({
            "valid":false,
            "diagnostics":[{"code":"key","path":private,
                "params":{"unknown":private},"location":{"line":2,"column":1}}],
            "truncated":false,
        }),
        McpPrivacy::Aggregate,
    )
    .expect("projection")
    .finish(McpPrivacy::Aggregate, 24576, &mut Handles::default())
    .expect("budget");
    assert!(
        !serde_json::to_string(&result)
            .expect("json")
            .contains(private)
    );
    let body = result.structured_content.expect("structured");
    assert_eq!(
        body["items"][0],
        json!({"code":"key","path":"<field>","line":2,"column":1})
    );
    assert_eq!(
        diagnostic_path("rule[2].when[1].value"),
        "rule[2].when[1].value"
    );
    assert_eq!(
        diagnostic_path("rule[2].https://private.example/path"),
        "rule[2].<field>"
    );
    assert_eq!(diagnostic_path("rule[private]"), "rule<field>");
}

fn unclassified_documents(count: usize, name_size: usize) -> Value {
    json!({
        "time_zone":"UTC",
        "day_start_offset_min":0,
        "reference_range":{"start_utc_ms":0,"end_utc_ms":604_800_000},
        "items":(0..count).map(|i| json!({
            "entity":{"kind":"document","document_ref":format!("private-{i}"),
                "app":1,"document":"x".repeat(name_size),"project":null,"profile":null},
            "active_ms":(count-i)*1000,"sample_ranges":[],
        })).collect::<Vec<_>>(),
        "versions":"test",
    })
}

#[test]
fn only_complete_core_pages_report_totals_before_mcp_limits() {
    let groups = tools::parse(
        "unclassified",
        json!({"start_date":"2026-01-01","end_date":"2026-01-08","group_by":"document","top_n":1}),
    )
    .expect("groups");
    let timeline =
        tools::parse("timeline", json!({"start_utc_ms":0,"end_utc_ms":120000})).expect("timeline");
    for truncated in [false, true] {
        let mut rows = unclassified_documents(2, 1);
        rows["truncated"] = json!(truncated);
        let segments = json!({"versions":"v","truncated":truncated,"segments":[{
            "start_utc_ms":0,"end_utc_ms":60000,"duration_ms":60000,
            "activity":{"kind":"active"},"category":{"kind":"unclassified"},
            "category_source":{"kind":"unclassified"}
        }]});
        for (call, data, label, expected) in [
            (&groups, rows, "unclassified_minutes", 0.05),
            (&timeline, segments, "duration_minutes", 1.0),
        ] {
            let p = project(call, data, McpPrivacy::Detailed).expect("projection");
            assert_eq!(
                p.truncated,
                truncated || call.op == quartz_protocol::Op::QueryUnclassified
            );
            assert_eq!(p.summary["core_truncated"], truncated);
            let (present, absent) = if truncated {
                ("partial", "total")
            } else {
                ("total", "partial")
            };
            assert_eq!(p.summary[format!("{present}_{label}")], expected);
            assert!(p.summary.get(format!("{absent}_{label}")).is_none());
        }
    }
}

#[test]
fn top_twenty_of_two_hundred_document_handles_all_resolve() {
    let call = tools::parse(
        "unclassified",
        json!({
            "start_date":"1970-01-01","end_date":"1970-01-08","group_by":"document","top_n":20,
        }),
    )
    .expect("args");
    let mut handles = Handles::default();
    let projection =
        project(&call, unclassified_documents(200, 10), McpPrivacy::Detailed).expect("projection");
    assert!(handles.documents.is_empty());
    let body = projection
        .finish(McpPrivacy::Detailed, 24576, &mut handles)
        .expect("budget")
        .structured_content
        .expect("structured");
    let rows = body["items"].as_array().expect("items");
    assert_eq!(rows.len(), 20);
    assert_eq!(handles.next, 20);
    for (i, row) in rows.iter().enumerate() {
        let id = row["entity"]["document_id"].as_str().expect("handle");
        assert_eq!(
            json!(handles.resolve(id).expect("resolve").0.as_str()),
            json!(format!("private-{i}"))
        );
    }
}

#[test]
fn byte_budget_issues_only_retained_document_handles() {
    let call = tools::parse(
        "unclassified",
        json!({
            "start_date":"1970-01-01","end_date":"1970-01-08","group_by":"document","top_n":20,
        }),
    )
    .expect("args");
    let mut handles = Handles::default();
    let result = project(
        &call,
        unclassified_documents(200, 500),
        McpPrivacy::Detailed,
    )
    .expect("projection")
    .finish(McpPrivacy::Detailed, 4096, &mut handles)
    .expect("budget");
    assert!(serde_json::to_vec(&result).expect("encoded").len() <= 4096);
    let body = result.structured_content.expect("structured");
    let rows = body["items"].as_array().expect("items");
    assert!(!rows.is_empty() && rows.len() < 20);
    assert_eq!(handles.documents.len(), rows.len());
    for row in rows {
        assert!(
            handles
                .resolve(row["entity"]["document_id"].as_str().expect("handle"))
                .is_ok()
        );
    }
}

#[test]
fn response_handle_capacity_preserves_reused_and_new_handles() {
    let mut handles = Handles::default();
    let range = Some(ReferenceRange {
        start_utc_ms: 0,
        end_utc_ms: 604_800_000,
    });
    let reference = DocumentRef::from_encoded("private-0".into());
    let first = handles.insert(&reference, range).expect("first");
    for i in 1..HANDLE_CAPACITY {
        handles
            .insert(&DocumentRef::from_encoded(format!("old-{i}")), range)
            .expect("old");
    }
    let mut p = Projection::new(json!({}));
    for i in 0..200 {
        p.document_row(
            json!({"kind":"document"}),
            &DocumentRef::from_encoded(format!("private-{i}")),
            range,
            false,
        );
    }
    let body = p
        .finish(McpPrivacy::Detailed, 65536, &mut handles)
        .expect("budget")
        .structured_content
        .expect("structured");
    let rows = body["items"].as_array().expect("items");
    assert_eq!(rows.len(), HANDLE_CAPACITY);
    assert_eq!(rows[0]["document_id"], json!(first));
    assert_eq!(body["truncated"], json!(true));
    for row in rows {
        assert!(
            handles
                .resolve(row["document_id"].as_str().expect("handle"))
                .is_ok()
        );
    }
}

#[test]
fn short_unclassified_range_has_names_without_handles() {
    let call = tools::parse(
        "unclassified",
        json!({
            "start_date":"1970-01-01","end_date":"1970-01-07","group_by":"document",
        }),
    )
    .expect("args");
    let mut fixture = unclassified_documents(1, 10);
    fixture["reference_range"]["end_utc_ms"] = json!(518_400_000);
    let mut handles = Handles::default();
    let body = project(&call, fixture, McpPrivacy::Detailed)
        .expect("projection")
        .finish(McpPrivacy::Detailed, 24576, &mut handles)
        .expect("budget")
        .structured_content
        .expect("structured");
    assert_eq!(body["items"][0]["entity"]["document"], json!("xxxxxxxxxx"));
    assert!(body["items"][0]["entity"].get("document_id").is_none());
    assert!(handles.documents.is_empty());
}

#[test]
fn range_summary_handles_require_seven_day_coverage() {
    for (end_date, end_ms, expected_handle) in [
        ("1970-01-07", 518_400_000, false),
        ("1970-01-08", 604_800_000, true),
    ] {
        let call = tools::parse(
            "range_summary",
            json!({
                "start_date":"1970-01-01","end_date":end_date,"dimensions":["document"],
            }),
        )
        .expect("args");
        let fixture = json!({
            "time_zone":"UTC","day_start_offset_min":0,
            "reference_range":{"start_utc_ms":0,"end_utc_ms":end_ms},
            "buckets":[{"start_date":"1970-01-01","end_date":"1970-01-02","active_ms":1000,
                "groups":[{"dimension":"document","active_ms":1000,
                    "entity":{"kind":"document","document_ref":"private-reference","app":1,
                        "document":"document name","project":null,"profile":null}}]}],
            "versions":"test",
        });
        let mut handles = Handles::default();
        let body = project(&call, fixture, McpPrivacy::Detailed)
            .expect("projection")
            .finish(McpPrivacy::Detailed, 24576, &mut handles)
            .expect("budget")
            .structured_content
            .expect("structured");
        let entity = &body["items"][0]["entity"];
        assert_eq!(entity["document"], json!("document name"));
        assert_eq!(entity.get("document_id").is_some(), expected_handle);
        if expected_handle {
            assert!(
                handles
                    .resolve(entity["document_id"].as_str().expect("handle"))
                    .is_ok()
            );
        } else {
            assert!(handles.documents.is_empty());
        }
    }
}

#[test]
fn detailed_timeline_retains_document_name_without_handle() {
    let call = tools::parse(
        "timeline",
        json!({"start_utc_ms":0,"end_utc_ms":1000,"detail":"raw"}),
    )
    .expect("args");
    let mut handles = Handles::default();
    let body = project(&call, json!({
            "reference_range":{"start_utc_ms":0,"end_utc_ms":1000},
            "segments":[{"start_utc_ms":0,"end_utc_ms":1000,"duration_ms":1000,
                "activity":{"kind":"active"},"category":{"kind":"unclassified"},
                "category_source":{"kind":"unclassified"},"title":"title",
                "document_ref":"private-reference","extraction":{"document":"document name","project":null,"profile":null}}],
            "versions":"test",
        }), McpPrivacy::Detailed).expect("projection")
            .finish(McpPrivacy::Detailed, 24576, &mut handles).expect("budget").structured_content.expect("structured");
    assert_eq!(
        body["items"][0]["extraction"]["document"],
        json!("document name")
    );
    assert!(body["items"][0].get("document_id").is_none());
    assert!(handles.documents.is_empty());
}

#[test]
fn detailed_document_output_uses_resolvable_session_handles() {
    let call = tools::parse("day_summary", json!({"date":"2026-01-01"})).expect("args");
    let mut handles = Handles::default();
    let result = project(&call, json!(day_fixture()), McpPrivacy::Detailed)
        .expect("projection")
        .finish(McpPrivacy::Detailed, 24576, &mut handles)
        .expect("budget");
    let body = result.structured_content.expect("structured");
    let doc = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|row| row["kind"] == "document")
        .expect("document");
    let id = doc["document_id"].as_str().expect("handle");
    assert_eq!(
        handles.resolve(id).expect("resolve").0.as_str(),
        "SECRET_REFERENCE"
    );
    assert!(!body.to_string().contains("SECRET_REFERENCE"));
    assert!(!body.to_string().contains("document_ref"));
}
