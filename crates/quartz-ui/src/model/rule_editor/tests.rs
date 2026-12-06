#[test]
fn stale_notice_does_not_open_a_pane_and_opening_an_editor_clears_it() {
    let mut editor = RuleEditor::new();
    editor.buffer.stale_notice = Some(StaleNotice { current_version: 4 });
    assert!(!editor.is_open());
    let _ = editor.open_edit(
        "user.example".into(),
        wire::rules::AuthoredRuleKind::Classification,
        3,
    );
    assert!(editor.is_open());
    assert!(editor.buffer.stale_notice.is_none());
}

use super::*;
#[test]
fn privacy_draft_matches_selected_subject_and_requires_editor_save() {
    for (field, value) in [
        ("app.exe_name", "editor.exe"),
        ("web.domain", "example.org"),
    ] {
        let mut editor = RuleEditor::default();
        let effect = editor.open_prefilled_privacy(
            PrefilledCondition {
                field,
                op: "equals",
                value: value.into(),
            },
            "Review before saving",
            None,
        );
        assert!(matches!(effect, RuleEditorEffect::ScheduleValidate { .. }));
        let session = editor.session().expect("draft");
        assert!(session.text.contains("kind = \"privacy\""));
        assert!(
            session
                .text
                .contains(&format!("field = {}", toml_basic_string(field)))
        );
        assert!(
            session
                .text
                .contains(&format!("value = {}", toml_basic_string(value)))
        );
        assert!(session.text.contains("# Review before saving"));
        assert_eq!(session.dirty, DirtyState::Dirty);
        assert!(matches!(
            session.mode,
            RuleEditorMode::CreateNew {
                kind: wire::rules::AuthoredRuleKind::Privacy,
                ..
            }
        ));
    }
}

use quartz_pipe::CallCoreError;
use quartz_schema::{
    RuleSetVersion,
    query::QueryVersions,
    rules::{
        AuthoredRuleKind, RuleDiagnostic, RuleDiagnosticLocation, RuleSetCounts, RuleSetNode,
        RuleSetSource, RuleSetsTreeResponse, RulesPreviewResponse, RulesTextExportResponse,
        RulesTextValidateResponse,
    },
};

use crate::request::RequestCoreError;

fn sample_tree() -> RuleTree {
    let make_node = |key: &str, parent: Option<&str>, source: RuleSetSource| RuleSetNode {
        key: key.to_owned(),
        name: key.to_owned(),
        parent: parent.map(str::to_owned),
        version: 1,
        enabled: true,
        sibling_order: 0,
        source,
        counts: RuleSetCounts {
            added: 1,
            overridden: 0,
            disabled: 0,
        },
        warnings: Vec::new(),
    };
    let responses = vec![
        RuleSetsTreeResponse {
            kind: AuthoredRuleKind::Classification,
            effective_version: "c1".to_owned(),
            nodes: vec![
                make_node("builtin.classification", None, RuleSetSource::Builtin),
                make_node(
                    "user.local.classification",
                    Some("builtin.classification"),
                    RuleSetSource::User,
                ),
            ],
            versions: QueryVersions("v1".to_owned()),
            truncated: false,
        },
        RuleSetsTreeResponse {
            kind: AuthoredRuleKind::Extraction,
            effective_version: "e1".to_owned(),
            nodes: vec![make_node(
                "builtin.extraction",
                None,
                RuleSetSource::Builtin,
            )],
            versions: QueryVersions("v1".to_owned()),
            truncated: false,
        },
        RuleSetsTreeResponse {
            kind: AuthoredRuleKind::Privacy,
            effective_version: "p1".to_owned(),
            nodes: vec![make_node("builtin.privacy", None, RuleSetSource::Builtin)],
            versions: QueryVersions("v1".to_owned()),
            truncated: false,
        },
    ];
    RuleTree::from_responses(&responses).expect("valid tree")
}

fn protocol_error(kind: ErrorKind) -> LoadDataError {
    LoadDataError::from(RequestCoreError::Call {
        source: CallCoreError::Protocol { kind },
    })
}

#[test]
fn templates_for_every_rule_kind_include_set_header_key_kind_and_parent() {
    let cases = [
        (
            AuthoredRuleKind::Classification,
            "classification",
            Some("builtin.classification"),
            "category = \"builtin:development\"",
        ),
        (
            AuthoredRuleKind::Extraction,
            "extraction",
            Some("builtin.extraction"),
            "pattern =",
        ),
        (
            AuthoredRuleKind::Privacy,
            "privacy",
            Some("builtin.privacy"),
            "preset = \"title_hidden\"",
        ),
        (
            AuthoredRuleKind::Classification,
            "classification",
            None,
            "[[rule]]",
        ),
        (
            AuthoredRuleKind::PolicyCheck,
            "policy_check",
            None,
            "predicate =",
        ),
    ];
    for (kind, kind_str, parent, body_marker) in cases {
        let text = template_for_kind("user.sample", kind, parent);
        assert!(text.contains("format = \"quartz-rules/1\""));
        assert!(text.contains("[set]"));
        assert!(text.contains("key = \"user.sample\""));
        assert!(text.contains(&format!("kind = \"{kind_str}\"")));
        match parent {
            Some(parent_key) => assert!(text.contains(&format!("parent = \"{parent_key}\""))),
            None => assert!(!text.contains("parent =")),
        }
        assert!(text.contains(body_marker));
        if kind == AuthoredRuleKind::Classification {
            assert!(text.contains(
                "# { field = \"web.domain\", op = \"domain_suffix\", value = \"github.com\" },"
            ));
        }
    }

    let child = override_child_template(
        "user.override-vscode",
        AuthoredRuleKind::Classification,
        "builtin.classification",
        "builtin.classification/vscode",
    );
    assert!(child.contains("[set]"));
    assert!(child.contains("key = \"user.override-vscode\""));
    assert!(child.contains("kind = \"classification\""));
    assert!(child.contains("parent = \"builtin.classification\""));
    assert!(child.contains("[[disable]]"));
    assert!(child.contains("target = \"builtin.classification/vscode\""));
    assert!(child.contains("# [[override]]"));
}

#[test]
fn late_validation_result_for_older_buffer_generation_is_ignored() {
    let mut editor = RuleEditor::new();
    let export_effect = editor.open_edit(
        "user.tweaks".to_owned(),
        AuthoredRuleKind::Classification,
        2,
    );
    let RuleEditorEffect::ExportText {
        generation: load_gen,
        ..
    } = export_effect
    else {
        panic!("opening edit exports text");
    };
    let initial_validate = editor.apply_export_loaded(
        load_gen,
        Ok(RulesTextExportResponse {
            text: "format = \"quartz-rules/1\"\n".to_owned(),
            versions: QueryVersions("v1".to_owned()),
        }),
    );
    assert!(matches!(
        initial_validate,
        RuleEditorEffect::Validate { .. }
    ));

    let RuleEditorEffect::ScheduleValidate { generation: gen1 } =
        editor.set_text("first edit".to_owned())
    else {
        panic!("first edit schedules validation");
    };
    let RuleEditorEffect::ScheduleValidate { generation: gen2 } =
        editor.set_text("second edit".to_owned())
    else {
        panic!("second edit schedules validation");
    };
    assert_ne!(gen1, gen2);
    assert_eq!(
        editor.trigger_validate(gen1),
        RuleEditorEffect::None,
        "stale debounce timer must not validate"
    );
    assert!(matches!(
        editor.trigger_validate(gen2),
        RuleEditorEffect::Validate { generation, .. } if generation == gen2
    ));

    editor.apply_validation_finished(
        gen1,
        Ok(RulesTextValidateResponse {
            valid: true,
            diagnostics: Vec::new(),
            truncated: false,
        }),
    );
    assert!(
        matches!(
            editor.session().expect("open").validation,
            ValidationState::Validating
        ),
        "late validation for older buffer generation must be ignored"
    );

    editor.apply_validation_finished(
        gen2,
        Ok(RulesTextValidateResponse {
            valid: false,
            diagnostics: vec![RuleDiagnostic {
                code: "E-RULE-FORMAT".to_owned(),
                path: "format".to_owned(),
                location: Some(RuleDiagnosticLocation { line: 1, column: 1 }),
                params: Default::default(),
            }],
            truncated: false,
        }),
    );
    assert!(matches!(
        editor.session().expect("open").validation,
        ValidationState::Invalid {
            ref diagnostics, ..
        } if diagnostics.len() == 1
    ));
}

#[test]
fn preview_is_disabled_while_validation_diagnostics_exist() {
    let mut editor = RuleEditor::new();
    let tree = sample_tree();
    let initial = editor.open_override_child(
        "builtin.classification".to_owned(),
        AuthoredRuleKind::Classification,
        "vscode",
        "builtin.classification/vscode".to_owned(),
        Some(&tree),
    );
    let RuleEditorEffect::Validate { generation, .. } = initial else {
        panic!("override child validates immediately");
    };
    let today: LocalDate = "2026-11-26".parse().expect("date");
    assert!(!editor.can_preview(), "cannot preview while validating");

    editor.apply_validation_finished(
        generation,
        Ok(RulesTextValidateResponse {
            valid: false,
            diagnostics: vec![RuleDiagnostic {
                code: "E-RULE-FIELD".to_owned(),
                path: "rule[0].when[0].field".to_owned(),
                location: Some(RuleDiagnosticLocation { line: 8, column: 3 }),
                params: Default::default(),
            }],
            truncated: false,
        }),
    );
    assert!(!editor.can_preview(), "preview disabled with diagnostics");
    assert_eq!(editor.request_preview(today), RuleEditorEffect::None);
    assert!(!editor.can_save(), "save disabled with diagnostics");

    let RuleEditorEffect::ScheduleValidate { generation: gen2 } =
        editor.set_text(template_for_kind(
            "user.override-vscode",
            AuthoredRuleKind::Classification,
            Some("builtin.classification"),
        ))
    else {
        panic!("edit schedules validation");
    };
    let _ = editor.trigger_validate(gen2);
    editor.apply_validation_finished(
        gen2,
        Ok(RulesTextValidateResponse {
            valid: true,
            diagnostics: Vec::new(),
            truncated: false,
        }),
    );
    assert!(editor.can_preview(), "preview enabled after clean validate");

    let preview_effect = editor.request_preview(today);
    let RuleEditorEffect::Preview {
        request,
        buffer_generation,
        preview_generation,
    } = preview_effect
    else {
        panic!("preview emits RulesPreviewRequest");
    };
    assert!(request.validate_dates().is_ok());
    assert_eq!(request.start_date.to_string(), "2026-11-20");
    assert_eq!(request.end_date.to_string(), "2026-11-27");

    editor.apply_preview_finished(
        buffer_generation,
        preview_generation,
        Ok(RulesPreviewResponse {
            rules: Vec::new(),
            totals: wire::rules::RulePreviewTotals {
                before: wire::rules::RulePreviewSideTotals {
                    active_ms: 0,
                    categories: Vec::new(),
                },
                after: wire::rules::RulePreviewSideTotals {
                    active_ms: 0,
                    categories: Vec::new(),
                },
            },
            document_change_count: 0,
            further_hidden_count: 0,
            samples: Vec::new(),
            samples_truncated: false,
        }),
    );
    assert!(matches!(
        editor.session().expect("open").preview,
        PreviewState::Ready(_)
    ));
}

#[test]
fn stale_save_error_maps_to_reload_notice() {
    let mut editor = RuleEditor::new();
    let RuleEditorEffect::ExportText {
        generation: load_gen,
        ..
    } = editor.open_edit(
        "user.local.classification".to_owned(),
        AuthoredRuleKind::Classification,
        3,
    )
    else {
        panic!("open edit");
    };
    let RuleEditorEffect::Validate {
        generation: val_gen,
        ..
    } = editor.apply_export_loaded(
        load_gen,
        Ok(RulesTextExportResponse {
            text: template_for_kind(
                "user.local.classification",
                AuthoredRuleKind::Classification,
                Some("builtin.classification"),
            ),
            versions: QueryVersions("v1".to_owned()),
        }),
    )
    else {
        panic!("initial validate");
    };
    editor.apply_validation_finished(
        val_gen,
        Ok(RulesTextValidateResponse {
            valid: true,
            diagnostics: Vec::new(),
            truncated: false,
        }),
    );

    let RuleEditorEffect::Save {
        request,
        generation: save_gen,
    } = editor.submit_save(None)
    else {
        panic!("save request");
    };
    assert_eq!(request.base_version, 3);

    let outcome = editor.apply_save_finished(
        save_gen,
        Err(protocol_error(ErrorKind::RuleSetStale {
            key: "user.local.classification".to_owned(),
            current_version: RuleSetVersion(4),
        })),
    );
    assert_eq!(outcome, SaveOutcome::Failed);
    assert!(editor.is_open(), "stale save keeps editor open");
    assert_eq!(
        editor.buffer.stale_notice,
        Some(StaleNotice { current_version: 4 })
    );
    assert!(!editor.can_save(), "save blocked until reloaded");

    let RuleEditorEffect::ReloadStale {
        key,
        generation: reload_gen,
    } = editor.reload_after_stale()
    else {
        panic!("reload emits ReloadStale");
    };
    assert_eq!(key, "user.local.classification");
    let after_reload = editor.apply_stale_reloaded(
        reload_gen,
        Ok((
            4,
            RulesTextExportResponse {
                text: template_for_kind(
                    "user.local.classification",
                    AuthoredRuleKind::Classification,
                    Some("builtin.classification"),
                ),
                versions: QueryVersions("v2".to_owned()),
            },
        )),
    );
    assert!(matches!(after_reload, RuleEditorEffect::Validate { .. }));
    assert_eq!(editor.session().expect("open").base_version(), 4);
    assert_eq!(editor.buffer.stale_notice, None);
}

#[test]
fn leaving_dirty_editor_requires_inline_confirmation() {
    let mut editor = RuleEditor::new();
    let tree = sample_tree();
    editor.open_new(AuthoredRuleKind::Classification, Some(&tree));
    assert!(!editor.is_dirty());
    assert_eq!(
        editor.request_leave(LeaveTarget::CloseEditor),
        LeaveDecision::Proceed(LeaveTarget::CloseEditor)
    );
    assert!(!editor.is_open());

    editor.open_new(AuthoredRuleKind::Classification, Some(&tree));
    let _ = editor.set_text("modified rule text".to_owned());
    assert!(editor.is_dirty());
    assert_eq!(
        editor.request_leave(LeaveTarget::SelectRuleSet("builtin.privacy".to_owned())),
        LeaveDecision::NeedsConfirm
    );
    assert!(editor.is_open());
    assert_eq!(
        editor.session().expect("open").leave_confirm,
        LeaveConfirmation::Pending {
            target: LeaveTarget::SelectRuleSet("builtin.privacy".to_owned())
        }
    );

    editor.cancel_leave();
    assert_eq!(
        editor.session().expect("open").leave_confirm,
        LeaveConfirmation::Idle
    );
    assert!(editor.is_open());

    assert_eq!(
        editor.request_leave(LeaveTarget::SwitchTab(RulesTab::Categories)),
        LeaveDecision::NeedsConfirm
    );
    assert_eq!(
        editor.confirm_leave(),
        Some(LeaveTarget::SwitchTab(RulesTab::Categories))
    );
    assert!(!editor.is_open());

    editor.open_new(AuthoredRuleKind::Classification, None);
    let _ = editor.set_text("unsaved rules".into());
    assert_eq!(
        editor.request_leave(LeaveTarget::OpenNewRuleSet),
        LeaveDecision::NeedsConfirm
    );
    assert_eq!(
        editor.session().expect("dirty editor stays open").text(),
        "unsaved rules"
    );
    assert_eq!(editor.confirm_leave(), Some(LeaveTarget::OpenNewRuleSet));
    assert!(!editor.is_open());
}

#[test]
fn new_rule_set_key_must_start_with_user_prefix_and_be_non_empty() {
    let tree = sample_tree();
    assert_eq!(
        validate_new_set_key("", Some(&tree)),
        Err(ValidateRuleSetKeyError::Empty)
    );
    assert_eq!(
        validate_new_set_key("   ", Some(&tree)),
        Err(ValidateRuleSetKeyError::Empty)
    );
    assert_eq!(
        validate_new_set_key("builtin.custom", Some(&tree)),
        Err(ValidateRuleSetKeyError::MissingUserPrefix)
    );
    assert_eq!(
        validate_new_set_key("custom.rules", Some(&tree)),
        Err(ValidateRuleSetKeyError::MissingUserPrefix)
    );
    assert_eq!(
        validate_new_set_key("user.", Some(&tree)),
        Err(ValidateRuleSetKeyError::MissingSlug)
    );
    assert_eq!(
        validate_new_set_key("user.MyRules", Some(&tree)),
        Err(ValidateRuleSetKeyError::InvalidCharacters)
    );
    assert_eq!(
        validate_new_set_key("user.has space", Some(&tree)),
        Err(ValidateRuleSetKeyError::InvalidCharacters)
    );
    assert_eq!(
        validate_new_set_key("user.local.classification", Some(&tree)),
        Err(ValidateRuleSetKeyError::AlreadyExists)
    );
    assert_eq!(
        validate_new_set_key("user.study-sites_1", Some(&tree)),
        Ok("user.study-sites_1".to_owned())
    );
}

#[test]
fn create_mode_parent_picker_and_save_flow_work_with_base_version_zero() {
    let tree = sample_tree();
    let parents = valid_parents_for_kind(&tree, AuthoredRuleKind::Classification);
    assert_eq!(parents.len(), 2);
    assert_eq!(parents.first().expect("root parent").depth, 0);
    assert!(parents.iter().all(|p| p.key.contains("classification")));
    assert!(VALIDATE_DEBOUNCE_DELAY > Duration::ZERO);

    let mut editor = RuleEditor::new();
    editor.open_new(AuthoredRuleKind::Classification, Some(&tree));
    assert_eq!(
        editor.submit_save(Some(&tree)),
        RuleEditorEffect::None,
        "default user. key without slug cannot save"
    );
    let _ = editor.set_new_kind(AuthoredRuleKind::Privacy, Some(&tree));
    let _ = editor.set_new_parent(Some("builtin.privacy".to_owned()), Some(&tree));
    let _ = editor.set_new_parent(Some("builtin.classification".to_owned()), Some(&tree));
    assert!(matches!(
        editor.session().expect("open").mode,
        RuleEditorMode::CreateNew {
            parent: Some(ref parent_key),
            ..
        } if parent_key == "builtin.privacy"
    ));
    let _ = editor.set_new_key("user.my-privacy".to_owned(), Some(&tree));
    assert!(
        editor
            .session()
            .expect("open")
            .text()
            .contains("key = \"user.my-privacy\"")
    );
    let RuleEditorEffect::Save {
        request,
        generation,
    } = editor.submit_save(Some(&tree))
    else {
        panic!("valid new key emits save with base_version 0");
    };
    assert_eq!(request.key, "user.my-privacy");
    assert_eq!(request.base_version, 0);
    let outcome = editor.apply_save_finished(
        generation,
        Ok(wire::rules::RuleSetsWriteResponse {
            sets: vec![wire::rules::MutatedRuleSet {
                key: "user.my-privacy".to_owned(),
                version: 1,
                deleted: false,
            }],
            versions: QueryVersions("v2".to_owned()),
        }),
    );
    assert_eq!(
        outcome,
        SaveOutcome::Saved {
            key: "user.my-privacy".to_owned()
        }
    );
    assert!(!editor.is_open());
}

#[test]
fn debug_output_redacts_rule_text_and_diagnostic_codes_map_exhaustively() {
    let mut editor = RuleEditor::new();
    editor.open_new(AuthoredRuleKind::Privacy, None);
    let _ = editor.set_text("SECRET_RULE_MARKER".to_owned());
    let rendered = format!("{editor:?}");
    assert!(!rendered.contains("SECRET_RULE_MARKER"));
    assert!(rendered.contains("[redacted]"));

    assert_eq!(
        DiagnosticCodeKind::parse("E-RULE-FORMAT"),
        DiagnosticCodeKind::Format
    );
    assert_eq!(
        DiagnosticCodeKind::parse("E-RULE-DUP"),
        DiagnosticCodeKind::Dup
    );
    assert_eq!(
        DiagnosticCodeKind::parse("E-RULE-FUTURE"),
        DiagnosticCodeKind::Unknown
    );
}

#[test]
fn retry_load_and_export_failure_recover_cleanly() {
    let mut editor = RuleEditor::new();
    let RuleEditorEffect::ExportText { generation, .. } = editor.open_edit(
        "user.tweaks".to_owned(),
        AuthoredRuleKind::Classification,
        1,
    ) else {
        panic!("export");
    };
    let _ = editor.apply_export_loaded(generation, Err(LoadDataError::InvalidData));
    assert!(matches!(
        editor.session().expect("open").load_state,
        EditorLoadState::Failed(_)
    ));
    assert!(matches!(
        editor.retry_load(),
        RuleEditorEffect::ExportText { .. }
    ));
}

#[test]
fn superseded_buffer_or_preview_generation_drops_preview_progress() {
    let mut editor = RuleEditor::new();
    let tree = sample_tree();
    let initial = editor.open_override_child(
        "builtin.classification".to_owned(),
        AuthoredRuleKind::Classification,
        "vscode",
        "builtin.classification/vscode".to_owned(),
        Some(&tree),
    );
    let RuleEditorEffect::Validate { generation, .. } = initial else {
        panic!("override child validates immediately");
    };
    editor.apply_validation_finished(
        generation,
        Ok(RulesTextValidateResponse {
            valid: true,
            diagnostics: Vec::new(),
            truncated: false,
        }),
    );
    let today: LocalDate = "2026-11-26".parse().expect("date");
    let RuleEditorEffect::Preview {
        buffer_generation,
        preview_generation,
        ..
    } = editor.request_preview(today)
    else {
        panic!("request_preview emits Preview");
    };
    assert_eq!(
        editor.apply_preview_progress(
            buffer_generation,
            preview_generation,
            QueryProgress { done: 3, total: 7 },
        ),
        ProgressUpdate::Applied
    );
    assert!(matches!(
        editor.session().expect("open").preview,
        PreviewState::Loading(LoadProgress::Counting { done: 3, total: 7 })
    ));

    let _ = editor.set_text("edited buffer".to_owned());
    assert_eq!(
        editor.apply_preview_progress(
            buffer_generation,
            preview_generation,
            QueryProgress { done: 5, total: 7 },
        ),
        ProgressUpdate::Ignored
    );
    assert!(matches!(
        editor.session().expect("open").preview,
        PreviewState::Idle
    ));
}

fn code_prefill() -> ClassificationRulePrefill {
    ClassificationRulePrefill {
        slug_hint: "Code.exe".to_owned(),
        rule_label: "Code".to_owned(),
        conditions: vec![PrefilledCondition {
            field: "app.exe_name",
            op: "equals",
            value: "code.exe".to_owned(),
        }],
    }
}

#[test]
fn prefilled_rules_append_to_the_user_classification_set_with_a_unique_id() {
    let tree = sample_tree();
    let mut editor = RuleEditor::new();
    let RuleEditorEffect::ExportText { key, generation } =
        editor.open_prefilled_classification(code_prefill(), Some(&tree))
    else {
        panic!("an existing user classification set is loaded for appending");
    };
    assert_eq!(key, "user.local.classification");
    let existing = "format = \"quartz-rules/1\"\n\n[set]\nkey = \"user.local.classification\"\nkind = \"classification\"\nname = \"Local\"\n\n[[rule]]\nid = \"match-code-exe\"\nlabel = \"Old\"\ncategory = \"builtin:development\"\nwhen = [{ field = \"app.exe_name\", op = \"equals\", value = \"code.exe\" }]\n";
    let effect = editor.apply_export_loaded(
        generation,
        Ok(RulesTextExportResponse {
            text: existing.to_owned(),
            versions: QueryVersions("v1".to_owned()),
        }),
    );
    assert!(matches!(effect, RuleEditorEffect::Validate { .. }));
    let session = editor.session().expect("open");
    assert!(session.text().starts_with(existing.trim_end()));
    assert!(session.text().contains("id = \"match-code-exe-2\""));
    assert!(session.text().contains("value = \"code.exe\""));
    assert_eq!(session.dirty, DirtyState::Dirty);
    assert_eq!(session.append_target(), Some("user.local.classification"));
}

#[test]
fn prefilled_rules_can_move_between_a_new_set_and_an_existing_one() {
    let tree = sample_tree();
    let mut editor = RuleEditor::new();
    let _ = editor.open_prefilled_classification(code_prefill(), Some(&tree));
    let _ = editor.retarget_prefilled_classification(None, Some(&tree));
    let session = editor.session().expect("open");
    assert!(matches!(session.mode, RuleEditorMode::CreateNew { .. }));
    assert_eq!(session.append_target(), None);
    assert!(session.text().contains("value = \"code.exe\""));
    let effect =
        editor.retarget_prefilled_classification(Some("user.local.classification"), Some(&tree));
    assert!(
        matches!(effect, RuleEditorEffect::ExportText { ref key, .. } if key == "user.local.classification")
    );
    assert_eq!(
        editor.session().expect("open").append_target(),
        Some("user.local.classification")
    );
}

#[test]
fn without_user_classification_sets_a_prefilled_rule_starts_a_new_set() {
    let mut editor = RuleEditor::new();
    let _ = editor.open_prefilled_classification(code_prefill(), None);
    assert!(matches!(
        editor.session().expect("open").mode,
        RuleEditorMode::CreateNew { .. }
    ));
}
