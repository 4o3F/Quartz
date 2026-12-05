//! Paste-import pane for the Rules page: multi-line monospace editor for pasted `quartz-rules/1`
//! text, derived create-vs-replace target summary, debounced validation with shared H4
//! diagnostics, 7-day `RulePreviewMutation::Import` preview, stale reload, and `rules_text.import`.

use crate::model::rule_import::ImportGeneration;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, Task, Window,
    assets::IconName,
    component::input::{Editor, EditorState, InputEvent},
    div,
    prelude::FluentBuilder as _,
    px,
};
use quartz_protocol::ErrorKind;
use quartz_schema as wire;
use quartz_schema::{rules::RuleSetIdentityField, topic::LocalDate};

use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::pages::rules::{RulesScreen, rule_editor::EDITOR_TEXTAREA_HEIGHT},
        widgets::{ButtonContent, InfoBarOptions, InfoBarStyle, RampExt as _, Widgets},
    },
    format::{Arg, Msg},
    layout::ChartArrangement,
    model::{
        ExtractImportKeyError, ImportAction, ImportOutcome, ImportTarget, MutationActivity,
        PreviewState, ProgressUpdate, RuleImport, RuleImportEffect, RuleImportSession, RuleTree,
        StaleNotice,
    },
    request::{LoadDataError, LoadDataErrorCode},
};

/// Owns the paste buffer, its input entity and the pending validation timer.
#[derive(Debug)]
pub(super) struct RuleImportPanel {
    model: RuleImport,
    text_input: crate::app::shell::synced_input::SyncedInput<Option<Entity<EditorState>>>,
    validation_task: Option<Task<()>>,
}

impl Default for RuleImportPanel {
    fn default() -> Self {
        Self {
            model: RuleImport::new(),
            text_input: Default::default(),
            validation_task: None,
        }
    }
}

impl RuleImportPanel {
    pub(super) fn open(&mut self) {
        self.cancel_validation();
        self.model.open();
        self.text_input.mark_dirty();
    }

    pub(super) fn close(&mut self) {
        if self.busy() {
            return;
        }
        self.cancel_validation();
        self.model.close();
    }

    pub(super) fn busy(&self) -> bool {
        self.model
            .session()
            .is_some_and(|session| session.importing == MutationActivity::Busy)
    }

    pub(super) fn cancel_validation(&mut self) {
        self.validation_task = None;
    }
    pub(super) fn set_validation_task(&mut self, task: Task<()>) {
        self.validation_task = Some(task);
    }

    pub(super) fn submit(
        &mut self,
        tree: Option<&RuleTree>,
        cx: &gpui_kit::App,
    ) -> RuleImportEffect {
        if let Some(input) = &self.text_input.state {
            let _ = self
                .model
                .set_text(input.read(cx).value().to_string(), tree);
        }
        self.begin_import(tree)
    }

    #[cfg(test)]
    pub(super) fn input_is_dirty(&self) -> bool {
        self.text_input.is_dirty()
    }

    pub(super) fn session(&self) -> Option<&RuleImportSession> {
        self.model.session()
    }

    pub(super) fn is_open(&self) -> bool {
        self.model.is_open()
    }

    pub(super) fn set_text(&mut self, text: String, tree: Option<&RuleTree>) -> RuleImportEffect {
        self.model.set_text(text, tree)
    }

    pub(super) fn sync_tree(&mut self, tree: Option<&RuleTree>) -> RuleImportEffect {
        self.model.sync_tree(tree)
    }

    pub(super) fn trigger_validate(&mut self, generation: ImportGeneration) -> RuleImportEffect {
        self.model.trigger_validate(generation)
    }

    pub(super) fn request_preview(&mut self, today: LocalDate) -> RuleImportEffect {
        self.model.request_preview(today)
    }

    pub(super) fn begin_import(&mut self, tree: Option<&RuleTree>) -> RuleImportEffect {
        self.model.submit_import(tree)
    }

    pub(super) fn apply_validation_finished(
        &mut self,
        generation: ImportGeneration,
        result: Result<wire::rules::RulesTextValidateResponse, LoadDataError>,
    ) {
        self.model.apply_validation_finished(generation, result);
    }

    pub(super) fn apply_preview_progress(
        &mut self,
        buffer_generation: ImportGeneration,
        preview_generation: ImportGeneration,
        progress: crate::model::QueryProgress,
    ) -> ProgressUpdate {
        self.model
            .apply_preview_progress(buffer_generation, preview_generation, progress)
    }

    pub(super) fn apply_preview_finished(
        &mut self,
        buffer_generation: ImportGeneration,
        preview_generation: ImportGeneration,
        result: Result<wire::rules::RulesPreviewResponse, LoadDataError>,
    ) {
        self.model
            .apply_preview_finished(buffer_generation, preview_generation, result);
    }

    pub(super) fn apply_import_finished(
        &mut self,
        generation: ImportGeneration,
        result: Result<wire::rules::RuleSetsWriteResponse, LoadDataError>,
    ) -> ImportOutcome {
        let outcome = self.model.apply_import_finished(generation, result);
        if matches!(outcome, ImportOutcome::Imported { .. }) {
            self.cancel_validation();
        }
        outcome
    }

    pub(in crate::app::shell) fn sync_rule_import_input_if_needed(
        &mut self,
        shell_formatter: crate::format::Formatter,
        window: &mut Window,
        cx: &mut Context<RulesScreen>,
    ) {
        if !self.text_input.take_dirty() {
            return;
        }
        let Some(session) = self.model.session() else {
            return;
        };
        let initial = session.text().to_owned();
        let placeholder = shell_formatter.text(Msg::RulesImportTextPlaceholder);
        self.sync_rule_import_text_input(&initial, placeholder, window, cx);
    }

    fn sync_rule_import_text_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<RulesScreen>,
    ) {
        if let Some(editor) = self.text_input.state.clone() {
            editor.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx);
                state.set_value(initial.to_owned(), window, cx);
            });
            return;
        }
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("toml")
                .line_number(true)
                .soft_wrap(false)
                .placeholder(placeholder)
        });
        editor.update(cx, |state, cx| {
            state.set_value(initial.to_owned(), window, cx);
        });
        cx.subscribe(&editor, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value().to_string();
                this.set_rule_import_text(value, cx);
            }
        })
        .detach();
        self.text_input.state = Some(editor);
    }

    pub(in crate::app::shell) fn render_rule_import_pane(
        &self,
        shell_formatter: crate::format::Formatter,
        ui: &Widgets<'_>,
        arrangement: ChartArrangement,
        validation_section: Div,
        preview_section: Option<Div>,
        cx: &Context<RulesScreen>,
    ) -> AnyElement {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let card = ui
            .card()
            .id("rules-paste-import-pane")
            .flex()
            .flex_col()
            .gap(space.m)
            .p(space.l)
            .map(|card| match arrangement {
                ChartArrangement::SideBySide => card.flex_1().min_w(px(0.)),
                ChartArrangement::Stacked => card.w_full(),
            });

        let Some(session) = self.model.session() else {
            return card.into_any_element();
        };

        let busy = session.importing == MutationActivity::Busy;
        let header = self.render_import_header(shell_formatter, ui, busy, cx);
        let notices = self.render_import_notices(shell_formatter, ui, session, cx);
        let target_banner = self.render_import_target_banner(shell_formatter, ui, &session.target);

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

        let action_bar = self.render_import_action_bar(shell_formatter, ui, session, cx);

        card.child(header)
            .children(notices)
            .children(target_banner)
            .child(
                div()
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
                            .h(px(2.))
                            .bg(palette.accent_fill),
                    ),
            )
            .child(validation_section)
            .children(preview_section)
            .child(action_bar)
            .into_any_element()
    }

    fn render_import_header(
        &self,
        shell_formatter: crate::format::Formatter,
        ui: &Widgets<'_>,
        busy: bool,
        cx: &Context<RulesScreen>,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let close_content = ButtonContent::Icon(IconName::ArrowLeft);
        let close_btn = if busy {
            ui.disabled_button("rule-import-close", Density::Compact, close_content)
        } else {
            ui.button("rule-import-close", Density::Compact, close_content)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_rule_import(cx);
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
                            .child(shell_formatter.text(Msg::RulesImportTitle)),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_secondary)
                            .child(shell_formatter.text(Msg::RulesEditorFormat)),
                    ),
            )
    }

    fn render_import_target_banner(
        &self,
        shell_formatter: crate::format::Formatter,
        ui: &Widgets<'_>,
        target: &ImportTarget,
    ) -> Option<AnyElement> {
        let space = &ui.metrics.space;
        match target {
            ImportTarget::Empty => None,
            ImportTarget::InvalidKey(error) => {
                let msg = match error {
                    ExtractImportKeyError::MissingKey => Msg::RulesImportKeyErrorMissing,
                    ExtractImportKeyError::InvalidKey => Msg::RulesImportKeyErrorInvalid,
                    ExtractImportKeyError::ReservedBuiltinPrefix => Msg::RulesImportKeyErrorBuiltin,
                };
                let colors = ui.info_bar_colors(InfoBarStyle::Critical);
                Some(
                    ui.card()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(space.s)
                        .p(space.m)
                        .bg(colors.background)
                        .border_color(colors.border)
                        .text_color(colors.foreground)
                        .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .ramp(ui, Ramp::Body)
                                .child(shell_formatter.text(msg)),
                        )
                        .into_any_element(),
                )
            }
            ImportTarget::Resolved(plan) => {
                let message = match plan.action {
                    ImportAction::Create => shell_formatter
                        .text_with(Msg::RulesImportPlanCreate, &[Arg::Name.with(&plan.key)]),
                    ImportAction::Replace { base_version } => shell_formatter.text_with(
                        Msg::RulesImportPlanReplace,
                        &[
                            Arg::Name.with(&plan.key),
                            Arg::Value.with(&base_version.to_string()),
                            Arg::Count.with(&base_version.saturating_add(1).to_string()),
                        ],
                    ),
                };
                Some(
                    ui.info_bar(
                        InfoBarOptions {
                            style: if matches!(plan.action, ImportAction::Replace { .. }) {
                                InfoBarStyle::Caution
                            } else {
                                InfoBarStyle::Info
                            },
                            title: matches!(plan.action, ImportAction::Replace { .. })
                                .then_some(shell_formatter.text(Msg::RulesImportReplaceTitle))
                                .as_deref(),
                            body: &message,
                            code: None,
                            page: false,
                        },
                        None,
                        None,
                    )
                    .into_any_element(),
                )
            }
        }
    }

    fn render_import_notices(
        &self,
        shell_formatter: crate::format::Formatter,
        ui: &Widgets<'_>,
        session: &RuleImportSession,
        cx: &Context<RulesScreen>,
    ) -> Vec<AnyElement> {
        let space = &ui.metrics.space;
        let mut notices = Vec::new();

        if let Some(StaleNotice { current_version }) = session.stale_notice {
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
                            .items_start()
                            .gap(space.s)
                            .flex_1()
                            .min_w(px(0.))
                            .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(space.xxs)
                                    .child(
                                        div().ramp(ui, Ramp::BodyStrong).child(
                                            shell_formatter.text(Msg::RulesEditorStaleTitle),
                                        ),
                                    )
                                    .child(div().ramp(ui, Ramp::Body).child(
                                        shell_formatter.text_with(
                                            Msg::RulesImportStaleMessage,
                                            &[Arg::Value.with(&current_version.to_string())],
                                        ),
                                    )),
                            ),
                    )
                    .child(
                        ui.accent_button(
                            "rule-import-reload-stale",
                            Density::Compact,
                            ButtonContent::Label(shell_formatter.text(Msg::RulesActionReload)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reload_rule_import_stale(cx);
                        })),
                    )
                    .into_any_element(),
            );
        }

        if let Some(error) = &session.import_error {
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
                _ => Msg::RulesImportFailedGeneric,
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

    fn render_import_action_bar(
        &self,
        shell_formatter: crate::format::Formatter,
        ui: &Widgets<'_>,
        session: &RuleImportSession,
        cx: &Context<RulesScreen>,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let can_preview = self.model.can_preview();
        let can_import = self.model.can_import();
        let importing = session.importing == MutationActivity::Busy;

        let import_label = if importing {
            shell_formatter.text(Msg::RulesImportActionImporting)
        } else {
            shell_formatter.text(Msg::RulesImportActionImport)
        };
        let import_content = ButtonContent::Label(import_label);
        let import_btn = if can_import {
            ui.accent_button("rule-import-submit", Density::Standard, import_content)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.submit_rule_import(cx);
                }))
        } else {
            ui.button_in_state(
                "rule-import-submit",
                Density::Standard,
                import_content,
                crate::app::widgets::ButtonStyle::Accent,
                crate::app::widgets::ControlState::Disabled,
            )
        };

        let preview_content =
            ButtonContent::IconLabel(IconName::Eye, shell_formatter.text(Msg::RulesImportPreview));
        let preview_btn = if can_preview {
            ui.button("rule-import-preview", Density::Standard, preview_content)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.preview_rule_import(cx);
                }))
        } else {
            ui.disabled_button("rule-import-preview", Density::Standard, preview_content)
        };

        let cancel_content = ButtonContent::Label(shell_formatter.text(Msg::RulesActionCancel));
        let cancel_btn = if importing {
            ui.disabled_button("rule-import-cancel", Density::Standard, cancel_content)
        } else {
            ui.button("rule-import-cancel", Density::Standard, cancel_content)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_rule_import(cx);
                }))
        };

        let preview_hint = (!can_preview && !matches!(session.preview, PreviewState::Loading(_)))
            .then(|| {
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_tertiary)
                    .child(shell_formatter.text(Msg::RulesPreviewHintValidateFirst))
            });

        div()
            .flex()
            .flex_col()
            .gap(space.xs)
            .pt(space.s)
            .border_t_1()
            .border_color(palette.stroke_divider)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(space.s)
                    .justify_end()
                    .child(cancel_btn)
                    .child(preview_btn)
                    .child(import_btn),
            )
            .children(preview_hint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ValidationState;

    #[test]
    fn reopening_resets_the_buffer_and_requests_input_synchronization() {
        let mut panel = RuleImportPanel::default();
        panel.open();
        assert!(panel.text_input.take_dirty());
        let _ = panel.set_text("private pasted text".into(), None);
        assert!(!format!("{panel:?}").contains("private pasted text"));
        panel.close();
        panel.open();
        assert!(panel.text_input.take_dirty());
        assert_eq!(panel.session().expect("open session").text(), "");
    }

    #[test]
    fn reopening_ignores_the_previous_validation_response() {
        let mut panel = RuleImportPanel::default();
        panel.open();
        let RuleImportEffect::ScheduleValidate { generation } =
            panel.set_text("[set]\nkey = \"user.example\"\n".into(), None)
        else {
            panic!("valid key schedules validation");
        };
        panel.close();
        panel.open();
        panel.apply_validation_finished(
            generation,
            Ok(wire::rules::RulesTextValidateResponse {
                valid: true,
                diagnostics: Vec::new(),
                truncated: false,
            }),
        );
        assert!(matches!(
            panel.session().expect("open session").validation,
            ValidationState::Idle
        ));
    }
}
