use super::*;
use quartz_schema::query::{
    ApplicationId, DocumentRef, QueryUnclassifiedResponse, QueryVersions, UnclassifiedGroupBy,
    UnclassifiedItem, WorkEntity,
};

use crate::model::rule_editor::{
    RuleEditor, RuleEditorMode, prefilled_classification_template, suggested_classification_key,
};

#[test]
fn unclassified_website_maps_without_application_and_prefills_domain_rule() {
    let row = UnclassifiedRow::from_protocol(UnclassifiedItem {
        entity: WorkEntity::Website {
            domain: "xn--fsqu00a.xn--0zwm56d".into(),
        },
        active_ms: 1_000,
        sample_ranges: Vec::new(),
    });
    assert_eq!(row.kind, UnclassifiedEntityKind::Website);
    assert!(row.app_id.is_none());
    assert!(row.secondary.is_none());
    assert_eq!(
        row.label,
        UnclassifiedEntityLabel::Visible("xn--fsqu00a.xn--0zwm56d".into())
    );
    let prefill = row.prefill.expect("website prefill");
    assert_eq!(prefill.conditions.len(), 1);
    let condition = prefill.conditions.first().expect("domain condition");
    assert_eq!(condition.field, "web.domain");
    assert_eq!(condition.op, "domain_suffix");
    assert_eq!(condition.value, "xn--fsqu00a.xn--0zwm56d");
    let template = prefilled_classification_template("user.website", None, &prefill);
    assert!(template.contains("web.domain"));
    assert!(template.contains("domain_suffix"));
    for domain in ["", wire::browser::INTERNAL_BROWSER_DOMAIN] {
        assert!(
            prefill_from_work_entity(&WorkEntity::Website {
                domain: domain.into()
            })
            .is_none()
        );
    }
    let local_file = UnclassifiedRow::from_protocol(UnclassifiedItem {
        entity: WorkEntity::Website {
            domain: wire::browser::LOCAL_FILE_BROWSER_DOMAIN.into(),
        },
        active_ms: 500,
        sample_ranges: Vec::new(),
    });
    assert_eq!(local_file.kind, UnclassifiedEntityKind::Website);
    assert!(local_file.app_id.is_none());
    assert_eq!(local_file.label, UnclassifiedEntityLabel::LocalFile);
    let local_prefill = local_file.prefill.expect("local-file prefill");
    assert_eq!(local_prefill.conditions.len(), 1);
    let local_condition = local_prefill
        .conditions
        .first()
        .expect("web.kind condition");
    assert_eq!(local_condition.field, "web.kind");
    assert_eq!(local_condition.op, "equals");
    assert_eq!(local_condition.value, "local_file");
    let local_template = prefilled_classification_template("user.local-file", None, &local_prefill);
    assert!(local_template.contains("web.kind"));
    assert!(local_template.contains("local_file"));
    let today = "2025-01-02".parse().expect("date");
    let mut queue = UnclassifiedQueue::new();
    let UnclassifiedEffect::Query { request, .. } =
        queue.set_group_by(UnclassifiedGroupBy::Website, today)
    else {
        panic!("website request")
    };
    assert_eq!(request.group_by, UnclassifiedGroupBy::Website);
}

#[test]
fn maps_visible_and_hidden_entities_sorted_by_active_ms_desc() {
    let response = QueryUnclassifiedResponse {
        time_zone: "Asia/Shanghai".to_owned(),
        day_start_offset_min: 240,
        reference_range: None,
        items: vec![
            UnclassifiedItem {
                entity: WorkEntity::App {
                    id: ApplicationId(1),
                    exe_name: None,
                    display_name: "   ".to_owned(),
                },
                active_ms: 5_000,
                sample_ranges: Vec::new(),
            },
            UnclassifiedItem {
                entity: WorkEntity::App {
                    id: ApplicationId(2),
                    exe_name: Some("editor.exe".to_owned()),
                    display_name: "Editor".to_owned(),
                },
                active_ms: 42_000,
                sample_ranges: Vec::new(),
            },
            UnclassifiedItem {
                entity: WorkEntity::Document {
                    document_ref: DocumentRef::from_encoded("doc:hidden".to_owned()),
                    app: ApplicationId(3),
                    document: String::new(),
                    project: None,
                    profile: None,
                },
                active_ms: 12_000,
                sample_ranges: Vec::new(),
            },
            UnclassifiedItem {
                entity: WorkEntity::Document {
                    document_ref: DocumentRef::from_encoded("doc:visible".to_owned()),
                    app: ApplicationId(2),
                    document: "notes.md".to_owned(),
                    project: Some("Quartz".to_owned()),
                    profile: Some("Work".to_owned()),
                },
                active_ms: 20_000,
                sample_ranges: Vec::new(),
            },
        ],
        versions: QueryVersions("v1".to_owned()),
        truncated: true,
    };

    let list = UnclassifiedList::from_protocol(response);
    assert!(list.truncated);
    let durations: Vec<i64> = list.items.iter().map(|row| row.active_ms).collect();
    assert_eq!(durations, vec![42_000, 20_000, 12_000, 5_000]);

    let first = list.items.first().expect("first row");
    assert_eq!(first.kind, UnclassifiedEntityKind::App);
    assert_eq!(
        first.label,
        UnclassifiedEntityLabel::Visible("Editor".to_owned())
    );
    assert_eq!(first.app_id, Some(ApplicationId(2)));
    assert_eq!(first.secondary.as_deref(), Some("editor.exe"));
    assert!(first.prefill.is_some());

    let second = list.items.get(1).expect("second row");
    assert_eq!(second.app_id, None);
    assert_eq!(second.kind, UnclassifiedEntityKind::Document);
    assert_eq!(
        second.label,
        UnclassifiedEntityLabel::Visible("notes.md".to_owned())
    );
    assert_eq!(second.secondary.as_deref(), Some("Quartz · Work"));
    assert!(second.prefill.is_some());

    let hidden_doc = list.items.get(2).expect("hidden document row");
    assert_eq!(hidden_doc.label, UnclassifiedEntityLabel::HiddenDocument);
    assert!(hidden_doc.prefill.is_none());

    let hidden_app = list.items.get(3).expect("hidden app row");
    assert_eq!(hidden_app.label, UnclassifiedEntityLabel::HiddenApp);
    assert!(hidden_app.secondary.is_none());
    assert!(hidden_app.prefill.is_none());
}

#[test]
fn today_opens_its_day_and_the_span_widens_backwards_from_it() {
    let today: LocalDate = "2026-11-26".parse().expect("today");
    let viewed: LocalDate = "2026-11-24".parse().expect("viewed");
    let mut queue = UnclassifiedQueue::new();
    let UnclassifiedEffect::Query { request, .. } = queue.open_for_day(viewed, today) else {
        panic!("opening from Today queries immediately");
    };
    assert_eq!(
        (request.start_date, request.end_date),
        (viewed, "2026-11-25".parse().expect("end"))
    );
    let UnclassifiedEffect::Query { request, .. } = queue.set_span(UnclassifiedSpan::Week, today)
    else {
        panic!("changing the span reloads");
    };
    assert_eq!(
        (request.start_date, request.end_date),
        (
            "2026-11-18".parse().expect("start"),
            "2026-11-25".parse().expect("end")
        )
    );
    assert_eq!(
        queue.set_span(UnclassifiedSpan::Week, today),
        UnclassifiedEffect::None
    );
    let UnclassifiedEffect::Query { request, .. } = queue.set_span(UnclassifiedSpan::Month, today)
    else {
        panic!("changing the span reloads");
    };
    assert_eq!(
        request.start_date,
        "2026-10-26".parse::<LocalDate>().expect("start")
    );
    let UnclassifiedEffect::Query { request, .. } = queue.open_for_day(today, today) else {
        panic!("reopening from Today queries immediately");
    };
    assert_eq!(
        (request.start_date, request.end_date),
        (today, "2026-11-27".parse().expect("end"))
    );
    assert_eq!(queue.span(), UnclassifiedSpan::Day);
}

#[test]
fn group_toggle_issues_new_request_and_drops_late_results_of_old_generation() {
    let today: LocalDate = "2026-11-26".parse().expect("today");
    let mut queue = UnclassifiedQueue::new();

    let UnclassifiedEffect::Query {
        request: req_app,
        range: range_app,
        generation: gen_app,
    } = queue.open(today)
    else {
        panic!("opening unclassified tab queries immediately");
    };
    assert_eq!(req_app.group_by, UnclassifiedGroupBy::App);
    assert_eq!(req_app.start_date, today);
    assert_eq!(
        req_app.end_date,
        "2026-11-27".parse::<LocalDate>().expect("end")
    );

    let UnclassifiedEffect::Query {
        request: req_doc,
        range: range_doc,
        generation: gen_doc,
    } = queue.set_group_by(UnclassifiedGroupBy::Document, today)
    else {
        panic!("toggling group_by issues a new request");
    };
    assert_eq!(queue.group_by(), UnclassifiedGroupBy::Document);
    assert_eq!(req_doc.group_by, UnclassifiedGroupBy::Document);
    assert_ne!(gen_app, gen_doc);

    // Late result from old App request must be ignored.
    queue.apply_loaded(
        gen_app,
        range_app,
        Ok(QueryUnclassifiedResponse {
            time_zone: "UTC".to_owned(),
            day_start_offset_min: 0,
            reference_range: None,
            items: vec![UnclassifiedItem {
                entity: WorkEntity::App {
                    id: ApplicationId(1),
                    exe_name: Some("stale.exe".to_owned()),
                    display_name: "Stale".to_owned(),
                },
                active_ms: 99_000,
                sample_ranges: Vec::new(),
            }],
            versions: QueryVersions("v1".to_owned()),
            truncated: false,
        }),
    );
    assert!(
        matches!(queue.state(), LoadState::Loading),
        "late response from older group_by generation must be dropped"
    );

    queue.apply_loaded(
        gen_doc,
        range_doc,
        Ok(QueryUnclassifiedResponse {
            time_zone: "UTC".to_owned(),
            day_start_offset_min: 0,
            reference_range: None,
            items: vec![UnclassifiedItem {
                entity: WorkEntity::Document {
                    document_ref: DocumentRef::from_encoded("doc:1".to_owned()),
                    app: ApplicationId(1),
                    document: "design.md".to_owned(),
                    project: Some("Quartz".to_owned()),
                    profile: None,
                },
                active_ms: 15_000,
                sample_ranges: Vec::new(),
            }],
            versions: QueryVersions("v2".to_owned()),
            truncated: false,
        }),
    );
    let LoadState::Ready(list) = queue.state() else {
        panic!("current generation response populates state");
    };
    assert_eq!(list.items.len(), 1);
    assert_eq!(
        list.items.first().expect("doc").label,
        UnclassifiedEntityLabel::Visible("design.md".to_owned())
    );
}

#[test]
fn search_debounces_and_rejects_oversized_queries() {
    let today: LocalDate = "2026-11-26".parse().expect("today");
    let mut queue = UnclassifiedQueue::new();
    let UnclassifiedEffect::ScheduleQuery { generation } = queue.set_search("  notes  ".to_owned())
    else {
        panic!("valid search schedules debounced query");
    };
    assert!(queue.search_error().is_none());
    let UnclassifiedEffect::Query { request, .. } =
        queue.trigger_debounced_query(generation, today)
    else {
        panic!("debounced trigger emits query");
    };
    assert_eq!(request.search.as_deref(), Some("notes"));

    let oversized = "a".repeat(wire::query::UNCLASSIFIED_MAX_SEARCH_SCALARS + 1);
    assert_eq!(queue.set_search(oversized), UnclassifiedEffect::None);
    assert_eq!(
        queue.search_error(),
        Some(ValidateUnclassifiedSearchError::TooLong)
    );
    assert_eq!(queue.reload(today), UnclassifiedEffect::None);
}

#[test]
fn day_topic_change_refreshes_only_for_covered_dates() {
    let today: LocalDate = "2026-11-26".parse().expect("today");
    let mut queue = UnclassifiedQueue::new();
    let _ = queue.open(today);

    let covered_date: LocalDate = "2026-11-22".parse().expect("covered");
    assert_eq!(
        queue.on_day_changed(covered_date, today),
        UnclassifiedEffect::None,
        "the default span covers only today"
    );
    let _ = queue.set_span(UnclassifiedSpan::Week, today);
    assert!(matches!(
        queue.on_day_changed(covered_date, today),
        UnclassifiedEffect::ScheduleQuery { .. }
    ));

    let old_date: LocalDate = "2026-11-19".parse().expect("before range");
    assert_eq!(
        queue.on_day_changed(old_date, today),
        UnclassifiedEffect::None
    );

    let future_date: LocalDate = "2026-11-27".parse().expect("after range");
    assert_eq!(
        queue.on_day_changed(future_date, today),
        UnclassifiedEffect::None
    );
}

#[test]
fn prefilled_templates_contain_entity_condition_and_valid_shape_with_empty_category() {
    let app_entity = WorkEntity::App {
        id: ApplicationId(3),
        exe_name: Some("notepad.exe".to_owned()),
        display_name: "Notepad".to_owned(),
    };
    let app_prefill = prefill_from_work_entity(&app_entity).expect("app prefill");
    let app_key = suggested_classification_key(&app_prefill.slug_hint, None);
    assert_eq!(app_key, "user.classify-notepad");
    let app_toml =
        prefilled_classification_template(&app_key, Some("builtin.classification"), &app_prefill);
    assert!(app_toml.contains("format = \"quartz-rules/1\""));
    assert!(app_toml.contains("[set]"));
    assert!(app_toml.contains("key = \"user.classify-notepad\""));
    assert!(app_toml.contains("kind = \"classification\""));
    assert!(app_toml.contains("parent = \"builtin.classification\""));
    assert!(app_toml.contains("[[rule]]"));
    assert!(app_toml.contains("category = \"\""));
    assert!(
        app_toml.contains("{ field = \"app.exe_name\", op = \"equals\", value = \"notepad.exe\" }")
    );

    let doc_entity = WorkEntity::Document {
        document_ref: DocumentRef::from_encoded("doc:1".to_owned()),
        app: ApplicationId(3),
        document: "budget.xlsx".to_owned(),
        project: Some("Finance".to_owned()),
        profile: None,
    };
    let doc_prefill = prefill_from_work_entity(&doc_entity).expect("doc prefill");
    let doc_key = suggested_classification_key(&doc_prefill.slug_hint, None);
    let doc_toml =
        prefilled_classification_template(&doc_key, Some("builtin.classification"), &doc_prefill);
    assert!(doc_toml.contains("format = \"quartz-rules/1\""));
    assert!(doc_toml.contains("kind = \"classification\""));
    assert!(doc_toml.contains("category = \"\""));
    assert!(
        doc_toml.contains("{ field = \"doc.document\", op = \"equals\", value = \"budget.xlsx\" }")
    );
    assert!(doc_toml.contains("{ field = \"doc.project\", op = \"equals\", value = \"Finance\" }"));

    let mut editor = RuleEditor::new();
    let _ = editor.open_prefilled_classification(app_prefill, None);
    let session = editor.session().expect("editor opened");
    assert!(matches!(
        session.mode,
        RuleEditorMode::CreateNew {
            kind: wire::rules::AuthoredRuleKind::Classification,
            ..
        }
    ));
    assert!(session.text().contains("app.exe_name"));
    assert!(session.text().contains("notepad.exe"));
    assert!(session.text().contains("category = \"\""));
}

#[test]
fn superseded_generation_progress_is_dropped_and_resets_on_new_query() {
    let today: LocalDate = "2026-11-26".parse().expect("today");
    let mut queue = UnclassifiedQueue::new();

    let UnclassifiedEffect::Query {
        generation: gen_first,
        ..
    } = queue.open(today)
    else {
        panic!("opening emits Query");
    };
    assert_eq!(queue.progress(), LoadProgress::Waiting);
    assert_eq!(
        queue.apply_progress(
            gen_first,
            quartz_protocol::Progress {
                id: quartz_protocol::RequestId(0),
                done: 3,
                total: 7,
                unclassified: None
            }
        ),
        ProgressUpdate::Applied
    );
    assert_eq!(
        queue.progress(),
        LoadProgress::Counting { done: 3, total: 7 }
    );

    let UnclassifiedEffect::Query {
        generation: gen_second,
        ..
    } = queue.set_group_by(UnclassifiedGroupBy::Document, today)
    else {
        panic!("group switch emits new Query");
    };
    assert_eq!(queue.progress(), LoadProgress::Waiting);
    assert_eq!(
        queue.apply_progress(
            gen_first,
            quartz_protocol::Progress {
                id: quartz_protocol::RequestId(0),
                done: 5,
                total: 7,
                unclassified: None
            }
        ),
        ProgressUpdate::Ignored,
        "progress for superseded generation must be dropped"
    );
    assert_eq!(queue.progress(), LoadProgress::Waiting);

    assert_eq!(
        queue.apply_progress(
            gen_second,
            quartz_protocol::Progress {
                id: quartz_protocol::RequestId(0),
                done: 2,
                total: 7,
                unclassified: None
            }
        ),
        ProgressUpdate::Applied
    );
    assert_eq!(
        queue.progress(),
        LoadProgress::Counting { done: 2, total: 7 }
    );
}
#[test]
fn partial_results_replace_snapshots_and_reset_at_generation_boundaries() {
    let mut queue = UnclassifiedQueue::new();
    let today = "2026-11-26".parse().expect("date");
    let UnclassifiedEffect::Query {
        generation, range, ..
    } = queue.open(today)
    else {
        panic!("query");
    };
    let response = |duration| QueryUnclassifiedResponse {
        time_zone: "UTC".into(),
        day_start_offset_min: 0,
        reference_range: None,
        items: vec![UnclassifiedItem {
            entity: WorkEntity::App {
                id: ApplicationId(1),
                exe_name: None,
                display_name: "Editor".into(),
            },
            active_ms: duration,
            sample_ranges: Vec::new(),
        }],
        versions: QueryVersions("test".into()),
        truncated: false,
    };
    for (done, duration) in [(1, 100), (2, 300)] {
        assert_eq!(
            queue.apply_progress(
                generation,
                quartz_protocol::Progress {
                    id: quartz_protocol::RequestId(1),
                    done,
                    total: 7,
                    unclassified: Some(Box::new(response(duration))),
                }
            ),
            ProgressUpdate::Applied
        );
        assert!(matches!(queue.state(), LoadState::Loading));
        assert_eq!(
            queue
                .partial()
                .expect("partial")
                .items
                .first()
                .expect("partial row")
                .active_ms,
            duration
        );
    }
    queue.apply_loaded(generation, range, Ok(response(700)));
    assert!(queue.partial().is_none());
    assert!(
        matches!(queue.state(), LoadState::Ready(list) if list.items.first().is_some_and(|row| row.active_ms == 700))
    );
    assert_eq!(
        queue.apply_progress(
            generation,
            quartz_protocol::Progress {
                id: quartz_protocol::RequestId(1),
                done: 6,
                total: 7,
                unclassified: Some(Box::new(response(600))),
            }
        ),
        ProgressUpdate::Ignored
    );
    let _ = queue.reload(today);
    assert!(queue.partial().is_none());
    assert_eq!(
        queue.apply_progress(
            generation,
            quartz_protocol::Progress {
                id: quartz_protocol::RequestId(1),
                done: 6,
                total: 7,
                unclassified: Some(Box::new(response(600))),
            }
        ),
        ProgressUpdate::Ignored
    );
}
