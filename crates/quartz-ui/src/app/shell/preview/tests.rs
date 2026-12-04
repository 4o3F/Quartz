use super::*;
use crate::model::{
    AnnotationCategoryDisplay, AnnotationEditor, CategoryCatalog, ImportAction, ImportTarget,
    LoadProgress, LoadState, NodeEnablement, PreviewState as RulePreviewState, ProgressUpdate,
    RuleEditor, RuleImport, RulesPage, UnclassifiedEntityLabel, UnclassifiedQueue,
    ValidateAnnotationDraftError, ValidateAnnotationTimeError, ValidationState,
    resolve_annotation_category,
};

#[test]
fn unclassified_website_preview_has_domain_rule_prefills_without_sentinels() {
    let mut queue = UnclassifiedQueue::new();
    let UnclassifiedEffect::Query {
        request,
        range,
        generation,
    } = queue.set_group_by(wire::query::UnclassifiedGroupBy::Website, sample_day_date())
    else {
        panic!("website grouping queries");
    };
    assert_eq!(request.group_by, wire::query::UnclassifiedGroupBy::Website);
    queue.apply_loaded(
        generation,
        range,
        Ok(fixture_unclassified_website_response()),
    );
    let LoadState::Ready(list) = queue.state() else {
        panic!("website preview ready");
    };
    assert_eq!(list.items.len(), 3);
    for row in &list.items {
        assert_eq!(row.kind, crate::model::UnclassifiedEntityKind::Website);
        assert!(row.app_id.is_none());
        let UnclassifiedEntityLabel::Visible(domain) = &row.label else {
            panic!("visible domain");
        };
        assert!(!matches!(
            domain.as_str(),
            wire::browser::INTERNAL_BROWSER_DOMAIN | wire::browser::LOCAL_FILE_BROWSER_DOMAIN
        ));
        let prefill = row.prefill.as_ref().expect("website rule prefill");
        assert_eq!(prefill.conditions.len(), 1);
        let condition = prefill.conditions.first().expect("domain condition");
        assert_eq!(condition.field, "web.domain");
        assert_eq!(condition.op, "domain_suffix");
        assert_eq!(&condition.value, domain);
    }
}

#[test]
fn m4_rules_and_categories_fixtures_satisfy_scenario_invariants() {
    let mut page = RulesPage::new();
    let RulesEffect::LoadTree {
        generation: tree_generation,
    } = page.open()
    else {
        panic!("open emits LoadTree");
    };
    let mut categories = crate::model::categories::Categories::new();
    let crate::model::categories::CategoryEffect::LoadCategories { generation } =
        categories.reload_categories()
    else {
        panic!("load categories");
    };
    categories.apply_categories_loaded(generation, Ok(fixture_categories_response()));
    let _ = page.apply_tree_loaded(tree_generation, Ok(fixture_rule_tree_responses()));
    let RulesEffect::LoadDetail { generation, .. } = page.select(PREVIEW_USER_SET_KEY.to_owned())
    else {
        panic!("select emits LoadDetail");
    };
    page.apply_detail_loaded(generation, Ok(fixture_user_set_detail_response()));

    let tree = page.tree().expect("tree loaded");
    let builtin = tree
        .find("builtin.classification")
        .expect("builtin root present");
    assert!(
        builtin.override_marker.is_overridden(),
        "builtin classification set displays override marker"
    );
    let disabled = tree
        .find("user.weekend-mode")
        .expect("disabled user set present");
    assert_eq!(disabled.enablement, NodeEnablement::Disabled);
    assert_eq!(page.selected_key(), Some(PREVIEW_USER_SET_KEY));
    let LoadState::Ready(detail) = page.detail_state() else {
        panic!("selected user set detail loaded");
    };
    assert_eq!(detail.entries.len(), 4);
    assert!(
        detail
            .entries
            .iter()
            .any(|entry| entry.entry_kind == wire::rules::RuleEntryKind::Override)
    );
    assert!(
        detail
            .entries
            .iter()
            .any(|entry| entry.state == wire::rules::RuleEntryState::Disabled)
    );

    let catalog = categories.categories().expect("categories loaded");
    assert_eq!(catalog.archived_items().len(), 1);
    categories.toggle_archived_visibility();
    assert_eq!(categories.visible_archived_categories().len(), 1);
    categories.begin_create_category(parse_uuid(CAT_NEW_UUID));
    assert!(categories.category_editor().is_some());
}

#[test]
fn m4_rule_editor_import_and_unclassified_fixtures_satisfy_invariants() {
    let mut page = RulesPage::new();
    let RulesEffect::LoadTree {
        generation: tree_generation,
    } = page.open()
    else {
        panic!("open");
    };
    let _ = page.apply_tree_loaded(tree_generation, Ok(fixture_rule_tree_responses()));

    // Rule editor with 1 diagnostic.
    let mut invalid_editor = RuleEditor::new();
    let RuleEditorEffect::ExportText { generation, .. } = invalid_editor.open_edit(
        PREVIEW_USER_SET_KEY.to_owned(),
        wire::rules::AuthoredRuleKind::Classification,
        PREVIEW_USER_SET_VERSION,
    ) else {
        panic!("open_edit");
    };
    let RuleEditorEffect::Validate {
        generation: val_gen,
        ..
    } = invalid_editor.apply_export_loaded(
        generation,
        Ok(wire::rules::RulesTextExportResponse {
            text: fixture_rule_editor_invalid_text(),
            versions: wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned()),
        }),
    )
    else {
        panic!("export");
    };
    invalid_editor.apply_validation_finished(
        val_gen,
        Ok(wire::rules::RulesTextValidateResponse {
            valid: false,
            diagnostics: vec![wire::rules::RuleDiagnostic {
                code: "E-RULE-FIELD".to_owned(),
                path: "rule[0].when[0].field".to_owned(),
                location: Some(wire::rules::RuleDiagnosticLocation {
                    line: 14,
                    column: 13,
                }),
                params: BTreeMap::new(),
            }],
            truncated: false,
        }),
    );
    assert!(matches!(
        invalid_editor.session().expect("session").validation,
        ValidationState::Invalid {
            ref diagnostics, ..
        } if diagnostics.len() == 1
    ));

    // Rule editor with clean validate + preview results incl. hidden-title sample.
    let mut preview_editor = RuleEditor::new();
    let RuleEditorEffect::ExportText { generation, .. } = preview_editor.open_edit(
        PREVIEW_USER_SET_KEY.to_owned(),
        wire::rules::AuthoredRuleKind::Classification,
        PREVIEW_USER_SET_VERSION,
    ) else {
        panic!("open_edit");
    };
    let RuleEditorEffect::Validate {
        generation: val_gen,
        ..
    } = preview_editor.apply_export_loaded(
        generation,
        Ok(wire::rules::RulesTextExportResponse {
            text: fixture_rule_editor_valid_text(),
            versions: wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned()),
        }),
    )
    else {
        panic!("export");
    };
    preview_editor.apply_validation_finished(
        val_gen,
        Ok(wire::rules::RulesTextValidateResponse {
            valid: true,
            diagnostics: Vec::new(),
            truncated: false,
        }),
    );
    let RuleEditorEffect::Preview {
        buffer_generation,
        preview_generation,
        ..
    } = preview_editor.request_preview(sample_day_date())
    else {
        panic!("request_preview");
    };
    preview_editor.apply_preview_finished(
        buffer_generation,
        preview_generation,
        Ok(fixture_rule_preview_response(sample_day_start_utc_ms())),
    );
    let RulePreviewState::Ready(preview) = &preview_editor.session().expect("session").preview
    else {
        panic!("preview ready");
    };
    assert!(!preview.rules.is_empty());
    assert!(!preview.totals.before.categories.is_empty());
    assert!(!preview.totals.after.categories.is_empty());
    assert!(
        preview
            .samples
            .as_ref()
            .expect("sample table")
            .rows
            .iter()
            .any(|sample| matches!(
                &sample.after,
                wire::rules::RulePreviewOutput::Extraction { extraction }
                    if extraction == &wire::query::TitleExtraction::default()
            ))
    );

    // Paste import targeting replace existing.
    let mut import = RuleImport::new();
    import.open();
    let _ = import.set_text(fixture_rule_editor_valid_text(), page.tree());
    assert!(matches!(
        import.session().expect("import session").target,
        ImportTarget::Resolved(ref plan)
            if plan.key == PREVIEW_USER_SET_KEY
                && plan.action
                    == ImportAction::Replace {
                        base_version: PREVIEW_USER_SET_VERSION
                    }
    ));

    // Four visible applications and three protected applications render as five rows.
    let mut queue = UnclassifiedQueue::new();
    let UnclassifiedEffect::Query {
        range, generation, ..
    } = queue.open(sample_day_date())
    else {
        panic!("open unclassified");
    };
    queue.apply_loaded(generation, range, Ok(fixture_unclassified_response()));
    assert_eq!(queue.group_by(), wire::query::UnclassifiedGroupBy::App);
    let LoadState::Ready(list) = queue.state() else {
        panic!("unclassified ready");
    };
    assert_eq!(list.items.len(), 7);
    let hidden: Vec<_> = list
        .items
        .iter()
        .filter(|row| row.label == UnclassifiedEntityLabel::HiddenApp)
        .collect();
    assert_eq!(hidden.len(), 3);
    assert_eq!(
        hidden.iter().map(|row| row.active_ms).sum::<i64>(),
        12 * MINUTE_MS
    );

    assert!(!list.truncated);
    assert!(
        list.items
            .iter()
            .any(|row| row.label == UnclassifiedEntityLabel::HiddenApp)
    );

    // Progress preview: unclassified tab loading with 120/365 progress.
    let mut loading_queue = UnclassifiedQueue::new();
    let UnclassifiedEffect::Query { generation, .. } = loading_queue.open(sample_day_date()) else {
        panic!("open unclassified for progress preview");
    };
    assert_eq!(
        loading_queue.apply_progress(
            generation,
            quartz_protocol::Progress {
                id: quartz_protocol::RequestId(0),
                done: PREVIEW_PROGRESS_DONE,
                total: PREVIEW_PROGRESS_TOTAL,
                unclassified: Some(Box::new(fixture_unclassified_response())),
            },
        ),
        ProgressUpdate::Applied
    );
    assert!(matches!(loading_queue.state(), LoadState::Loading));
    assert_eq!(loading_queue.partial(), Some(list));
    assert_eq!(
        loading_queue.progress(),
        LoadProgress::Counting {
            done: PREVIEW_PROGRESS_DONE,
            total: PREVIEW_PROGRESS_TOTAL,
        }
    );
}

#[test]
fn m4_today_annotations_editor_and_timeline_fixtures_satisfy_invariants() {
    let day = sample_live_day();
    let ctx = day.live_time_context().expect("live day time context");
    let segment = day
        .segment(CLASSIFY_SEGMENT_ID)
        .expect("classify segment present");
    assert_eq!(
        segment.span,
        TimeSpan::new(TimeOfDay::hm(16, 12), TimeOfDay::hm(16, 27))
    );
    let details = fixture_selected_segment_details(&day);
    let PanelContent::Live(panel) = details.content else {
        panic!("live details fixture");
    };
    let DetailPhase::Ready(data) = panel.phase else {
        panic!("ready browser details");
    };
    let interval = data.intervals.first().expect("browser interval");
    assert_eq!(interval.app.as_deref(), Some("Microsoft Edge"));
    assert_eq!(
        interval.domain,
        Some(crate::model::RankLabel::Visible("github.com".into()))
    );

    let catalog = CategoryCatalog::from_protocol(fixture_categories_response()).expect("catalog");
    let mut annotations = AnnotationEditor::new();
    let _ = annotations.set_day_context(Some(ctx.clone()), crate::model::PageVisibility::Hidden);
    let AnnotationEditorEffect::Query {
        date, generation, ..
    } = annotations.load_if_needed()
    else {
        panic!("open annotations");
    };
    annotations.apply_loaded(
        generation,
        date,
        Ok(fixture_annotations_response(ctx.bounds.start)),
    );
    let list = annotations.list().expect("annotations list ready");
    assert_eq!(list.items.len(), 3);
    let lunch = list
        .items
        .iter()
        .find(|item| item.kind == wire::annotations::AnnotationKind::OfflineActivity)
        .expect("offline activity");
    assert_eq!(
        ctx.format_endpoint_hm(lunch.range.start, crate::model::EndpointRole::Start),
        "12:08"
    );
    assert_eq!(
        ctx.format_endpoint_hm(lunch.range.end, crate::model::EndpointRole::End),
        "12:52"
    );
    assert!(list.items.iter().all(|row| {
        row.category.as_ref().is_none_or(|cat| {
            resolve_annotation_category(cat, Some(&catalog)) != AnnotationCategoryDisplay::Missing
        })
    }));

    annotations.open_create(
        UtcRange {
            start: ctx.bounds.start + 14 * HOUR_MS,
            end: ctx.bounds.start + 14 * HOUR_MS + 45 * MINUTE_MS,
        },
        Some(parse_uuid(CAT_DEV_UUID)),
    );
    annotations.set_end_input("13:30".to_owned());
    assert_eq!(annotations.submit(|| None), AnnotationEditorEffect::None);
    assert_eq!(
        annotations.draft().and_then(|draft| draft.validation_error),
        Some(ValidateAnnotationDraftError::Time {
            source: ValidateAnnotationTimeError::EndNotAfterStart,
        })
    );
}

#[test]
fn week_preview_fixtures_include_zero_activity_day_future_day_and_loading_progress() {
    use crate::model::{WEEK_DAY_COUNT, WeekDayKind, WeekLoadState, WeekPage};

    let catalog = CategoryCatalog::from_protocol(fixture_categories_response()).expect("catalog");
    let week_start =
        crate::model::week::week_start_for(sample_day_date(), jiff::civil::Weekday::Monday)
            .expect("week start");
    let today = week_start
        .checked_add(jiff::ToSpan::days(PREVIEW_WEEK_TODAY_OFFSET))
        .expect("preview today");

    let mut week = WeekPage::new();
    let WeekEffect::Query {
        week_start: query_start,
        generation,
        ..
    } = week.open(today, jiff::civil::Weekday::Monday)
    else {
        panic!("opening week emits query");
    };
    assert_eq!(
        week.apply_loaded(
            generation,
            query_start,
            today,
            Ok(fixture_week_range_response(query_start)),
            Some(&catalog),
        ),
        WeekEffect::None
    );
    let WeekLoadState::Ready(data) = week.state() else {
        panic!("week fixture ready");
    };
    assert_eq!(data.days.len(), WEEK_DAY_COUNT);
    assert_eq!(today, jiff::civil::date(2026, 11, 21));
    assert_eq!(
        data.days.first().expect("Monday").active,
        std::time::Duration::from_secs(447 * 60)
    );
    assert_eq!(
        data.total_active,
        std::time::Duration::from_secs((32 * 60 + 3) * 60)
    );
    let zero_day = data.days.get(2).expect("zero-activity day");
    assert_eq!(zero_day.kind, WeekDayKind::Observed);
    assert!(zero_day.active.is_zero());
    assert_eq!(zero_day.focus_share, None);
    assert_eq!(zero_day.distraction_share, None);

    let future_day = data.days.get(6).expect("future day");
    assert_eq!(future_day.kind, WeekDayKind::Future);
    assert!(future_day.active.is_zero());
    assert_eq!(future_day.focus_share, None);

    let mut loading = WeekPage::new();
    let WeekEffect::Query { generation, .. } = loading.open(today, jiff::civil::Weekday::Monday)
    else {
        panic!("opening loading week emits query");
    };
    assert_eq!(
        loading.apply_progress(
            generation,
            QueryProgress {
                done: PREVIEW_WEEK_PROGRESS_DONE,
                total: PREVIEW_WEEK_PROGRESS_TOTAL,
            },
        ),
        ProgressUpdate::Applied
    );
    assert!(matches!(loading.state(), WeekLoadState::Loading));
    assert_eq!(
        loading.progress(),
        LoadProgress::Counting {
            done: PREVIEW_WEEK_PROGRESS_DONE,
            total: PREVIEW_WEEK_PROGRESS_TOTAL,
        }
    );
}

#[test]
fn settings_load_failure_fixture_has_no_cached_values() {
    let page = fixture_settings_load_failed();
    assert!(matches!(
        page.state(),
        crate::model::SettingsLoadState::Failed(_)
    ));
    assert!(page.values().is_none());
    assert!(page.general_error().is_none());
}

#[test]
fn settings_selfreg_fixture_has_sources_hotkeys_and_pending_badge() {
    for language in [
        quartz_i18n::Language::SimplifiedChinese,
        quartz_i18n::Language::English,
    ] {
        let card =
            fixture_selfreg_settings(Formatter::new(language)).expect("valid self-control fixture");
        assert!(card.enabled());
        assert!(!card.loading);
        let source = card.sources.first().expect("external source");
        assert_eq!(source.generation.0, 2);
        assert_eq!(source.rate.max_requests.get(), 6);
        assert!(
            source
                .scopes
                .objects
                .iter()
                .all(|id| card.objects.iter().any(|(object, _)| object == id))
        );
        let values = card.values.expect("settings");
        assert!(
            wire::settings::HotkeyAction::ALL
                .into_iter()
                .all(|action| values.hotkeys.binding(action).is_some())
        );
    }
    let snapshot = fixture_selfreg_snapshot().expect("valid sidebar fixture");
    assert!(snapshot.enabled);
    assert_eq!(snapshot.pending_count, 2);
}

#[test]
fn settings_data_delete_confirm_and_about_fixtures_satisfy_invariants() {
    use crate::model::{
        CoreStatusLoadState, DataInfoLoadState, DeleteRangeConfirm, SettingsEffect, SettingsPage,
    };

    let mut page = SettingsPage::new();
    let SettingsEffect::LoadDataInfo { generation } = page.load_data_info() else {
        panic!("load_data_info emits LoadDataInfo");
    };
    page.apply_data_info_loaded(generation, Ok(fixture_data_info_response()));
    let DataInfoLoadState::Ready(info) = page.data_info() else {
        panic!("fixture data info ready");
    };
    assert_eq!(info.backups.len(), 3);
    assert!(!info.logs_path.is_empty());

    let today = sample_day_date();
    page.set_delete_start(jiff::civil::date(2026, 11, 10), today);
    page.set_delete_end(jiff::civil::date(2026, 11, 14), today);
    page.request_delete_range(today);
    assert!(matches!(
        page.delete_confirm(),
        DeleteRangeConfirm::Pending(range) if range.days == 5
    ));

    let SettingsEffect::LoadCoreStatus { generation } = page.load_core_status() else {
        panic!("load_core_status emits LoadCoreStatus");
    };
    page.apply_core_status_loaded(generation, Ok(fixture_core_status_response()));
    let CoreStatusLoadState::Ready(status) = page.core_status() else {
        panic!("fixture core status ready");
    };
    assert!(status.recording);
    assert_eq!(status.core_version.0, env!("CARGO_PKG_VERSION"));

    let SettingsEffect::LoadBrowserHosts { generation } = page.load_browser_hosts() else {
        panic!("load_browser_hosts emits LoadBrowserHosts");
    };
    page.apply_browser_hosts_loaded(generation, Ok(fixture_browser_hosts_response()));
    let crate::model::BrowserHostsLoadState::Ready(hosts) = page.browser_hosts() else {
        panic!("fixture browser hosts ready");
    };
    let browsers: Vec<_> = hosts.iter().map(|host| host.browser).collect();
    assert_eq!(
        browsers,
        [
            wire::browser::BrowserKind::Chrome,
            wire::browser::BrowserKind::Edge,
            wire::browser::BrowserKind::Firefox
        ]
    );
}

#[test]
fn today_selection_and_context_share_the_normal_fixture() {
    use crate::model::{BuiltinCategory, CategoryName, RankingKind};
    let normal = crate::model::preview::sample::SampleDay::new().day;
    let interactive = sample_live_day();
    assert_eq!(normal.main_track(), interactive.main_track());
    assert_eq!(normal.hourly(), interactive.hourly());
    assert_eq!(normal.category_totals(), interactive.category_totals());
    assert_eq!(
        interactive
            .live_time_context()
            .expect("interactive context")
            .date,
        normal.date()
    );
    let overview = today_overview(&interactive).expect("overview");
    assert_eq!(
        overview.summary.active,
        std::time::Duration::from_secs(447 * 60)
    );
    assert_eq!(overview.categories.len(), 5);
    assert!(
        !overview
            .categories
            .iter()
            .any(|part| interactive.category(part.category).name
                == CategoryName::Builtin(BuiltinCategory::Learning))
    );
    let names: Vec<_> = interactive
        .lanes()
        .iter()
        .map(|lane| interactive.app(lane.app).name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Visual Studio Code",
            "Microsoft Edge",
            "飞书",
            "微信",
            "Windows Terminal"
        ]
    );
    assert_eq!(interactive.ranking(RankingKind::Apps).len(), 5);
    let span = TimeSpan::new(TimeOfDay::hm(10, 20), TimeOfDay::hm(11, 5));
    let parts = selection_breakdown(span).expect("design selection");
    assert_eq!(
        parts
            .iter()
            .map(|(_, duration)| duration.as_secs() / 60)
            .collect::<Vec<_>>(),
        [34, 1, 10]
    );
    let range = interactive.utc_range(span).expect("range");
    assert_eq!(interactive.span_for_utc(range), Some(span));
}

#[test]
fn today_websites_preview_fixture_satisfies_invariants() {
    use crate::model::RankLabel;
    assert_eq!(sample_live_day().websites().len(), 4);
    let day = sample_live_day_with_websites(fixture_preview_websites());
    let rows = day.websites();
    assert_eq!(rows.len(), 6);
    assert!(
        rows.iter()
            .any(|row| row.label == RankLabel::Visible("xn--mnchen-3ya.de".to_owned()))
    );
    assert!(
        rows.iter()
            .any(|row| row.label == RankLabel::BrowserInternal)
    );
    assert!(rows.iter().any(|row| row.label == RankLabel::LocalFile));
}
