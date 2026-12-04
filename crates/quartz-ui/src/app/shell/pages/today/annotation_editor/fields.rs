use super::*;

impl TodayScreen {
    pub(in crate::app::shell::pages::today) fn render_annotation_editor_body(
        &self,
        ui: &Widgets<'_>,
        draft: &AnnotationDraft,
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let busy = self.state.annotation_editor.mutating() == MutationActivity::Busy;
        let is_dismissed = draft.mode.kind() == wire::annotations::AnnotationKind::DismissedAway;

        let mutation_banner = draft
            .mutation_error
            .as_ref()
            .map(|notice| self.render_annotation_write_notice(ui, notice, cx));

        let kind_section = self.render_kind_field(ui, draft, busy, cx);
        let time_section = self.render_time_fields(ui, draft, busy, cx);

        let category_section =
            (!is_dismissed).then(|| self.render_category_picker(ui, draft, busy, cx));
        let label_section = (!is_dismissed).then(|| self.render_label_field(ui, draft, busy, cx));
        let note_section = (!is_dismissed).then(|| self.render_note_field(ui, draft, busy, cx));

        let delete_confirm_banner = matches!(
            draft.mode,
            AnnotationEditorMode::Edit {
                delete_confirm: DeleteConfirmState::Confirming,
                ..
            }
        )
        .then(|| self.render_delete_confirm_card(ui, busy, cx));

        div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .gap(space.l)
            .children(mutation_banner)
            .children(
                draft
                    .validation_error
                    .filter(|error| {
                        matches!(error, ValidateAnnotationDraftError::MissingDayContext)
                    })
                    .map(|error| {
                        ui.field(
                            FieldOptions {
                                error: Some(&self.format_validation_error(error, cx)),
                                ..Default::default()
                            },
                            div(),
                        )
                    }),
            )
            .child(kind_section)
            .child(time_section)
            .children(category_section)
            .children(label_section)
            .children(note_section)
            .children(delete_confirm_banner)
    }

    pub(in crate::app::shell::pages::today) fn render_kind_field(
        &self,
        ui: &Widgets<'_>,
        draft: &AnnotationDraft,
        busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let shell = self.context.read(cx).clone();

        let space = &ui.metrics.space;
        let palette = ui.palette;

        match &draft.mode {
            AnnotationEditorMode::Create { kind, .. } => {
                let control = ui.segmented_in_state(
                    "annotation-kind",
                    [
                        Segment {
                            id: "annotation-kind-category",
                            label: shell
                                .formatter
                                .text(Msg::TodayAnnotationsKindCategoryOverride),
                            value: wire::annotations::AnnotationKind::CategoryOverride,
                        },
                        Segment {
                            id: "annotation-kind-offline",
                            label: shell
                                .formatter
                                .text(Msg::TodayAnnotationsKindOfflineActivity),
                            value: wire::annotations::AnnotationKind::OfflineActivity,
                        },
                        Segment {
                            id: "annotation-kind-note",
                            label: shell.formatter.text(Msg::TodayAnnotationsKindNote),
                            value: wire::annotations::AnnotationKind::Note,
                        },
                    ],
                    *kind,
                    SegmentOptions {
                        state: if busy {
                            ControlState::Disabled
                        } else {
                            ControlState::Rest
                        },
                        ..Default::default()
                    },
                    |next_kind| {
                        cx.listener(move |this, _, _, cx| {
                            if !busy {
                                this.state.annotation_editor.set_kind(next_kind);
                                cx.notify();
                            }
                        })
                    },
                );
                ui.field(
                    FieldOptions {
                        label: Some(&shell.formatter.text(Msg::TodayAnnotationsEditorKindLabel)),
                        ..Default::default()
                    },
                    control,
                )
            }
            AnnotationEditorMode::Edit { kind, .. } => div()
                .p(space.s)
                .rounded(ui.metrics.radius.control)
                .bg(palette.fill_card_secondary)
                .border_1()
                .border_color(palette.stroke_card)
                .flex()
                .flex_wrap()
                .items_center()
                .gap(space.xs)
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(palette.text_secondary)
                        .child(shell.formatter.text(Msg::TodayAnnotationsEditorKindLabel)),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::BodyStrong)
                        .text_color(palette.text_primary)
                        .child(shell.formatter.text(annotation_kind_msg(*kind))),
                )
                .child(
                    div()
                        .px(px(BADGE_PADDING_X))
                        .py(px(BADGE_PADDING_Y))
                        .rounded(ui.metrics.radius.control)
                        .bg(palette.fill_card)
                        .border_1()
                        .border_color(palette.stroke_card)
                        .ramp(ui, Ramp::Caption)
                        .text_color(palette.text_tertiary)
                        .child(shell.formatter.text(Msg::TodayAnnotationsEditorKindFixed)),
                ),
        }
    }

    pub(in crate::app::shell::pages::today) fn render_time_fields(
        &self,
        ui: &Widgets<'_>,
        draft: &AnnotationDraft,
        busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let shell = self.context.read(cx).clone();

        let space = &ui.metrics.space;
        let palette = ui.palette;

        let original_range = match &draft.mode {
            AnnotationEditorMode::Edit { range, .. } => Some(*range),
            AnnotationEditorMode::Create { .. } => None,
        };
        let time_error = draft
            .validation_error
            .filter(|error| matches!(error, ValidateAnnotationDraftError::Time { .. }));
        let endpoint = |id, input, value: &str, boundary, role| {
            if let (EndpointBoundary::OutsideDay, Some(range)) = (boundary, original_range) {
                let value = if role == EndpointRole::Start {
                    range.start
                } else {
                    range.end
                };
                render_readonly_endpoint(ui, &self.format_outside_endpoint(value, cx))
                    .into_any_element()
            } else {
                let content = annotation_input_content(ui, input, value, busy, true);
                ui.input(
                    id,
                    InputOptions {
                        mono: true,
                        invalid: role == EndpointRole::End && time_error.is_some(),
                        state: if busy {
                            ControlState::Disabled
                        } else {
                            ControlState::Rest
                        },
                        ..Default::default()
                    },
                    content,
                )
                .w(px(88.) * ui.text_scale.for_gpui())
                .aria_label(shell.formatter.text(if role == EndpointRole::Start {
                    Msg::TodayAnnotationsEditorStartLabel
                } else {
                    Msg::TodayAnnotationsEditorEndLabel
                }))
                .into_any_element()
            }
        };
        let start_control = endpoint(
            "annotation-start",
            self.state.annotation_inputs.state.start.as_ref(),
            &draft.start_input,
            draft.start_boundary,
            EndpointRole::Start,
        );
        let end_control = endpoint(
            "annotation-end",
            self.state.annotation_inputs.state.end.as_ref(),
            &draft.end_input,
            draft.end_boundary,
            EndpointRole::End,
        );

        let start_fold = (draft.start_boundary == EndpointBoundary::InDay)
            .then(|| {
                self.state
                    .annotation_editor
                    .day_context()
                    .and_then(|ctx| {
                        ctx.fold_offsets_for_input(&draft.start_input, EndpointRole::Start)
                    })
                    .map(|(before, after)| {
                        self.render_fold_selector(
                            ui,
                            "annotation-start-fold",
                            EndpointRole::Start,
                            before,
                            after,
                            draft.start_fold,
                            busy,
                            cx,
                        )
                    })
            })
            .flatten();
        let end_fold = (draft.end_boundary == EndpointBoundary::InDay)
            .then(|| {
                self.state
                    .annotation_editor
                    .day_context()
                    .and_then(|ctx| ctx.fold_offsets_for_input(&draft.end_input, EndpointRole::End))
                    .map(|(before, after)| {
                        self.render_fold_selector(
                            ui,
                            "annotation-end-fold",
                            EndpointRole::End,
                            before,
                            after,
                            draft.end_fold,
                            busy,
                            cx,
                        )
                    })
            })
            .flatten();

        let error = time_error.map(|error| self.format_validation_error(error, cx));
        ui.field(
            FieldOptions {
                label: Some(&shell.formatter.text(Msg::TodayAnnotationsEditorTimeRange)),
                error: error.as_deref(),
                ..Default::default()
            },
            div()
                .flex()
                .items_center()
                .gap(space.s)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(space.xxs)
                        .child(start_control)
                        .children(start_fold),
                )
                .child(div().text_color(palette.text_secondary).child("–"))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(space.xxs)
                        .child(end_control)
                        .children(end_fold),
                ),
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "renders a DST fold offset selector from explicit endpoint bounds and offsets"
    )]
    pub(in crate::app::shell::pages::today) fn render_fold_selector(
        &self,
        ui: &Widgets<'_>,
        id: &'static str,
        role: EndpointRole,
        before: jiff::tz::Offset,
        after: jiff::tz::Offset,
        selected: FoldChoice,
        busy: bool,
        cx: &Context<Self>,
    ) -> crate::app::widgets::ControlDiv {
        let (earlier_id, later_id) = match role {
            EndpointRole::Start => (
                "annotation-start-fold-earlier",
                "annotation-start-fold-later",
            ),
            EndpointRole::End => ("annotation-end-fold-earlier", "annotation-end-fold-later"),
        };
        ui.segmented(
            id,
            [
                Segment {
                    id: earlier_id,
                    label: DayTimeContext::format_utc_offset(before),
                    value: FoldChoice::Earlier,
                },
                Segment {
                    id: later_id,
                    label: DayTimeContext::format_utc_offset(after),
                    value: FoldChoice::Later,
                },
            ],
            selected,
            |choice| {
                cx.listener(move |this, _, _, cx| {
                    if !busy {
                        this.state.annotation_editor.set_fold_choice(role, choice);
                        cx.notify();
                    }
                })
            },
        )
    }

    pub(in crate::app::shell::pages::today) fn render_category_picker(
        &self,
        ui: &Widgets<'_>,
        draft: &AnnotationDraft,
        busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let shell = self.context.read(cx).clone();

        let space = &ui.metrics.space;
        let palette = ui.palette;

        let (archived_note, tray) = match self.category_store().read(cx).model().categories_state()
        {
            LoadState::Loading => (
                None,
                div()
                    .p(space.s)
                    .rounded(ui.metrics.radius.control)
                    .bg(palette.bg_base)
                    .border_1()
                    .border_color(palette.stroke_card)
                    .ramp(ui, Ramp::Body)
                    .text_color(palette.text_secondary)
                    .child(
                        shell
                            .formatter
                            .text(Msg::TodayAnnotationsEditorCategoryLoading),
                    ),
            ),
            LoadState::Stale | LoadState::Failed(_) => (
                None,
                div()
                    .p(space.s)
                    .rounded(ui.metrics.radius.control)
                    .bg(palette.bg_base)
                    .border_1()
                    .border_color(palette.stroke_card)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(space.s)
                    .child(
                        div()
                            .ramp(ui, Ramp::Body)
                            .text_color(palette.text_secondary)
                            .child(shell.formatter.text(Msg::RulesCategoriesLoadFailedTitle)),
                    )
                    .child(
                        ui.button(
                            "annotation-reload-categories",
                            Density::Compact,
                            ButtonContent::Label(shell.formatter.text(Msg::RetryDay)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reload_rules_categories(cx);
                            cx.notify();
                        })),
                    ),
            ),
            LoadState::Ready(catalog) => {
                let archived_count = catalog.archived_items().len();
                let archived_note = (archived_count > 0
                    && matches!(draft.mode, AnnotationEditorMode::Edit { .. }))
                .then(|| {
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(palette.text_tertiary)
                        .child(shell.formatter.text_with(
                            Msg::TodayAnnotationsEditorCategoryArchivedNote,
                            &[Arg::Count.with(&archived_count.to_string())],
                        ))
                });
                let state = if busy {
                    ControlState::Disabled
                } else {
                    ControlState::Rest
                };
                let none_selected = draft.category.is_none();
                let none_chip = ui
                    .button_in_state(
                        "annotation-cat-none",
                        Density::Compact,
                        ButtonContent::Label(String::new()),
                        ButtonStyle::Standard,
                        state,
                    )
                    .when(none_selected, |chip| chip.border_color(palette.accent_fill))
                    .child(
                        div()
                            .size(px(10.))
                            .rounded(px(2.))
                            .border_1()
                            .border_dashed()
                            .border_color(palette.text_tertiary),
                    )
                    .child(
                        shell
                            .formatter
                            .text(Msg::TodayAnnotationsEditorCategoryNone),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !busy {
                            this.state.annotation_editor.set_category(None);
                            cx.notify();
                        }
                    }));
                let chips = catalog
                    .active_items()
                    .into_iter()
                    .enumerate()
                    .map(|(index, item)| {
                        let selected = draft.category.as_ref() == Some(&item.uuid);
                        let target_uuid = item.uuid.clone();
                        ui.button_in_state(
                            ("annotation-cat-opt", index),
                            Density::Compact,
                            ButtonContent::Label(String::new()),
                            ButtonStyle::Standard,
                            state,
                        )
                        .when(selected, |chip| chip.border_color(palette.accent_fill))
                        .child(ui.category_mark(div().size(px(10.)).rounded(px(2.)), item.color))
                        .child(shell.formatter.category_name(&item.display_name))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !busy {
                                this.state
                                    .annotation_editor
                                    .set_category(Some(target_uuid.clone()));
                                cx.notify();
                            }
                        }))
                    });

                let tray = div()
                    .flex()
                    .flex_wrap()
                    .gap(space.xs)
                    .child(none_chip)
                    .children(chips);
                (archived_note, tray)
            }
        };

        let error = draft
            .validation_error
            .filter(|error| matches!(error, ValidateAnnotationDraftError::CategoryRequired))
            .map(|error| self.format_validation_error(error, cx));
        ui.field(
            FieldOptions {
                label: Some(
                    &shell
                        .formatter
                        .text(Msg::TodayAnnotationsEditorCategoryLabel),
                ),
                error: error.as_deref(),
                ..Default::default()
            },
            div()
                .flex()
                .flex_col()
                .gap(space.xs)
                .child(tray)
                .children(archived_note),
        )
    }

    pub(in crate::app::shell::pages::today) fn render_label_field(
        &self,
        ui: &Widgets<'_>,
        draft: &AnnotationDraft,
        busy: bool,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell = self.context.read(cx).clone();

        let count = draft.label_input.chars().count();
        let counter = shell.formatter.text_with(
            Msg::TodayAnnotationsEditorScalarCount,
            &[
                Arg::Count.with(&count.to_string()),
                Arg::Value.with(&wire::annotations::ANNOTATION_MAX_LABEL_SCALARS.to_string()),
            ],
        );
        let error = draft
            .validation_error
            .filter(|error| {
                matches!(
                    error,
                    ValidateAnnotationDraftError::LabelTooLong
                        | ValidateAnnotationDraftError::NoteContentRequired
                )
            })
            .map(|error| self.format_validation_error(error, cx));
        ui.field(
            FieldOptions {
                label: Some(&shell.formatter.text(Msg::TodayAnnotationsEditorLabelField)),
                error: error.as_deref(),
                ..Default::default()
            },
            ui.input(
                "annotation-label",
                InputOptions {
                    invalid: count > wire::annotations::ANNOTATION_MAX_LABEL_SCALARS,
                    state: if busy {
                        ControlState::Disabled
                    } else {
                        ControlState::Rest
                    },
                    ..Default::default()
                },
                annotation_input_content(
                    ui,
                    self.state.annotation_inputs.state.label.as_ref(),
                    &draft.label_input,
                    busy,
                    false,
                ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_tertiary)
                    .tabular_figures()
                    .child(counter),
            ),
        )
    }

    pub(in crate::app::shell::pages::today) fn render_note_field(
        &self,
        ui: &Widgets<'_>,
        draft: &AnnotationDraft,
        busy: bool,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell = self.context.read(cx).clone();

        let count = draft.note_input.chars().count();
        let counter = shell.formatter.text_with(
            Msg::TodayAnnotationsEditorScalarCount,
            &[
                Arg::Count.with(&count.to_string()),
                Arg::Value.with(&wire::annotations::ANNOTATION_MAX_NOTE_SCALARS.to_string()),
            ],
        );
        let content = match &self.state.annotation_inputs.state.note {
            Some(state) => Textarea::new(state)
                .appearance(false)
                .bordered(false)
                .p_0()
                .ramp(ui, Ramp::Body)
                .h(ui.line_height(Ramp::Body) * 3.)
                .disabled(busy)
                .into_any_element(),
            None => div()
                .ramp(ui, Ramp::Body)
                .child(draft.note_input.clone())
                .into_any_element(),
        };
        let error = draft
            .validation_error
            .filter(|error| matches!(error, ValidateAnnotationDraftError::NoteTooLong))
            .map(|error| self.format_validation_error(error, cx));
        ui.field(
            FieldOptions {
                label: Some(&shell.formatter.text(Msg::TodayAnnotationsEditorNoteField)),
                error: error.as_deref(),
                ..Default::default()
            },
            ui.text_area(
                "annotation-note",
                InputOptions {
                    invalid: count > wire::annotations::ANNOTATION_MAX_NOTE_SCALARS,
                    state: if busy {
                        ControlState::Disabled
                    } else {
                        ControlState::Rest
                    },
                    ..Default::default()
                },
                Some(3),
                content,
                Some(&counter),
            ),
        )
    }

    pub(in crate::app::shell::pages::today) fn render_delete_confirm_card(
        &self,
        ui: &Widgets<'_>,
        busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let shell = self.context.read(cx).clone();

        let space = &ui.metrics.space;
        let colors = ui.info_bar_colors(InfoBarStyle::Critical);
        let cancel_label = shell
            .formatter
            .text(Msg::TodayAnnotationsEditorActionCancel);
        let confirm_label = shell
            .formatter
            .text(Msg::TodayAnnotationsEditorDeleteConfirmConfirm);

        let cancel_btn = if busy {
            ui.disabled_button(
                "annotation-delete-cancel",
                Density::Compact,
                ButtonContent::Label(cancel_label),
            )
        } else {
            ui.button(
                "annotation-delete-cancel",
                Density::Compact,
                ButtonContent::Label(cancel_label),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.annotation_editor.cancel_delete();
                cx.notify();
            }))
        };

        let confirm_btn = if busy {
            ui.disabled_button(
                "annotation-delete-confirm",
                Density::Compact,
                ButtonContent::Label(confirm_label),
            )
        } else {
            ui.button(
                "annotation-delete-confirm",
                Density::Compact,
                ButtonContent::Label(confirm_label),
            )
            .when(ui.palette.contrast == ContrastMode::Standard, |btn| {
                btn.bg(ui.palette.status_critical)
                    .border_color(ui.palette.status_critical)
                    .text_color(ui.palette.text_on_critical)
            })
            .on_click(cx.listener(|this, _, _, cx| this.confirm_delete_annotation(cx)))
        };

        ui.card()
            .p(space.m)
            .bg(colors.background)
            .border_color(colors.border)
            .text_color(colors.foreground)
            .flex()
            .flex_col()
            .gap(space.s)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(space.s)
                    .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .whitespace_normal()
                            .ramp(ui, Ramp::Caption)
                            .child(
                                shell
                                    .formatter
                                    .text(Msg::TodayAnnotationsEditorDeleteConfirmPrompt),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(space.s)
                    .child(cancel_btn)
                    .child(confirm_btn),
            )
    }

    pub(in crate::app::shell::pages::today) fn render_annotation_editor_footer(
        &self,
        ui: &Widgets<'_>,
        draft: &AnnotationDraft,
        cx: &Context<Self>,
    ) -> Div {
        let shell = self.context.read(cx).clone();

        let space = &ui.metrics.space;
        let palette = ui.palette;
        let busy = self.state.annotation_editor.mutating() == MutationActivity::Busy;

        let save_msg = if busy {
            Msg::TodayAnnotationsEditorActionSaving
        } else if draft.mutation_error.is_some() {
            Msg::TodayAnnotationsEditorActionRetrySave
        } else {
            Msg::TodayAnnotationsEditorActionSave
        };
        let save_button = if busy {
            ui.disabled_button(
                "annotation-save",
                Density::Standard,
                ButtonContent::Label(shell.formatter.text(save_msg)),
            )
        } else {
            ui.accent_button(
                "annotation-save",
                Density::Standard,
                ButtonContent::Label(shell.formatter.text(save_msg)),
            )
            .on_click(cx.listener(|this, _, _, cx| this.submit_annotation_draft(cx)))
        };

        let cancel_label = shell
            .formatter
            .text(Msg::TodayAnnotationsEditorActionCancel);
        let cancel_button = if busy {
            ui.disabled_button(
                "annotation-cancel",
                Density::Standard,
                ButtonContent::Label(cancel_label),
            )
        } else {
            ui.button(
                "annotation-cancel",
                Density::Standard,
                ButtonContent::Label(cancel_label),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.annotation_editor.close_draft();
                cx.notify();
            }))
        };

        let delete_button = matches!(draft.mode, AnnotationEditorMode::Edit { .. }).then(|| {
            let delete_label = shell
                .formatter
                .text(Msg::TodayAnnotationsEditorActionDelete);
            if busy {
                ui.disabled_button(
                    "annotation-delete",
                    Density::Standard,
                    ButtonContent::IconLabel(IconName::Trash, delete_label),
                )
            } else {
                ui.button(
                    "annotation-delete",
                    Density::Standard,
                    ButtonContent::IconLabel(IconName::Trash, delete_label),
                )
                .text_color(palette.status_critical)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.annotation_editor.request_delete();
                    cx.notify();
                }))
            }
        });

        div()
            .flex()
            .items_center()
            .flex_wrap()
            .w_full()
            .gap(space.s)
            .children(delete_button)
            .child(div().flex_1())
            .child(cancel_button)
            .child(save_button)
    }

    pub(in crate::app::shell::pages::today) fn format_validation_error(
        &self,
        error: ValidateAnnotationDraftError,
        cx: &gpui_kit::App,
    ) -> String {
        let shell = self.context.read(cx).clone();

        match error {
            ValidateAnnotationDraftError::Time {
                source: ValidateAnnotationTimeError::InvalidFormat,
            } => shell
                .formatter
                .text(Msg::TodayAnnotationsValidationInvalidTime),
            ValidateAnnotationDraftError::Time {
                source: ValidateAnnotationTimeError::DstGap,
            } => shell.formatter.text(Msg::TodayAnnotationsValidationDstGap),
            ValidateAnnotationDraftError::Time {
                source: ValidateAnnotationTimeError::OutsideDay,
            } => shell
                .formatter
                .text(Msg::TodayAnnotationsValidationOutsideDay),
            ValidateAnnotationDraftError::Time {
                source: ValidateAnnotationTimeError::EndNotAfterStart,
            } => shell
                .formatter
                .text(Msg::TodayAnnotationsValidationEndBeforeStart),
            ValidateAnnotationDraftError::LabelTooLong => shell.formatter.text_with(
                Msg::TodayAnnotationsValidationLabelTooLong,
                &[Arg::Count.with(&wire::annotations::ANNOTATION_MAX_LABEL_SCALARS.to_string())],
            ),
            ValidateAnnotationDraftError::NoteTooLong => shell.formatter.text_with(
                Msg::TodayAnnotationsValidationNoteTooLong,
                &[Arg::Count.with(&wire::annotations::ANNOTATION_MAX_NOTE_SCALARS.to_string())],
            ),
            ValidateAnnotationDraftError::CategoryRequired => shell
                .formatter
                .text(Msg::TodayAnnotationsValidationCategoryRequired),
            ValidateAnnotationDraftError::NoteContentRequired => shell
                .formatter
                .text(Msg::TodayAnnotationsValidationNoteContentRequired),
            ValidateAnnotationDraftError::MissingDayContext => {
                shell.formatter.text(Msg::TodayAnnotationsValidationNoDay)
            }
        }
    }

    pub(in crate::app::shell::pages::today) fn format_outside_endpoint(
        &self,
        utc_ms: i64,
        cx: &gpui_kit::App,
    ) -> String {
        let shell = self.context.read(cx).clone();

        let Some(ctx) = self.state.annotation_editor.day_context() else {
            return String::new();
        };
        match ctx.outside_day_hint(utc_ms) {
            OutsideDayHint::PreviousDay { hm } => shell.formatter.text_with(
                Msg::TodayAnnotationsEditorPrevDayTime,
                &[Arg::Value.with(&hm)],
            ),
            OutsideDayHint::NextDay { hm } => shell.formatter.text_with(
                Msg::TodayAnnotationsEditorNextDayTime,
                &[Arg::Value.with(&hm)],
            ),
            OutsideDayHint::DateTime { text } => text,
        }
    }
}
