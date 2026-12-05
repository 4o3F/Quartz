use super::test_support::utc_day_context;
use super::*;
use crate::request::RequestCoreError;
use quartz_pipe::CallCoreError;

const CAT_DEV_UUID: &str = "11111111-1111-4111-8111-111111111111";
const CAT_LEARN_UUID: &str = "22222222-2222-4222-8222-222222222222";
const ANNO_ID_1: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const ANNO_ID_2: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

fn sample_id(text: &str) -> wire::annotations::AnnotationId {
    wire::annotations::AnnotationId(text.parse().expect("UUID"))
}

fn sample_catalog() -> CategoryCatalog {
    let response = wire::categories::CategoriesListResponse {
        entities: vec![
            wire::categories::EditableCategory {
                uuid: CAT_DEV_UUID.parse().expect("uuid"),
                builtin_key: Some(wire::BuiltinCategory::Development),
                parent_uuid: None,
                name: None,
                color: "cat.8".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Focus,
                sort_order: 0,
                archived: false,
            },
            wire::categories::EditableCategory {
                uuid: CAT_LEARN_UUID.parse().expect("uuid"),
                builtin_key: Some(wire::BuiltinCategory::Learning),
                parent_uuid: None,
                name: None,
                color: "cat.1".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Focus,
                sort_order: 1,
                archived: true,
            },
        ],
        versions: wire::query::QueryVersions("v1".into()),
        truncated: false,
    };
    CategoryCatalog::from_protocol(response).expect("catalog")
}

#[test]
fn label_and_note_limits_are_counted_in_unicode_scalars() {
    let ctx = utc_day_context("2026-11-21");
    let mut editor = AnnotationEditor::new();
    let _ = editor.set_day_context(Some(ctx.clone()), crate::model::PageVisibility::Hidden);
    let range = ctx.default_create_range();
    editor.open_create(range, None);

    // 256 multi-byte scalars (4 UTF-8 bytes each) must be accepted; 257 must fail.
    let exact_label: String = "🦀".repeat(wire::annotations::ANNOTATION_MAX_LABEL_SCALARS);
    editor.set_label_input(exact_label);
    let mut next_id = Some(sample_id(ANNO_ID_1));
    assert!(matches!(
        editor.submit(|| next_id.take()),
        AnnotationEditorEffect::Create { .. }
    ));
    let _ = editor.apply_write_finished(ctx.date, Ok(()), PageVisibility::Visible);

    editor.open_create(range, None);
    editor.set_label_input("🦀".repeat(wire::annotations::ANNOTATION_MAX_LABEL_SCALARS + 1));
    assert_eq!(
        editor.submit(|| Some(sample_id(ANNO_ID_2))),
        AnnotationEditorEffect::None
    );
    assert_eq!(
        editor.draft().and_then(|draft| draft.validation_error),
        Some(ValidateAnnotationDraftError::LabelTooLong)
    );

    // 4096 multi-byte scalars in note must pass; 4097 must fail.
    editor.set_label_input(String::new());
    editor.set_note_input("注".repeat(wire::annotations::ANNOTATION_MAX_NOTE_SCALARS + 1));
    assert_eq!(
        editor.submit(|| Some(sample_id(ANNO_ID_2))),
        AnnotationEditorEffect::None
    );
    assert_eq!(
        editor.draft().and_then(|draft| draft.validation_error),
        Some(ValidateAnnotationDraftError::NoteTooLong)
    );

    editor.set_note_input("注".repeat(wire::annotations::ANNOTATION_MAX_NOTE_SCALARS));
    assert!(matches!(
        editor.submit(|| Some(sample_id(ANNO_ID_2))),
        AnnotationEditorEffect::Create { .. }
    ));
}

#[test]
fn create_reuses_same_annotation_id_on_retry_and_uses_new_id_next_session() {
    let ctx = utc_day_context("2026-11-21");
    let mut editor = AnnotationEditor::new();
    let _ = editor.set_day_context(Some(ctx.clone()), crate::model::PageVisibility::Hidden);
    editor.open_create(
        ctx.default_create_range(),
        Some(CAT_DEV_UUID.parse().expect("uuid")),
    );
    editor.set_label_input("Deep work".into());

    let mut generated = vec![sample_id(ANNO_ID_1), sample_id(ANNO_ID_2)].into_iter();
    let first = editor.submit(|| generated.next());
    let AnnotationEditorEffect::Create { request: req1, .. } = first else {
        panic!("expected create effect");
    };
    let first_uuid = req1.entities.first().expect("entity").uuid.clone();
    assert_eq!(first_uuid, sample_id(ANNO_ID_1));

    // Simulate core busy failure; draft stays open and retry must reuse ANNO_ID_1.
    let _ = editor.apply_write_finished(
        ctx.date,
        Err(LoadDataError::from(RequestCoreError::Busy)),
        PageVisibility::Visible,
    );
    assert!(matches!(
        editor
            .draft()
            .and_then(|draft| draft.mutation_error.as_ref()),
        Some(AnnotationWriteNotice::Busy { .. })
    ));

    let retry = editor.submit(|| generated.next());
    let AnnotationEditorEffect::Create { request: req2, .. } = retry else {
        panic!("expected create retry effect");
    };
    assert_eq!(req2.entities.first().expect("entity").uuid, first_uuid);

    // Complete write and start a new create session; it must allocate ANNO_ID_2.
    let refresh = editor.apply_write_finished(ctx.date, Ok(()), PageVisibility::Visible);
    assert!(matches!(refresh, AnnotationEditorEffect::Query { .. }));
    assert!(editor.draft().is_none());

    editor.open_create(ctx.default_create_range(), None);
    editor.set_note_input("Second session".into());
    let next = editor.submit(|| generated.next());
    let AnnotationEditorEffect::Create { request: req3, .. } = next else {
        panic!("expected second session create");
    };
    assert_eq!(
        req3.entities.first().expect("entity").uuid,
        sample_id(ANNO_ID_2)
    );
}

#[test]
fn edit_sends_update_with_unchanged_id_and_locked_kind() {
    let ctx = utc_day_context("2026-11-21");
    let mut editor = AnnotationEditor::new();
    let _ = editor.set_day_context(Some(ctx.clone()), crate::model::PageVisibility::Hidden);
    let AnnotationEditorEffect::Query { generation, .. } = editor.load_if_needed() else {
        panic!("expected initial query");
    };
    let saved = wire::annotations::SavedAnnotation {
        uuid: sample_id(ANNO_ID_1),
        kind: wire::annotations::AnnotationKind::CategoryOverride,
        start_utc_ms: ctx.bounds.start + 9 * 60 * MILLIS_PER_MINUTE,
        end_utc_ms: ctx.bounds.start + 10 * 60 * MILLIS_PER_MINUTE,
        category: Some(wire::annotations::AnnotationCategory::Uuid {
            uuid: CAT_DEV_UUID.parse().expect("uuid"),
        }),
        label_preset: None,
        label: Some("Old label".into()),
        note: Some("Old note".into()),
        created_utc_ms: 100,
        updated_utc_ms: 200,
    };
    editor.apply_loaded(
        generation,
        ctx.date,
        Ok(wire::annotations::QueryAnnotationsResponse {
            entities: vec![saved],
            versions: wire::query::QueryVersions("v1".into()),
            truncated: false,
        }),
    );

    let catalog = sample_catalog();
    editor.open_edit(&sample_id(ANNO_ID_1), Some(&catalog));
    let opened = editor.draft().expect("opened draft");
    assert_eq!(opened.start_boundary, EndpointBoundary::InDay);
    assert_eq!(opened.end_boundary, EndpointBoundary::InDay);
    editor.set_kind(wire::annotations::AnnotationKind::Note); // Must be ignored in edit mode.
    editor.set_end_input("10:30".into());
    editor.set_label_input("Updated label".into());

    let effect = editor.submit(|| panic!("edit must not allocate a new ID"));
    let AnnotationEditorEffect::Update { request, .. } = effect else {
        panic!("expected update effect");
    };
    let entity = request.entities.first().expect("update entity");
    assert_eq!(entity.uuid, sample_id(ANNO_ID_1));
    assert_eq!(
        entity.kind,
        Some(wire::annotations::AnnotationKind::CategoryOverride)
    );
    assert_eq!(
        entity.values.start_utc_ms,
        ctx.bounds.start + 9 * 60 * MILLIS_PER_MINUTE
    );
    assert_eq!(
        entity.values.end_utc_ms,
        ctx.bounds.start + (10 * 60 + 30) * MILLIS_PER_MINUTE
    );
    assert_eq!(entity.values.label.as_deref(), Some("Updated label"));
}

#[test]
fn delete_requires_inline_confirmation_before_emitting_request() {
    let ctx = utc_day_context("2026-11-21");
    let mut editor = AnnotationEditor::new();
    let _ = editor.set_day_context(Some(ctx.clone()), crate::model::PageVisibility::Hidden);
    let AnnotationEditorEffect::Query { generation, .. } = editor.load_if_needed() else {
        panic!("expected query");
    };
    editor.apply_loaded(
        generation,
        ctx.date,
        Ok(wire::annotations::QueryAnnotationsResponse {
            entities: vec![wire::annotations::SavedAnnotation {
                uuid: sample_id(ANNO_ID_1),
                kind: wire::annotations::AnnotationKind::Note,
                start_utc_ms: ctx.bounds.start + 60 * MILLIS_PER_MINUTE,
                end_utc_ms: ctx.bounds.start + 90 * MILLIS_PER_MINUTE,
                category: None,
                label_preset: None,
                label: Some("Note".into()),
                note: None,
                created_utc_ms: 1,
                updated_utc_ms: 2,
            }],
            versions: wire::query::QueryVersions("v1".into()),
            truncated: false,
        }),
    );

    editor.open_edit(&sample_id(ANNO_ID_1), None);
    assert_eq!(editor.confirm_delete(), AnnotationEditorEffect::None);

    editor.request_delete();
    editor.cancel_delete();
    assert_eq!(editor.confirm_delete(), AnnotationEditorEffect::None);

    editor.request_delete();
    let effect = editor.confirm_delete();
    let AnnotationEditorEffect::Delete { request, date } = effect else {
        panic!("expected delete effect after confirm");
    };
    assert_eq!(date, ctx.date);
    assert_eq!(request.uuids, vec![sample_id(ANNO_ID_1)]);
}

#[test]
fn late_annotations_response_for_earlier_day_is_ignored() {
    let day_one = utc_day_context("2026-11-20");
    let day_two = utc_day_context("2026-11-21");
    let mut editor = AnnotationEditor::new();
    let _ = editor.set_day_context(Some(day_one.clone()), crate::model::PageVisibility::Hidden);
    let AnnotationEditorEffect::Query {
        generation: gen_day_one,
        ..
    } = editor.load_if_needed()
    else {
        panic!("expected day 1 query");
    };

    // Switch to day 2 before day 1's response arrives.
    let AnnotationEditorEffect::Query {
        generation: gen_day_two,
        ..
    } = editor.set_day_context(Some(day_two.clone()), crate::model::PageVisibility::Visible)
    else {
        panic!("expected day 2 query");
    };

    editor.apply_loaded(
        gen_day_one,
        day_one.date,
        Ok(wire::annotations::QueryAnnotationsResponse {
            entities: vec![wire::annotations::SavedAnnotation {
                uuid: sample_id(ANNO_ID_1),
                kind: wire::annotations::AnnotationKind::Note,
                start_utc_ms: day_one.bounds.start,
                end_utc_ms: day_one.bounds.start + 30 * MILLIS_PER_MINUTE,
                category: None,
                label_preset: None,
                label: Some("Stale day 1".into()),
                note: None,
                created_utc_ms: 1,
                updated_utc_ms: 1,
            }],
            versions: wire::query::QueryVersions("v1".into()),
            truncated: false,
        }),
    );
    assert!(
        matches!(editor.list_state(), Some(LoadState::Loading)),
        "late response from day 1 must not overwrite day 2 loading state"
    );

    // Even with the current generation, a mismatched date must still be ignored.
    editor.apply_loaded(
        gen_day_two,
        day_one.date,
        Ok(wire::annotations::QueryAnnotationsResponse {
            entities: Vec::new(),
            versions: wire::query::QueryVersions("v1".into()),
            truncated: false,
        }),
    );
    assert!(matches!(editor.list_state(), Some(LoadState::Loading)));

    editor.apply_loaded(
        gen_day_two,
        day_two.date,
        Ok(wire::annotations::QueryAnnotationsResponse {
            entities: Vec::new(),
            versions: wire::query::QueryVersions("v2".into()),
            truncated: false,
        }),
    );
    assert_eq!(editor.list().map(|list| list.date), Some(day_two.date));
}

#[test]
fn write_errors_map_bad_request_stale_and_busy_to_distinct_notices() {
    let bad_req = LoadDataError::from(RequestCoreError::Call {
        source: CallCoreError::Protocol {
            kind: ErrorKind::BadRequest,
        },
    });
    assert!(matches!(
        AnnotationWriteNotice::from_error(&bad_req),
        AnnotationWriteNotice::BadRequest { .. }
    ));
    assert!(matches!(
        AnnotationWriteNotice::from_error(&LoadDataError::Stale),
        AnnotationWriteNotice::Stale { .. }
    ));
    let busy = LoadDataError::from(RequestCoreError::Call {
        source: CallCoreError::Protocol {
            kind: ErrorKind::Busy,
        },
    });
    assert!(matches!(
        AnnotationWriteNotice::from_error(&busy),
        AnnotationWriteNotice::Busy { .. }
    ));
}

#[test]
fn category_resolution_and_note_excerpts_handle_missing_categories_and_scalars() {
    let catalog = sample_catalog();
    let active = resolve_annotation_category(
        &wire::annotations::AnnotationCategory::Uuid {
            uuid: CAT_DEV_UUID.parse().expect("uuid"),
        },
        Some(&catalog),
    );
    assert!(matches!(
        active,
        AnnotationCategoryDisplay::Known {
            archive_state: CategoryArchiveState::Active,
            ..
        }
    ));
    let missing = resolve_annotation_category(
        &wire::annotations::AnnotationCategory::Uuid {
            uuid: "99999999-9999-4999-8999-999999999999"
                .parse()
                .expect("uuid"),
        },
        Some(&catalog),
    );
    assert_eq!(missing, AnnotationCategoryDisplay::Missing);

    let long_note = format!("line 1\n\n{}", "字".repeat(ANNOTATION_NOTE_EXCERPT_SCALARS));
    let excerpt = format_note_excerpt(&long_note).expect("excerpt");
    assert!(excerpt.ends_with('…'));
    assert!(!excerpt.contains('\n'));
    assert_eq!(excerpt.chars().count(), ANNOTATION_NOTE_EXCERPT_SCALARS + 1);
}

#[test]
fn day_topic_refresh_panel_controls_and_live_day_context_work_together() {
    let ctx = utc_day_context("2026-11-21");
    let other_date = ctx.date.tomorrow().expect("tomorrow");
    let mut editor = AnnotationEditor::new();
    assert_eq!(editor.mutating(), MutationActivity::Idle);
    assert!(editor.day_context().is_none());

    let _ = editor.set_day_context(Some(ctx.clone()), crate::model::PageVisibility::Hidden);
    assert_eq!(editor.day_context(), Some(&ctx));
    assert!(matches!(
        editor.load_if_needed(),
        AnnotationEditorEffect::Query { .. }
    ));

    assert!(matches!(
        editor.on_day_changed(ctx.date, PageVisibility::Visible),
        AnnotationEditorEffect::Query { .. }
    ));
    assert_eq!(
        editor.on_day_changed(other_date, PageVisibility::Visible),
        AnnotationEditorEffect::None
    );
    assert!(matches!(
        editor.refresh(),
        AnnotationEditorEffect::Query { .. }
    ));

    editor.open_create(ctx.default_create_range(), None);
    editor.set_start_input("09:15".into());
    editor.set_fold_choice(EndpointRole::Start, FoldChoice::Earlier);
    editor.set_category(Some(CAT_DEV_UUID.parse().expect("uuid")));
    editor.close_draft();
    assert!(editor.draft().is_none());

    assert_eq!(
        editor.on_day_changed(ctx.date, PageVisibility::Hidden),
        AnnotationEditorEffect::None
    );
    assert!(matches!(editor.list_state(), Some(LoadState::Stale)));

    let busy = AnnotationWriteNotice::from_error(&LoadDataError::from(RequestCoreError::Busy));
    assert_eq!(busy.code().as_str(), "busy");
    assert!(
        crate::model::Day::empty(ctx.date)
            .live_time_context()
            .is_none()
    );
}

#[test]
fn quick_classify_builds_category_override_for_exact_segment_range_with_idempotent_id() {
    let ctx = utc_day_context("2026-11-21");
    let catalog = sample_catalog();
    let dev_uuid: wire::Uuid = CAT_DEV_UUID.parse().expect("uuid");
    let segment_range = UtcRange {
        start: ctx.bounds.start + 9 * 60 * MILLIS_PER_MINUTE + 12_345,
        end: ctx.bounds.start + 9 * 60 * MILLIS_PER_MINUTE + 47_890,
    };
    let mut editor = AnnotationEditor::new();
    let _ = editor.set_day_context(Some(ctx.clone()), crate::model::PageVisibility::Hidden);

    let mut ids = vec![sample_id(ANNO_ID_1), sample_id(ANNO_ID_2)].into_iter();
    let effect = editor.quick_classify(segment_range, dev_uuid.clone(), Some(&catalog), || {
        ids.next()
    });
    let AnnotationEditorEffect::Create { request, date } = effect else {
        panic!("expected quick classify create effect");
    };
    assert_eq!(date, ctx.date);
    assert_eq!(request.entities.len(), 1);
    let entity = request.entities.first().expect("entity");
    assert_eq!(entity.uuid, sample_id(ANNO_ID_1));
    assert_eq!(
        entity.kind,
        wire::annotations::AnnotationKind::CategoryOverride
    );
    assert_eq!(entity.values.start_utc_ms, segment_range.start);
    assert_eq!(entity.values.end_utc_ms, segment_range.end);
    assert_eq!(
        entity.values.category,
        Some(wire::annotations::AnnotationCategory::Uuid {
            uuid: dev_uuid.clone()
        })
    );
    assert_eq!(entity.values.label, None);
    assert_eq!(entity.values.note, None);

    // Failure surfaces the H13 notice and retrying the same (range, category) reuses ANNO_ID_1.
    assert_eq!(
        editor.apply_write_finished(
            ctx.date,
            Err(LoadDataError::from(RequestCoreError::Busy)),
            PageVisibility::Hidden
        ),
        AnnotationEditorEffect::None
    );
    assert!(matches!(
        editor.quick_notice(),
        Some(AnnotationWriteNotice::Busy { .. })
    ));
    let retry = editor.quick_classify(segment_range, dev_uuid.clone(), Some(&catalog), || {
        ids.next()
    });
    let AnnotationEditorEffect::Create {
        request: retry_req, ..
    } = retry
    else {
        panic!("expected retry create effect");
    };
    assert_eq!(
        retry_req.entities.first().expect("retry entity").uuid,
        sample_id(ANNO_ID_1)
    );
    assert_eq!(editor.quick_notice(), None);

    // Completing clears the notice and session; next quick-classify allocates ANNO_ID_2.
    assert_eq!(
        editor.apply_write_finished(ctx.date, Ok(()), PageVisibility::Hidden),
        AnnotationEditorEffect::None
    );
    assert_eq!(editor.quick_notice(), None);
    let next = editor.quick_classify(segment_range, dev_uuid, Some(&catalog), || ids.next());
    let AnnotationEditorEffect::Create {
        request: next_req, ..
    } = next
    else {
        panic!("expected next create effect");
    };
    assert_eq!(
        next_req.entities.first().expect("next entity").uuid,
        sample_id(ANNO_ID_2)
    );
}

#[test]
fn malformed_or_missing_category_is_rejected_and_not_silently_dropped() {
    // Typed wire::Uuid rejects malformed strings rather than silently dropping them in open_create.
    assert!("not-a-valid-uuid".parse::<wire::Uuid>().is_err());

    let ctx = utc_day_context("2026-11-21");
    let catalog = sample_catalog();
    let dev_uuid: wire::Uuid = CAT_DEV_UUID.parse().expect("uuid");
    let archived_uuid: wire::Uuid = CAT_LEARN_UUID.parse().expect("uuid");
    let missing_uuid: wire::Uuid = "99999999-9999-4999-8999-999999999999"
        .parse()
        .expect("uuid");
    let range = ctx.default_create_range();

    let mut editor = AnnotationEditor::new();
    let _ = editor.set_day_context(Some(ctx), crate::model::PageVisibility::Hidden);

    // open_create preserves a typed category UUID without fallback to Note.
    editor.open_create(range, Some(dev_uuid.clone()));
    let draft = editor.draft().expect("draft");
    assert_eq!(
        draft.mode.kind(),
        wire::annotations::AnnotationKind::CategoryOverride
    );
    assert_eq!(draft.category, Some(dev_uuid));
    editor.close_draft();

    // Missing category in catalog is rejected with a notice rather than silently dropped.
    assert_eq!(
        editor.quick_classify(range, missing_uuid, Some(&catalog), || {
            panic!("must not allocate id for missing category")
        }),
        AnnotationEditorEffect::None
    );
    assert!(matches!(
        editor.quick_notice(),
        Some(AnnotationWriteNotice::CategoryUnavailable { .. })
    ));
    editor.clear_quick_notice();
    assert_eq!(editor.quick_notice(), None);

    // Archived category is also rejected explicitly.
    assert_eq!(
        editor.quick_classify(range, archived_uuid, Some(&catalog), || {
            panic!("must not allocate id for archived category")
        }),
        AnnotationEditorEffect::None
    );
    assert!(matches!(
        editor.quick_notice(),
        Some(AnnotationWriteNotice::CategoryUnavailable { .. })
    ));
}

#[test]
fn annotation_not_found_closes_draft_sets_notice_and_refreshes_day() {
    let ctx = utc_day_context("2026-11-21");
    let mut editor = AnnotationEditor::new();
    let _ = editor.set_day_context(Some(ctx.clone()), crate::model::PageVisibility::Hidden);
    let AnnotationEditorEffect::Query { generation, .. } = editor.load_if_needed() else {
        panic!("expected initial query");
    };
    editor.apply_loaded(
        generation,
        ctx.date,
        Ok(wire::annotations::QueryAnnotationsResponse {
            entities: vec![wire::annotations::SavedAnnotation {
                uuid: sample_id(ANNO_ID_1),
                kind: wire::annotations::AnnotationKind::Note,
                start_utc_ms: ctx.bounds.start + 60 * MILLIS_PER_MINUTE,
                end_utc_ms: ctx.bounds.start + 120 * MILLIS_PER_MINUTE,
                category: None,
                label_preset: None,
                label: Some("Note".into()),
                note: None,
                created_utc_ms: 1,
                updated_utc_ms: 2,
            }],
            versions: wire::query::QueryVersions("v1".into()),
            truncated: false,
        }),
    );
    editor.open_edit(&sample_id(ANNO_ID_1), None);
    editor.set_label_input("Updated".into());
    assert!(matches!(
        editor.submit(|| panic!("edit must not generate id")),
        AnnotationEditorEffect::Update { .. }
    ));

    let not_found = LoadDataError::from(RequestCoreError::Call {
        source: CallCoreError::Protocol {
            kind: ErrorKind::AnnotationNotFound,
        },
    });
    assert!(matches!(
        AnnotationWriteNotice::from_error(&not_found),
        AnnotationWriteNotice::NotFound { .. }
    ));
    let effect = editor.apply_write_finished(ctx.date, Err(not_found), PageVisibility::Visible);
    assert!(matches!(effect, AnnotationEditorEffect::Query { .. }));
    assert!(editor.draft().is_none());
    assert!(matches!(
        editor.quick_notice(),
        Some(AnnotationWriteNotice::NotFound { .. })
    ));
}

#[test]
fn cross_midnight_edit_preserves_previous_day_start_when_changing_end() {
    let ctx = utc_day_context("2026-11-21");
    let prev_day_start = ctx.bounds.start - 2 * 60 * MILLIS_PER_MINUTE; // 2026-11-20 22:00
    let shown_day_end = ctx.bounds.start + 60 * MILLIS_PER_MINUTE; // 2026-11-21 01:00
    let mut editor = AnnotationEditor::new();
    let _ = editor.set_day_context(Some(ctx.clone()), crate::model::PageVisibility::Hidden);
    let AnnotationEditorEffect::Query { generation, .. } = editor.load_if_needed() else {
        panic!("expected query");
    };
    editor.apply_loaded(
        generation,
        ctx.date,
        Ok(wire::annotations::QueryAnnotationsResponse {
            entities: vec![wire::annotations::SavedAnnotation {
                uuid: sample_id(ANNO_ID_1),
                kind: wire::annotations::AnnotationKind::Note,
                start_utc_ms: prev_day_start,
                end_utc_ms: shown_day_end,
                category: None,
                label_preset: None,
                label: Some("Overnight".into()),
                note: None,
                created_utc_ms: 1,
                updated_utc_ms: 2,
            }],
            versions: wire::query::QueryVersions("v1".into()),
            truncated: false,
        }),
    );

    editor.open_edit(&sample_id(ANNO_ID_1), None);
    let draft = editor.draft().expect("edit draft");
    assert_eq!(draft.start_boundary, EndpointBoundary::OutsideDay);
    assert_eq!(draft.end_boundary, EndpointBoundary::InDay);
    assert_eq!(draft.end_input, "01:00");
    assert_eq!(
        ctx.outside_day_hint(prev_day_start),
        OutsideDayHint::PreviousDay {
            hm: "22:00".to_owned(),
        }
    );

    // Changing start input on an outside-day start must be ignored; changing end updates only end.
    editor.set_start_input("00:30".into());
    editor.set_end_input("01:30".into());
    let effect = editor.submit(|| panic!("edit must not allocate id"));
    let AnnotationEditorEffect::Update { request, .. } = effect else {
        panic!("expected update effect");
    };
    let entity = request.entities.first().expect("entity");
    assert_eq!(entity.values.start_utc_ms, prev_day_start);
    assert_eq!(
        entity.values.end_utc_ms,
        ctx.bounds.start + 90 * MILLIS_PER_MINUTE
    );
}

#[test]
fn cross_midnight_edit_preserves_next_day_end_when_changing_start() {
    let ctx = utc_day_context("2026-11-21");
    let shown_day_start = ctx.bounds.end - 60 * MILLIS_PER_MINUTE; // 2026-11-21 23:00
    let next_day_end = ctx.bounds.end + 2 * 60 * MILLIS_PER_MINUTE; // 2026-11-22 02:00
    let mut editor = AnnotationEditor::new();
    let _ = editor.set_day_context(Some(ctx.clone()), crate::model::PageVisibility::Hidden);
    let AnnotationEditorEffect::Query { generation, .. } = editor.load_if_needed() else {
        panic!("expected query");
    };
    editor.apply_loaded(
        generation,
        ctx.date,
        Ok(wire::annotations::QueryAnnotationsResponse {
            entities: vec![wire::annotations::SavedAnnotation {
                uuid: sample_id(ANNO_ID_1),
                kind: wire::annotations::AnnotationKind::Note,
                start_utc_ms: shown_day_start,
                end_utc_ms: next_day_end,
                category: None,
                label_preset: None,
                label: Some("Late night".into()),
                note: None,
                created_utc_ms: 1,
                updated_utc_ms: 2,
            }],
            versions: wire::query::QueryVersions("v1".into()),
            truncated: false,
        }),
    );

    editor.open_edit(&sample_id(ANNO_ID_1), None);
    let draft = editor.draft().expect("edit draft");
    assert_eq!(draft.start_boundary, EndpointBoundary::InDay);
    assert_eq!(draft.end_boundary, EndpointBoundary::OutsideDay);
    assert_eq!(draft.start_input, "23:00");
    assert_eq!(
        ctx.outside_day_hint(next_day_end),
        OutsideDayHint::NextDay {
            hm: "02:00".to_owned(),
        }
    );

    // Changing end input on an outside-day end must be ignored; changing start updates only start.
    editor.set_end_input("23:30".into());
    editor.set_start_input("22:30".into());
    let effect = editor.submit(|| panic!("edit must not allocate id"));
    let AnnotationEditorEffect::Update { request, .. } = effect else {
        panic!("expected update effect");
    };
    let entity = request.entities.first().expect("entity");
    assert_eq!(
        entity.values.start_utc_ms,
        ctx.bounds.start + (22 * 60 + 30) * MILLIS_PER_MINUTE
    );
    assert_eq!(entity.values.end_utc_ms, next_day_end);
}
