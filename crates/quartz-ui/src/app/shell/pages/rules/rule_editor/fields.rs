use super::*;

impl RuleEditorPanel {
    pub(in crate::app::shell::pages::rules) fn render_editor_header(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        session: &RuleEditorSession,
        cx: &Context<RulesScreen>,
    ) -> Div {
        let shell_formatter = view.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;
        let busy = session.saving == MutationActivity::Busy;
        let title = match &session.mode {
            RuleEditorMode::EditExisting { key, .. } => shell_formatter.text_with(
                Msg::RulesEditorTitleEdit,
                &[Arg::Name.with(
                    view.rules
                        .tree()
                        .and_then(|tree| tree.find(key))
                        .map_or(key.as_str(), |node| node.name.as_str()),
                )],
            ),
            RuleEditorMode::CreateNew { .. } => shell_formatter.text(Msg::RulesEditorTitleNew),
        };

        let close_btn = if busy {
            ui.disabled_button(
                "rule-editor-close",
                Density::Compact,
                ButtonContent::Icon(IconName::ArrowLeft),
            )
        } else {
            ui.subtle_button(
                "rule-editor-close",
                Density::Compact,
                ButtonContent::Icon(IconName::ArrowLeft),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.request_close_rule_editor(cx);
            }))
        };

        div()
            .flex()
            .items_center()
            .gap(space.s)
            .child(close_btn)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .child(
                        div()
                            .ramp(ui, Ramp::Subtitle)
                            .text_color(palette.text_primary)
                            .child(title),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_secondary)
                            .child(shell_formatter.text(Msg::RulesEditorFormat)),
                    ),
            )
    }

    pub(in crate::app::shell::pages::rules) fn render_editor_notices(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        session: &RuleEditorSession,
        cx: &Context<RulesScreen>,
    ) -> Vec<AnyElement> {
        let shell_formatter = view.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let mut notices = Vec::new();

        if matches!(session.leave_confirm, LeaveConfirmation::Pending { .. }) {
            let colors = ui.info_bar_colors(InfoBarStyle::Critical);
            notices.push(
                ui.card()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(space.s)
                    .p(space.m)
                    .bg(colors.background)
                    .border_color(colors.border)
                    .text_color(colors.foreground)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(space.s)
                            .flex_1()
                            .min_w(px(0.))
                            .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                            .child(
                                div()
                                    .ramp(ui, Ramp::BodyStrong)
                                    .child(shell_formatter.text(Msg::RulesEditorUnsavedPrompt)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(space.s)
                            .child(
                                ui.accent_button(
                                    "rule-editor-unsaved-discard",
                                    Density::Compact,
                                    ButtonContent::Label(
                                        shell_formatter.text(Msg::RulesEditorUnsavedDiscard),
                                    ),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.confirm_leave_rule_editor(cx);
                                    },
                                )),
                            )
                            .child(
                                ui.button(
                                    "rule-editor-unsaved-stay",
                                    Density::Compact,
                                    ButtonContent::Label(
                                        shell_formatter.text(Msg::RulesEditorUnsavedStay),
                                    ),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.cancel_leave_rule_editor(cx);
                                    },
                                )),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if let Some(error) = &session.save_error {
            let msg = match error.code() {
                LoadDataErrorCode::Protocol(ErrorKind::RuleSetReadOnly { .. }) => {
                    Msg::RulesMutationFailedReadonly
                }
                LoadDataErrorCode::Protocol(ErrorKind::RuleSetIdentity {
                    field: RuleSetIdentityField::Kind,
                    ..
                }) => Msg::RulesEditorSaveFailedIdentityKind,
                LoadDataErrorCode::Protocol(ErrorKind::RuleSetIdentity {
                    field: RuleSetIdentityField::Parent,
                    ..
                }) => Msg::RulesEditorSaveFailedIdentityParent,
                LoadDataErrorCode::Protocol(ErrorKind::Busy) => Msg::DayBusy,
                _ => Msg::RulesEditorSaveFailedGeneric,
            };
            let colors = ui.info_bar_colors(InfoBarStyle::Critical);
            notices.push(
                ui.card()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(space.s)
                    .p(space.m)
                    .bg(colors.background)
                    .border_color(colors.border)
                    .text_color(colors.foreground)
                    .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(space.xxs)
                            .child(div().ramp(ui, Ramp::Body).child(shell_formatter.text(msg)))
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .font(ui.mono_font())
                                    .text_color(colors.secondary)
                                    .child(error.code().to_string()),
                            ),
                    )
                    .into_any_element(),
            );
        }

        notices
    }

    pub(in crate::app::shell::pages::rules) fn render_editor_load_failed(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        error: &LoadDataError,
        cx: &Context<RulesScreen>,
    ) -> Div {
        let shell_formatter = view.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        div()
            .flex()
            .flex_col()
            .gap(space.s)
            .p(space.s)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(space.s)
                    .child(ui.icon(
                        IconName::TriangleAlert,
                        Density::Standard,
                        ui.palette.status_caution,
                    ))
                    .child(
                        div()
                            .ramp(ui, Ramp::Body)
                            .text_color(ui.palette.text_primary)
                            .child(shell_formatter.text(if error.is_busy() {
                                Msg::DayBusy
                            } else {
                                Msg::RulesEditorLoadFailed
                            })),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .font(ui.mono_font())
                    .text_color(ui.palette.text_tertiary)
                    .child(error.code().to_string()),
            )
            .child(
                div().child(
                    ui.button(
                        "rule-editor-retry-load",
                        Density::Compact,
                        ButtonContent::Label(shell_formatter.text(Msg::RetryDay)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.retry_rule_editor_load(cx))),
                ),
            )
    }

    pub(in crate::app::shell::pages::rules) fn render_editor_ready_body(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        session: &RuleEditorSession,
        cx: &Context<RulesScreen>,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let busy = session.saving == MutationActivity::Busy;

        let create_fields = match &session.mode {
            RuleEditorMode::CreateNew {
                key,
                kind,
                parent,
                key_error,
                ..
            } => Some(self.render_create_metadata_fields(
                view,
                ui,
                key,
                *kind,
                parent.as_deref(),
                *key_error,
                busy,
                cx,
            )),
            RuleEditorMode::EditExisting { .. } => None,
        };

        let append_fields = session
            .prefill
            .is_some()
            .then(|| Self::render_append_target_fields(view, ui, session, busy, cx))
            .flatten();

        let text_control = match &self.text_input.state {
            Some(editor_state) => Editor::new(editor_state)
                .px(px(0.))
                .py(space.xs)
                .ramp(ui, Ramp::Body)
                .h(px(EDITOR_TEXTAREA_HEIGHT) * ui.text_scale.for_gpui())
                .font(ui.mono_font())
                .disabled(busy)
                .into_any_element(),
            None => div()
                .w_full()
                .h(px(EDITOR_TEXTAREA_HEIGHT) * ui.text_scale.for_gpui())
                .p(space.s)
                .rounded(ui.metrics.radius.control)
                .bg(palette.fill_card_secondary)
                .border_1()
                .border_color(palette.stroke_control)
                .font(ui.mono_font())
                .ramp(ui, Ramp::Caption)
                .text_color(palette.text_secondary)
                .child(session.text().to_owned())
                .into_any_element(),
        };
        let text_control = div()
            .relative()
            .w_full()
            .h(px(EDITOR_TEXTAREA_HEIGHT) * ui.text_scale.for_gpui())
            .min_h(px(EDITOR_TEXTAREA_HEIGHT) * ui.text_scale.for_gpui())
            .flex_shrink_0()
            .child(text_control)
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(EDITOR_FOCUS_BORDER_HEIGHT))
                    .bg(palette.accent_fill),
            );

        let kind = match &session.mode {
            RuleEditorMode::EditExisting { kind, .. } | RuleEditorMode::CreateNew { kind, .. } => {
                *kind
            }
        };
        let category_section =
            matches!(kind, quartz_schema::rules::AuthoredRuleKind::Classification)
                .then(|| Self::render_category_references(view, ui, cx))
                .flatten();
        let validation_section = self.render_validation_state(view, ui, &session.validation, cx);
        let action_bar = self.render_editor_action_bar(view, ui, session, cx);
        let preview_section =
            self.render_preview_state(view, ui, &session.preview, session.preview_range, cx);

        div()
            .flex()
            .flex_col()
            .gap(space.m)
            .children(append_fields)
            .children(create_fields)
            .child(text_control)
            .children(category_section)
            .child(validation_section)
            .children(preview_section)
            .child(action_bar)
    }

    /// Where a rule prefilled from an unclassified entity is saved: one of the user classification
    /// sets, or a new set. Hidden when no user classification set exists.
    fn render_append_target_fields(
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        session: &RuleEditorSession,
        busy: bool,
        cx: &Context<RulesScreen>,
    ) -> Option<Div> {
        let targets = classification_append_targets(view.rules.tree());
        if targets.is_empty() {
            return None;
        }
        let shell_formatter = view.context.env.read(cx).formatter;
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let selected = session.append_target();
        let option_button = |id: (&'static str, usize),
                             label: String,
                             target: Option<String>,
                             is_selected: bool| {
            if busy {
                ui.disabled_button(id, Density::Compact, ButtonContent::Label(label))
            } else if is_selected {
                ui.accent_button(id, Density::Compact, ButtonContent::Label(label))
            } else {
                ui.button(id, Density::Compact, ButtonContent::Label(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.retarget_prefilled_classification(target.clone(), cx);
                    }))
            }
        };
        let buttons = targets
            .into_iter()
            .enumerate()
            .map(|(index, key)| {
                let label = view
                    .rules
                    .tree()
                    .and_then(|tree| tree.find(&key))
                    .map_or_else(|| key.clone(), |node| format!("{} ({key})", node.name));
                let is_selected = selected == Some(key.as_str());
                option_button(
                    ("rule-editor-append-target", index),
                    label,
                    Some(key),
                    is_selected,
                )
            })
            .chain(std::iter::once(option_button(
                ("rule-editor-append-new", 0),
                shell_formatter.text(Msg::RulesEditorAppendNewSet),
                None,
                selected.is_none(),
            )));
        Some(
            div()
                .flex()
                .flex_col()
                .gap(space.xs)
                .p(space.m)
                .rounded(ui.metrics.radius.control)
                .bg(palette.fill_card_secondary)
                .border_1()
                .border_color(palette.stroke_card)
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(palette.text_secondary)
                        .child(shell_formatter.text(Msg::RulesEditorAppendTarget)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(space.xs)
                        .children(buttons),
                ),
        )
    }

    /// Chips for every active category with the reference to write in `category = "…"`; clicking
    /// one copies the reference.
    fn render_category_references(
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        cx: &Context<RulesScreen>,
    ) -> Option<Div> {
        let shell_formatter = view.context.env.read(cx).formatter;
        let (_, choices) = category_references(view, cx)?;
        if choices.is_empty() {
            return None;
        }
        let space = &ui.metrics.space;
        let chips = choices.into_iter().enumerate().map(|(index, choice)| {
            let text = if choice.label == choice.reference {
                choice.label
            } else {
                format!("{} · {}", choice.label, choice.reference)
            };
            let reference = choice.reference;
            ui.chip(crate::app::widgets::ChipTone::Outline, text)
                .id(("rule-category-reference", index))
                .font(ui.mono_font())
                .cursor_pointer()
                .hover(ui.subtle_hover())
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(reference.clone()));
                })
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(space.xs)
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(shell_formatter.text(Msg::RulesEditorCategoryReferences)),
                )
                .child(div().flex().flex_wrap().gap(space.xs).children(chips)),
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "renders all metadata controls for create mode from disjoint borrowed fields"
    )]
    pub(in crate::app::shell::pages::rules) fn render_create_metadata_fields(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        key: &str,
        kind: AuthoredRuleKind,
        selected_parent: Option<&str>,
        key_error: Option<ValidateRuleSetKeyError>,
        busy: bool,
        cx: &Context<RulesScreen>,
    ) -> Div {
        let shell_formatter = view.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;

        let kind_control = ui.segmented(
            "rule-editor-kind",
            [
                Segment {
                    id: "rule-editor-kind-classification",
                    label: shell_formatter.text(Msg::RulesKindClassification),
                    value: AuthoredRuleKind::Classification,
                },
                Segment {
                    id: "rule-editor-kind-extraction",
                    label: shell_formatter.text(Msg::RulesKindExtraction),
                    value: AuthoredRuleKind::Extraction,
                },
                Segment {
                    id: "rule-editor-kind-privacy",
                    label: shell_formatter.text(Msg::RulesKindPrivacy),
                    value: AuthoredRuleKind::Privacy,
                },
            ]
            .into_iter()
            .chain((kind == AuthoredRuleKind::PolicyCheck).then(|| Segment {
                id: "rule-editor-kind-policy",
                label: shell_formatter.text(Msg::PolicyRuleKind),
                value: AuthoredRuleKind::PolicyCheck,
            })),
            kind,
            |next_kind| {
                cx.listener(move |this, _, _, cx| {
                    this.set_rule_editor_kind(next_kind, cx);
                })
            },
        );

        let key_control = match (&self.key_input.state, busy) {
            (Some(input_state), false) => Input::new(input_state)
                .ramp(ui, Ramp::Body)
                .into_any_element(),
            _ => div()
                .w_full()
                .min_h(ui.metrics.density(Density::Standard).control_height)
                .px(space.s)
                .py(space.xs)
                .rounded(ui.metrics.radius.control)
                .bg(palette.fill_control_disabled)
                .border_1()
                .border_color(palette.stroke_control)
                .font(ui.mono_font())
                .ramp(ui, Ramp::Body)
                .text_color(palette.text_disabled)
                .child(key.to_owned())
                .into_any_element(),
        };

        let key_error_line = key_error.map(|error| {
            let msg = match error {
                ValidateRuleSetKeyError::Empty => Msg::RulesEditorKeyErrorEmpty,
                ValidateRuleSetKeyError::MissingUserPrefix => Msg::RulesEditorKeyErrorPrefix,
                ValidateRuleSetKeyError::MissingSlug => Msg::RulesEditorKeyErrorMissingSlug,
                ValidateRuleSetKeyError::InvalidCharacters => Msg::RulesEditorKeyErrorInvalidChars,
                ValidateRuleSetKeyError::AlreadyExists => Msg::RulesEditorKeyErrorExists,
            };
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(palette.status_critical)
                .child(shell_formatter.text(msg))
        });

        let parent_options = view
            .rules
            .tree()
            .map_or_else(Vec::new, |tree| valid_parents_for_kind(tree, kind));

        let none_selected = selected_parent.is_none();
        let none_label = shell_formatter.text(Msg::RulesEditorParentNone);
        let none_button = if busy {
            ui.disabled_button(
                "rule-editor-parent-none",
                Density::Compact,
                ButtonContent::Label(none_label),
            )
        } else if none_selected {
            ui.accent_button(
                "rule-editor-parent-none",
                Density::Compact,
                ButtonContent::Label(none_label),
            )
        } else {
            ui.button(
                "rule-editor-parent-none",
                Density::Compact,
                ButtonContent::Label(none_label),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_rule_editor_parent(None, cx);
            }))
        };

        let parent_buttons = parent_options
            .into_iter()
            .enumerate()
            .map(|(index, option)| {
                let is_selected = selected_parent == Some(option.key.as_str());
                let clamped = option.depth.min(MAX_PARENT_INDENT_DEPTH);
                let indent =
                    f32::from(u16::try_from(clamped).unwrap_or(0)) * PARENT_PICKER_INDENT_STEP;
                let suffix = match option.source {
                    RuleSetSource::Builtin => shell_formatter.text(Msg::RulesSourceBuiltin),
                    RuleSetSource::User => shell_formatter.text(Msg::RulesSourceUser),
                };
                let label = format!("{} ({suffix})", option.key);
                let parent_key = option.key;
                let button = if busy {
                    ui.disabled_button(
                        ("rule-editor-parent-opt", index),
                        Density::Compact,
                        ButtonContent::Label(label),
                    )
                } else if is_selected {
                    ui.accent_button(
                        ("rule-editor-parent-opt", index),
                        Density::Compact,
                        ButtonContent::Label(label),
                    )
                } else {
                    ui.button(
                        ("rule-editor-parent-opt", index),
                        Density::Compact,
                        ButtonContent::Label(label),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_rule_editor_parent(Some(parent_key.clone()), cx);
                    }))
                };
                div().pl(px(indent)).child(button)
            });

        div()
            .flex()
            .flex_col()
            .gap(space.s)
            .p(space.m)
            .rounded(ui.metrics.radius.control)
            .bg(palette.fill_card_secondary)
            .border_1()
            .border_color(palette.stroke_card)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space.xs)
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_secondary)
                            .child(shell_formatter.text(Msg::RulesEditorKindLabel)),
                    )
                    .child(kind_control),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space.xs)
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_secondary)
                            .child(shell_formatter.text(Msg::RulesEditorKeyLabel)),
                    )
                    .child(key_control)
                    .children(key_error_line),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space.xs)
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_secondary)
                            .child(shell_formatter.text(Msg::RulesEditorParentLabel)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(space.xs)
                            .child(none_button)
                            .children(parent_buttons),
                    ),
            )
    }
}
