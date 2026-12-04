use crate::app::shell::preview::*;

impl RulesScreen {
    pub(in crate::app::shell) fn configure_rules_scenario(
        &mut self,
        state: PreviewState,
        selected: wire::topic::LocalDate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match state {
            PreviewState::Rules => {
                self.configure_rules_preview(cx);
            }
            PreviewState::RulesCategories => {
                self.configure_rules_categories_preview(window, cx);
                self.categories.update(cx, |store, cx| {
                    store.preview_edit(
                        |model| {
                            model.close_category_editor();
                            model.begin_edit_category(&parse_uuid(CAT_RESEARCH_UUID));
                        },
                        cx,
                    )
                });
                cx.emit(RulesEvent::CategoryPanel(false));
            }
            PreviewState::RulesCategoryEdit => {
                self.load_fixture_rules_and_categories(cx);
                self.state.rules.set_active_tab(RulesTab::Categories);
                self.categories.update(cx, |store, cx| {
                    store.preview_edit(|model| model.toggle_archived_visibility(), cx)
                });
                self.categories.update(cx, |store, cx| {
                    store.preview_edit(
                        |model| model.begin_edit_category(&parse_uuid(CAT_RESEARCH_UUID)),
                        cx,
                    )
                });
                cx.emit(RulesEvent::CategoryPanel(true));
                self.categories.update(cx, |store, cx| {
                    store.sync_category_name_input("Research", String::new(), window, cx)
                });
            }
            PreviewState::RulesConflict => {
                self.configure_rules_preview(cx);
            }
            PreviewState::RulesLoadFailed => {
                self.load_fixture_rules_and_categories(cx);
                if let RulesEffect::LoadTree { generation } = self.state.rules.reload_tree() {
                    let _ = self.state.rules.apply_tree_loaded(
                        generation,
                        Err(LoadDataError::from(
                            crate::link::RequestCoreError::Disconnected,
                        )),
                    );
                }
            }
            PreviewState::RulesDetailFailed => {
                self.load_fixture_rules_and_categories(cx);
                if let RulesEffect::LoadDetail { generation, .. } = self.state.rules.open_selected()
                {
                    self.state
                        .rules
                        .apply_detail_loaded(generation, Err(LoadDataError::InvalidData));
                }
            }
            PreviewState::RuleEditor => {
                self.configure_rule_editor_preview(false, selected, cx);
            }
            PreviewState::RuleEditorPreview => {
                self.configure_rule_editor_preview(true, selected, cx);
            }
            PreviewState::RuleImport => {
                self.configure_rule_import_preview(cx);
            }
            PreviewState::Unclassified => {
                self.configure_unclassified_preview(selected, cx);
            }
            PreviewState::Progress => {
                self.configure_progress_preview(selected, cx);
            }
            _ => {}
        }
    }
    pub(in crate::app::shell) fn load_fixture_rules_and_categories(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let RulesEffect::LoadTree {
            generation: tree_generation,
        } = self.state.rules.open()
        else {
            unreachable!("opening RulesPage emits LoadTree");
        };
        self.categories.update(cx, |store, cx| {
            store.load_preview(fixture_categories_response(), cx)
        });
        let _ = self
            .state
            .rules
            .apply_tree_loaded(tree_generation, Ok(fixture_rule_tree_responses()));
        let RulesEffect::LoadDetail { generation, .. } =
            self.state.rules.select(PREVIEW_USER_SET_KEY.to_owned())
        else {
            unreachable!("selecting user rule set emits LoadDetail");
        };
        self.state
            .rules
            .apply_detail_loaded(generation, Ok(fixture_user_set_detail_response()));
    }

    pub(in crate::app::shell) fn configure_rules_preview(&mut self, cx: &mut Context<Self>) {
        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::RuleSets);
    }

    pub(in crate::app::shell) fn configure_rules_categories_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.context.read(cx).clone();

        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::Categories);
        self.categories.update(cx, |store, cx| {
            store.preview_edit(|model| model.toggle_archived_visibility(), cx)
        });
        self.categories.update(cx, |store, cx| {
            store.preview_edit(
                |model| model.begin_create_category(parse_uuid(CAT_NEW_UUID)),
                cx,
            )
        });
        cx.emit(RulesEvent::CategoryPanel(true));
        let placeholder = shell
            .formatter
            .text(Msg::RulesCategoriesEditorNamePlaceholder);
        self.categories.update(cx, |store, cx| {
            store.sync_category_name_input("", placeholder, window, cx)
        });
    }

    pub(in crate::app::shell) fn configure_rule_editor_preview(
        &mut self,
        with_preview_results: bool,
        today: wire::topic::LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::RuleSets);
        let RuleEditorEffect::ExportText {
            generation: load_gen,
            ..
        } = self.state.rule_editor.open_edit(
            PREVIEW_USER_SET_KEY.to_owned(),
            wire::rules::RuleKind::Classification,
            PREVIEW_USER_SET_VERSION,
        )
        else {
            unreachable!("open_edit emits ExportText");
        };
        let text = if with_preview_results {
            fixture_rule_editor_valid_text()
        } else {
            fixture_rule_editor_invalid_text()
        };
        let RuleEditorEffect::Validate {
            generation: val_gen,
            ..
        } = self.state.rule_editor.apply_export_loaded(
            load_gen,
            Ok(wire::rules::RulesTextExportResponse {
                text,
                versions: wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned()),
            }),
        )
        else {
            unreachable!("apply_export_loaded emits Validate");
        };
        if with_preview_results {
            self.state.rule_editor.apply_validation_finished(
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
            } = self.state.rule_editor.request_preview(today)
            else {
                unreachable!("validated rule editor emits Preview");
            };
            self.state.rule_editor.apply_preview_finished(
                buffer_generation,
                preview_generation,
                Ok(fixture_rule_preview_response(sample_day_start_utc_ms())),
            );
        } else {
            self.state.rule_editor.apply_validation_finished(
                val_gen,
                Ok(wire::rules::RulesTextValidateResponse {
                    valid: false,
                    diagnostics: vec![wire::rules::RuleDiagnostic {
                        code: "E-RULE-FIELD".to_owned(),
                        path: "rule[0].when[0].field".to_owned(),
                        location: Some(wire::rules::RuleDiagnosticLocation {
                            line: 16,
                            column: 13,
                        }),
                        params: BTreeMap::from([("field".to_owned(), "web.domian".to_owned())]),
                    }],
                    truncated: false,
                }),
            );
        }
        self.state.rule_editor.omit_sample_table();
        self.state.rule_editor_text_input.mark_dirty();
    }

    pub(in crate::app::shell) fn configure_rule_import_preview(&mut self, cx: &mut Context<Self>) {
        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::RuleSets);
        self.state.rule_import.open();
        let RuleImportEffect::ScheduleValidate { generation } = self
            .state
            .rule_import
            .set_text(fixture_rule_editor_valid_text(), self.state.rules.tree())
        else {
            unreachable!("pasted rule set with valid key schedules validation");
        };
        let RuleImportEffect::Validate { generation, .. } =
            self.state.rule_import.trigger_validate(generation)
        else {
            unreachable!("trigger_validate emits Validate");
        };
        self.state.rule_import.apply_validation_finished(
            generation,
            Ok(wire::rules::RulesTextValidateResponse {
                valid: true,
                diagnostics: Vec::new(),
                truncated: false,
            }),
        );
        self.state.rule_import_text_input.mark_dirty();
    }

    pub(in crate::app::shell) fn configure_unclassified_preview(
        &mut self,
        today: wire::topic::LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::Unclassified);
        let _ = self
            .state
            .unclassified
            .set_group_by(wire::query::UnclassifiedGroupBy::Website, today);
        let UnclassifiedEffect::Query {
            range, generation, ..
        } = self.state.unclassified.open(today)
        else {
            unreachable!("opening UnclassifiedQueue emits Query");
        };
        self.state.unclassified.apply_loaded(
            generation,
            range,
            Ok(fixture_unclassified_website_response()),
        );
        self.state.unclassified_search_input.mark_dirty();
    }

    pub(in crate::app::shell) fn configure_progress_preview(
        &mut self,
        today: wire::topic::LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::Unclassified);
        let UnclassifiedEffect::Query { generation, .. } = self.state.unclassified.open(today)
        else {
            unreachable!("opening UnclassifiedQueue emits Query");
        };
        let _ = self.state.unclassified.apply_progress(
            generation,
            quartz_protocol::Progress {
                id: quartz_protocol::RequestId(0),
                done: PREVIEW_PROGRESS_DONE,
                total: PREVIEW_PROGRESS_TOTAL,
                unclassified: Some(Box::new(fixture_unclassified_response())),
            },
        );
        self.state.unclassified_search_input.mark_dirty();
    }
}

impl RulesScreen {
    pub(in crate::app::shell) fn prepare_preview(
        &mut self,
        state: PreviewState,
        preview_scroll: Option<gpui_kit::ScrollHandle>,
        cx: &mut Context<Self>,
    ) {
        self.state.rule_editor.stale_notice = (state == PreviewState::RulesConflict)
            .then_some(crate::model::StaleNotice { current_version: 4 });
        self.preview_scroll = preview_scroll;
        cx.notify();
    }
}

impl RulesScreen {
    pub(in crate::app::shell) fn apply_preview_scenario(
        &mut self,
        state: PreviewState,
        selected: wire::topic::LocalDate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.configure_rules_scenario(state, selected, window, cx)
    }
}
