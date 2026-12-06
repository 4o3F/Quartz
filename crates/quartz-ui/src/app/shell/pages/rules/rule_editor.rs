//! Rule-set text editor pane: create/edit/override flows, multi-line monospace editor, debounced
//! validation with localized diagnostics, 7-day impact preview, stale reload, and dirty-leave
//! confirmation.
use crate::format::rules::RulesFormat;
mod fields;
mod preview;

use std::{collections::BTreeMap, time::Duration};

use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window,
    assets::IconName,
    component::input::{Editor, EditorState, Input, InputEvent, InputState},
    div,
    prelude::FluentBuilder as _,
    px,
};
use quartz_protocol::ErrorKind;
use quartz_schema::{
    rules::{
        AuthoredRuleKind, PREVIEW_MAX_SAMPLES, RulePreviewSample, RulePreviewStatistics,
        RuleSetIdentityField, RuleSetSource,
    },
    topic::LocalDate,
};

use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::pages::rules::RulesScreen,
        widgets::{ButtonContent, InfoBarStyle, RampExt as _, Segment, Widgets},
    },
    format::{Arg, Msg},
    layout::ChartArrangement,
    model::{
        EditorLoadState, LeaveConfirmation, LeaveDecision, LeaveTarget, MutationActivity,
        PreviewState, ProgressUpdate, QueryProgress, RuleEditorEffect, RuleEditorMode,
        RuleEditorSession, RulesTab, SaveOutcome, ValidateRuleSetKeyError, ValidationState,
        classification_append_targets,
        rule_editor::{CategoryChoice, CategoryProblem, category_choices, category_problem},
        valid_parents_for_kind,
    },
    request::{LoadDataError, LoadDataErrorCode},
};

/// Height of the multi-line monospace TOML editor box in logical pixels.
pub(in crate::app::shell) const EDITOR_TEXTAREA_HEIGHT: f32 = 328.;
/// Height of the focus underline overlaid at the bottom of the editor.
const EDITOR_FOCUS_BORDER_HEIGHT: f32 = 2.;
/// Maximum height of the scrollable preview samples list in logical pixels.
const PREVIEW_SAMPLES_MAX_HEIGHT: f32 = 320.;
/// Horizontal indentation per hierarchy depth inside the parent picker.
const PARENT_PICKER_INDENT_STEP: f32 = 12.;
/// Maximum hierarchy depth applied to parent picker indentation.
const MAX_PARENT_INDENT_DEPTH: usize = 5;

/// Reveals the complete diagnostic row with at least half a line of bottom clearance.
fn diagnostic_scroll_top(
    current: gpui_kit::Pixels,
    line: usize,
    row_height: gpui_kit::Pixels,
    viewport_height: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    let row = f32::from(u16::try_from(line).unwrap_or(u16::MAX));
    let top = row_height * row;
    if top < current {
        top
    } else {
        current.max(top + row_height * 1.5 - viewport_height)
    }
}

use crate::model::{
    RuleTree,
    rule_editor::{ClassificationRulePrefill, EditorGeneration, PrefilledCondition},
};
use quartz_schema as wire;

/// Rule editor model, synchronized inputs, diagnostics and pending validation.
pub(super) struct RuleEditorPanel {
    model: crate::model::RuleEditor,
    key_input: crate::app::shell::synced_input::SyncedInput<Option<gpui_kit::Entity<InputState>>>,
    text_input: crate::app::shell::synced_input::SyncedInput<Option<gpui_kit::Entity<EditorState>>>,
    diagnostics: Vec<quartz_schema::rules::RuleDiagnostic>,
    diagnostic_palette: Option<(gpui_kit::Hsla, gpui_kit::Hsla)>,
    gutter: Option<gpui_kit::base::input::GutterDecorationCollection>,
    error_background: Option<gpui_kit::base::input::RangeDecorationCollection>,
    validation_task: Option<gpui_kit::Task<()>>,
}

/// Omits panel contents, which can include user labels, titles or drafts.
impl std::fmt::Debug for RuleEditorPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuleEditorPanel").finish_non_exhaustive()
    }
}

pub(super) struct RuleEditorView<'a> {
    pub(super) context: &'a crate::app::shell::shell_context::PageContext,
    pub(super) rules: &'a crate::model::RulesPage,
    pub(super) categories:
        &'a gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,
}

impl Default for RuleEditorPanel {
    fn default() -> Self {
        Self {
            model: crate::model::RuleEditor::new(),
            key_input: Default::default(),
            text_input: Default::default(),
            diagnostics: Vec::new(),
            diagnostic_palette: None,
            gutter: None,
            error_background: None,
            validation_task: None,
        }
    }
}

impl RuleEditorPanel {
    pub(super) fn stale_notice(&self) -> Option<crate::model::StaleNotice> {
        self.model.stale_notice()
    }
    pub(super) fn set_stale_notice(&mut self, notice: Option<crate::model::StaleNotice>) {
        self.model.set_stale_notice(notice);
    }
    pub(super) fn cancel_validation(&mut self) {
        self.validation_task = None;
    }
    pub(super) fn set_validation_task(&mut self, task: gpui_kit::Task<()>) {
        self.validation_task = Some(task);
    }
    pub(super) fn mark_text_dirty(&mut self) {
        self.text_input.mark_dirty();
    }
    #[cfg(test)]
    pub(super) fn inputs_dirty(&self) -> (bool, bool) {
        (self.key_input.is_dirty(), self.text_input.is_dirty())
    }
    #[cfg(test)]
    pub(super) fn take_inputs_dirty(&mut self) -> (bool, bool) {
        (self.key_input.take_dirty(), self.text_input.take_dirty())
    }

    pub(super) fn submit(
        &mut self,
        tree: Option<&crate::model::RuleTree>,
        cx: &gpui_kit::App,
    ) -> RuleEditorEffect {
        if let Some(input) = &self.key_input.state
            && matches!(
                self.model.session().map(|session| &session.mode),
                Some(RuleEditorMode::CreateNew { .. })
            )
        {
            let _ = self
                .model
                .set_new_key(input.read(cx).value().to_string(), tree);
        }
        if let Some(input) = &self.text_input.state
            && matches!(
                self.model.session().map(|session| &session.load_state),
                Some(EditorLoadState::Ready)
            )
        {
            let _ = self.model.set_text(input.read(cx).value().to_string());
        }
        self.model.submit_save(tree)
    }
    pub(super) const fn session(&self) -> Option<&RuleEditorSession> {
        self.model.session()
    }

    pub(super) const fn is_open(&self) -> bool {
        self.model.is_open()
    }

    pub(super) fn open_edit(
        &mut self,
        key: String,
        kind: wire::rules::AuthoredRuleKind,
        base_version: u32,
    ) -> RuleEditorEffect {
        self.cancel_validation();
        let effect = self.model.open_edit(key, kind, base_version);
        self.mark_text_dirty();
        effect
    }

    pub(super) fn open_new(
        &mut self,
        kind: wire::rules::AuthoredRuleKind,
        tree: Option<&RuleTree>,
    ) {
        self.cancel_validation();
        self.model.open_new(kind, tree);
        self.mark_text_dirty();
        self.key_input.mark_dirty();
    }

    pub(super) fn open_override_child(
        &mut self,
        parent: String,
        kind: wire::rules::AuthoredRuleKind,
        rule_id: &str,
        target: String,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        self.cancel_validation();
        let effect = self
            .model
            .open_override_child(parent, kind, rule_id, target, tree);
        self.mark_text_dirty();
        self.key_input.mark_dirty();
        effect
    }

    pub(super) fn open_prefilled_classification(
        &mut self,
        prefill: ClassificationRulePrefill,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        self.cancel_validation();
        let effect = self.model.open_prefilled_classification(prefill, tree);
        self.mark_text_dirty();
        self.key_input.mark_dirty();
        effect
    }

    pub(super) fn retarget_prefilled_classification(
        &mut self,
        target: Option<&str>,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        self.cancel_validation();
        let effect = self.model.retarget_prefilled_classification(target, tree);
        self.mark_text_dirty();
        self.key_input.mark_dirty();
        effect
    }

    pub(super) fn open_prefilled_privacy(
        &mut self,
        condition: PrefilledCondition,
        comment: &str,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        self.cancel_validation();
        let effect = self.model.open_prefilled_privacy(condition, comment, tree);
        self.mark_text_dirty();
        self.key_input.mark_dirty();
        effect
    }

    pub(super) fn set_new_key(
        &mut self,
        raw_key: String,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        let before = self
            .model
            .session()
            .map(|session| session.text().to_owned());
        let effect = self.model.set_new_key(raw_key, tree);
        if before
            != self
                .model
                .session()
                .map(|session| session.text().to_owned())
        {
            self.mark_text_dirty();
        }
        effect
    }

    pub(super) fn set_new_kind(
        &mut self,
        new_kind: wire::rules::AuthoredRuleKind,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        let before = self
            .model
            .session()
            .map(|session| session.text().to_owned());
        let effect = self.model.set_new_kind(new_kind, tree);
        if before
            != self
                .model
                .session()
                .map(|session| session.text().to_owned())
        {
            self.mark_text_dirty();
        }
        effect
    }

    pub(super) fn set_new_parent(
        &mut self,
        new_parent: Option<String>,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        let before = self
            .model
            .session()
            .map(|session| session.text().to_owned());
        let effect = self.model.set_new_parent(new_parent, tree);
        if before
            != self
                .model
                .session()
                .map(|session| session.text().to_owned())
        {
            self.mark_text_dirty();
        }
        effect
    }

    pub(super) fn set_text(&mut self, text: String) -> RuleEditorEffect {
        self.model.set_text(text)
    }

    pub(super) fn retry_load(&mut self) -> RuleEditorEffect {
        self.model.retry_load()
    }

    pub(super) fn reload_after_stale(&mut self) -> RuleEditorEffect {
        self.model.reload_after_stale()
    }

    pub(super) fn trigger_validate(&mut self, generation: EditorGeneration) -> RuleEditorEffect {
        self.model.trigger_validate(generation)
    }

    pub(super) fn apply_export_loaded(
        &mut self,
        generation: EditorGeneration,
        result: Result<wire::rules::RulesTextExportResponse, LoadDataError>,
    ) -> RuleEditorEffect {
        let loaded_ok = result.is_ok();
        let next = self.model.apply_export_loaded(generation, result);
        if loaded_ok {
            self.mark_text_dirty();
        }
        next
    }

    pub(super) fn apply_stale_reloaded(
        &mut self,
        generation: EditorGeneration,
        result: Result<(u32, wire::rules::RulesTextExportResponse), LoadDataError>,
    ) -> RuleEditorEffect {
        let loaded_ok = result.is_ok();
        let next = self.model.apply_stale_reloaded(generation, result);
        if loaded_ok {
            self.mark_text_dirty();
        }
        next
    }

    pub(super) fn apply_validation_finished(
        &mut self,
        generation: EditorGeneration,
        result: Result<wire::rules::RulesTextValidateResponse, LoadDataError>,
    ) {
        self.model.apply_validation_finished(generation, result)
    }

    pub(super) fn request_preview(&mut self, today: LocalDate) -> RuleEditorEffect {
        self.model.request_preview(today)
    }

    pub(super) fn apply_preview_progress(
        &mut self,
        buffer_generation: EditorGeneration,
        preview_generation: EditorGeneration,
        progress: QueryProgress,
    ) -> ProgressUpdate {
        self.model
            .apply_preview_progress(buffer_generation, preview_generation, progress)
    }

    pub(super) fn apply_preview_finished(
        &mut self,
        buffer_generation: EditorGeneration,
        preview_generation: EditorGeneration,
        result: Result<wire::rules::RulesPreviewResponse, LoadDataError>,
    ) {
        self.model
            .apply_preview_finished(buffer_generation, preview_generation, result)
    }

    pub(super) fn apply_save_finished(
        &mut self,
        generation: EditorGeneration,
        result: Result<wire::rules::RuleSetsWriteResponse, LoadDataError>,
    ) -> SaveOutcome {
        self.model.apply_save_finished(generation, result)
    }

    pub(super) fn request_leave(&mut self, target: LeaveTarget) -> LeaveDecision {
        let decision = self.model.request_leave(target);
        if matches!(decision, LeaveDecision::Proceed(_)) {
            self.cancel_validation();
        }
        decision
    }

    pub(super) fn cancel_leave(&mut self) {
        self.model.cancel_leave()
    }

    pub(super) fn confirm_leave(&mut self) -> Option<LeaveTarget> {
        let target = self.model.confirm_leave()?;
        self.cancel_validation();
        Some(target)
    }

    #[cfg(feature = "preview")]
    pub(super) fn omit_sample_table(&mut self) {
        self.model.omit_sample_table();
    }
    pub(in crate::app::shell) fn sync_rule_editor_inputs_if_needed(
        &mut self,
        view: &RuleEditorView<'_>,
        window: &mut Window,
        cx: &mut Context<RulesScreen>,
    ) {
        let shell_formatter = view.context.env.read(cx).formatter;

        let text_was_synced = self.text_input.is_dirty();
        if self.key_input.take_dirty()
            && let Some(session) = self.model.session()
            && let RuleEditorMode::CreateNew { key, .. } = &session.mode
        {
            let initial = key.clone();
            let placeholder = shell_formatter.text(Msg::RulesEditorKeyPlaceholder);
            self.sync_rule_editor_key_input(&initial, placeholder, window, cx);
        }
        if self.text_input.take_dirty()
            && let Some(session) = self.model.session()
        {
            let initial = session.text().to_owned();
            let placeholder = shell_formatter.text(Msg::RulesEditorTextPlaceholder);
            self.sync_rule_editor_text_input(&initial, placeholder, window, cx);
        }
        self.sync_rule_editor_diagnostics(view, text_was_synced, cx);
    }

    pub(super) fn sync_rule_editor_diagnostics(
        &mut self,
        view: &RuleEditorView<'_>,
        force: bool,
        cx: &mut Context<RulesScreen>,
    ) {
        let shell_page = view.context.nav.read(cx).page;
        let shell_text_scale = view.context.env.read(cx).text_scale;

        use gpui_kit::{
            base::input::{GutterDecoration, RangeDecoration, RangeDecorationStyle},
            component::ActiveTheme as _,
        };
        let diagnostics = self
            .model
            .session()
            .and_then(|session| match &session.validation {
                ValidationState::Invalid { diagnostics, .. } => Some(diagnostics.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let palette = tokens.palette(cx.theme().mode);
        let critical = palette.status_critical;
        let background = palette.status_critical_bg;
        let geometry_ready = self.text_input.state.as_ref().is_some_and(|editor| {
            let state = editor.read(cx);
            state.line_height().is_some()
                && state
                    .text_bounds()
                    .is_some_and(|bounds| bounds.size.height > px(0.))
        });
        if !force
            && geometry_ready
            && diagnostics == self.diagnostics
            && self.diagnostic_palette == Some((critical, background))
        {
            return;
        }
        self.diagnostics = diagnostics.clone();
        self.diagnostic_palette = geometry_ready.then_some((critical, background));
        if !geometry_ready
            && !diagnostics.is_empty()
            && self.model.is_open()
            && (shell_page == crate::app::shell::Page::Rules)
            && view.rules.active_tab() == RulesTab::RuleSets
        {
            // Recompute after the first layout supplies the actual line height and viewport.
            cx.notify();
        }
        let Some(editor) = self.text_input.state.clone() else {
            return;
        };
        // Errors are marked by the line fill and gutter only; the list below the editor carries
        // the messages, so no hover popover covers the text.
        let (gutter, ranges) = editor.update(cx, |state, cx| {
            let text = state.value().to_string();
            let mut gutter = Vec::new();
            let mut ranges = Vec::new();
            let mut first_line = None;
            for diagnostic in diagnostics {
                let Some(location) = &diagnostic.location else {
                    continue;
                };
                let line = location.line.saturating_sub(1);
                let mut lines = text.split_inclusive('\n');
                let offset: usize = lines.by_ref().take(line).map(str::len).sum();
                let Some(content) = lines.next() else {
                    continue;
                };
                let end = offset + content.trim_end_matches(['\r', '\n']).len();
                if offset < end {
                    gutter.push(GutterDecoration::new(offset..end).with_color(critical));
                    ranges.push(
                        RangeDecoration::new(offset..end)
                            .with_style(RangeDecorationStyle::Fill)
                            .with_color(background),
                    );
                }
                first_line = Some(first_line.map_or(line, |first: usize| first.min(line)));
            }
            if let Some(line) = first_line {
                let row_height = state
                    .line_height()
                    .unwrap_or(px(20.) * shell_text_scale.for_gpui());
                let viewport = state
                    .text_bounds()
                    .map(|bounds| bounds.size.height)
                    .filter(|height| *height > px(0.))
                    .unwrap_or(px(EDITOR_TEXTAREA_HEIGHT) * shell_text_scale.for_gpui());
                let viewport =
                    (viewport - tokens.metrics().space.xs * 2. - px(EDITOR_FOCUS_BORDER_HEIGHT))
                        .max(row_height);
                let top = diagnostic_scroll_top(
                    if force {
                        px(0.)
                    } else {
                        (-state.scroll_offset().y).max(px(0.))
                    },
                    line,
                    row_height,
                    viewport,
                );
                state.set_scroll_offset(gpui_kit::point(px(0.), -top), cx);
            }
            (gutter, ranges)
        });
        if let Some(marks) = &self.gutter {
            marks.set(gutter, cx);
        } else {
            self.gutter = Some(editor.update(cx, |state, cx| {
                state.create_gutter_decorations_collection(gutter, cx)
            }));
        }
        if let Some(marks) = &self.error_background {
            marks.set(ranges, cx);
        } else {
            self.error_background = Some(editor.update(cx, |state, cx| {
                state.create_range_decorations_collection(ranges, cx)
            }));
        }
    }

    pub(super) fn sync_rule_editor_key_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<RulesScreen>,
    ) {
        if let Some(input) = self.key_input.state.clone() {
            input.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx);
                state.set_value(initial.to_owned(), window, cx);
            });
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |state, cx| {
            state.set_value(initial.to_owned(), window, cx);
        });
        cx.subscribe(&input, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value().to_string();
                this.set_rule_editor_key(value, cx);
            }
        })
        .detach();
        self.key_input.state = Some(input);
    }

    pub(super) fn sync_rule_editor_text_input(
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
                .gutter_decorations_width(px(3.))
                .soft_wrap(false)
                // Keep bottom clearance available for an error on the final line.
                .scroll_beyond_last_line(Some(1))
                .placeholder(placeholder)
        });
        editor.update(cx, |state, cx| {
            state.set_value(initial.to_owned(), window, cx);
        });
        cx.subscribe(&editor, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value().to_string();
                this.set_rule_editor_text(value, cx);
            }
        })
        .detach();
        self.text_input.state = Some(editor);
    }

    pub(in crate::app::shell) fn render_rule_editor_pane(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        arrangement: ChartArrangement,
        cx: &Context<RulesScreen>,
    ) -> AnyElement {
        let shell_formatter = view.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let card = ui
            .card()
            .id("rules-text-editor-pane")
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

        let header = self.render_editor_header(view, ui, session, cx);
        let notices = self.render_editor_notices(view, ui, session, cx);

        let body = match &session.load_state {
            EditorLoadState::Loading => div()
                .py(space.l)
                .ramp(ui, Ramp::Body)
                .text_color(ui.palette.text_secondary)
                .child(shell_formatter.text(Msg::RulesEditorLoading))
                .into_any_element(),
            EditorLoadState::Failed(error) => self
                .render_editor_load_failed(view, ui, error, cx)
                .into_any_element(),
            EditorLoadState::Ready => self
                .render_editor_ready_body(view, ui, session, cx)
                .into_any_element(),
        };

        card.child(header)
            .children(notices)
            .child(body)
            .into_any_element()
    }

    pub(in crate::app::shell) fn render_validation_state(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        validation: &ValidationState,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = view.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;

        let mut section = div().flex().flex_col().gap(space.xs);
        match validation {
            ValidationState::Idle => {}
            ValidationState::Debouncing => {
                section = section.child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(palette.text_secondary)
                        .child(shell_formatter.text(Msg::RulesEditorValidationPending)),
                );
            }
            ValidationState::Validating => {
                section = section.child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(palette.text_secondary)
                        .child(shell_formatter.text(Msg::RulesEditorValidationChecking)),
                );
            }
            ValidationState::Valid => {}
            ValidationState::Invalid {
                diagnostics,
                truncated,
            } => {
                let references = category_references(view, cx);
                let text = self.model.session().map_or("", RuleEditorSession::text);
                let details: Vec<_> = diagnostics
                    .iter()
                    .map(|diagnostic| {
                        let location = diagnostic
                            .location
                            .as_ref()
                            .map(|loc| {
                                shell_formatter.text_with(
                                    Msg::RulesEditorDiagnosticLocation,
                                    &[
                                        Arg::Line.with(&loc.line.to_string()),
                                        Arg::Column.with(&loc.column.to_string()),
                                    ],
                                )
                            })
                            .unwrap_or_default();
                        (
                            format!("{} · {} · {}", diagnostic.code, location, diagnostic.path),
                            references
                                .as_ref()
                                .and_then(|(items, choices)| {
                                    category_problem(text, diagnostic, items, choices)
                                })
                                .map_or_else(
                                    || shell_formatter.rule_diagnostic_message(diagnostic),
                                    |problem| category_problem_message(shell_formatter, &problem),
                                ),
                        )
                    })
                    .collect();
                let copy = details
                    .iter()
                    .map(|(location, message)| format!("{location}\n{message}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                let title = shell_formatter.text_with(
                    Msg::RulesEditorValidationInvalidCount,
                    &[Arg::Count.with(&diagnostics.len().to_string())],
                );
                for (index, (location, message)) in details.into_iter().enumerate() {
                    let copy = copy.clone();
                    let title_row = div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(space.s)
                        .when(index == 0, |row| {
                            row.child(div().ramp(ui, Ramp::BodyStrong).child(title.clone()))
                                .child(
                                    ui.button(
                                        "rule-diagnostics-copy",
                                        Density::Compact,
                                        ButtonContent::IconLabel(
                                            IconName::Copy,
                                            shell_formatter.text(Msg::RulesEditorCopyDiagnostics),
                                        ),
                                    )
                                    .on_click(
                                        move |_, _, cx| {
                                            cx.write_to_clipboard(
                                                gpui_kit::ClipboardItem::new_string(copy.clone()),
                                            )
                                        },
                                    ),
                                )
                        });
                    let contents = div()
                        .flex()
                        .flex_col()
                        .gap(space.xxs)
                        .w_full()
                        .min_w(px(0.))
                        .child(title_row)
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .font(ui.mono_font())
                                .whitespace_normal()
                                .child(location),
                        )
                        .child(
                            div()
                                .ramp(ui, Ramp::Body)
                                .whitespace_normal()
                                .child(message),
                        );
                    section = section.child(ui.info_bar_custom(InfoBarStyle::Critical, contents));
                }
                if *truncated {
                    section = section.child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_secondary)
                            .child(shell_formatter.text_with(
                                Msg::RulesEditorDiagnosticsTruncated,
                                &[Arg::Count.with(&diagnostics.len().to_string())],
                            )),
                    );
                }
            }
            ValidationState::Failed(error) => {
                let colors = ui.info_bar_colors(InfoBarStyle::Critical);
                section = section.child(
                    ui.card()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(space.s)
                        .p(space.s)
                        .bg(colors.background)
                        .border_color(colors.border)
                        .text_color(colors.foreground)
                        .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(space.xxs)
                                .child(div().ramp(ui, Ramp::Caption).child(shell_formatter.text(
                                    if error.is_busy() {
                                        Msg::DayBusy
                                    } else {
                                        Msg::RulesEditorValidationFailed
                                    },
                                )))
                                .child(
                                    div()
                                        .ramp(ui, Ramp::Caption)
                                        .font(ui.mono_font())
                                        .text_color(colors.secondary)
                                        .child(error.code().to_string()),
                                ),
                        ),
                );
            }
        }
        section
    }

    pub(super) fn render_editor_action_bar(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        session: &RuleEditorSession,
        cx: &Context<RulesScreen>,
    ) -> Div {
        let shell_formatter = view.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;
        let can_preview = self.model.can_preview();
        let can_save = self.model.can_save();
        let saving = session.saving == MutationActivity::Busy;

        let preview_content = ButtonContent::IconLabel(
            IconName::Eye,
            shell_formatter.text(Msg::RulesEditorActionPreview),
        );
        let preview_btn = if can_preview {
            ui.button("rule-editor-preview", Density::Standard, preview_content)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.preview_rule_editor(cx);
                }))
        } else {
            ui.disabled_button("rule-editor-preview", Density::Standard, preview_content)
        };

        let save_label = if saving {
            shell_formatter.text(Msg::RulesEditorActionSaving)
        } else {
            shell_formatter.text(Msg::RulesEditorActionSave)
        };
        let save_content = ButtonContent::Label(save_label);
        let save_btn = if can_save {
            ui.accent_button("rule-editor-save", Density::Standard, save_content)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.save_rule_editor(cx);
                }))
        } else {
            ui.button_in_state(
                "rule-editor-save",
                Density::Standard,
                save_content,
                crate::app::widgets::ButtonStyle::Accent,
                crate::app::widgets::ControlState::Disabled,
            )
        };

        let cancel_content = ButtonContent::Label(shell_formatter.text(Msg::RulesActionCancel));
        let cancel_btn = if saving {
            ui.disabled_button("rule-editor-cancel", Density::Standard, cancel_content)
        } else {
            ui.button("rule-editor-cancel", Density::Standard, cancel_content)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.request_close_rule_editor(cx);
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
                    .child(save_btn),
            )
            .children(preview_hint)
    }
}

pub(in crate::app::shell) fn ms_to_duration(millis: i64) -> Duration {
    Duration::from_millis(u64::try_from(millis.max(0)).unwrap_or(0))
}

/// Active categories and their copyable rule references, once the category catalog has loaded.
fn category_references(
    view: &RuleEditorView<'_>,
    cx: &gpui_kit::App,
) -> Option<(Vec<crate::model::CategoryItem>, Vec<CategoryChoice>)> {
    use crate::format::categories::CategoryFormat as _;
    let formatter = view.context.env.read(cx).formatter;
    let crate::model::LoadState::Ready(catalog) =
        view.categories.read(cx).model().categories_state()
    else {
        return None;
    };
    let items: Vec<_> = catalog.active_items().into_iter().cloned().collect();
    let choices = category_choices(&items, |item| formatter.category_name(&item.display_name));
    Some((items, choices))
}

/// Explains an unresolved `category` reference with the value the author wrote.
fn category_problem_message(
    formatter: crate::format::Formatter,
    problem: &CategoryProblem,
) -> String {
    match problem {
        CategoryProblem::Missing {
            value,
            suggestion: Some(suggestion),
        } => formatter.text_with(
            Msg::RulesDiagCategorySuggestion,
            &[Arg::Value.with(value), Arg::Name.with(suggestion)],
        ),
        CategoryProblem::Missing {
            value,
            suggestion: None,
        } => formatter.text_with(Msg::RulesDiagCategoryMissing, &[Arg::Value.with(value)]),
        CategoryProblem::Ambiguous { value } => {
            formatter.text_with(Msg::RulesDiagCategoryAmbiguous, &[Arg::Value.with(value)])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub(super) fn diagnostic_reveal_keeps_the_whole_row_and_half_a_line_clearance() {
        assert_eq!(
            diagnostic_scroll_top(px(0.), 15, px(20.), px(320.)),
            px(10.)
        );
        assert_eq!(
            diagnostic_scroll_top(px(0.), 40, px(20.), px(320.)),
            px(510.)
        );
        assert_eq!(
            diagnostic_scroll_top(px(140.), 15, px(20.), px(320.)),
            px(140.)
        );
        assert_eq!(
            diagnostic_scroll_top(px(140.), 0, px(20.), px(320.)),
            px(0.)
        );
        let viewport = px(EDITOR_TEXTAREA_HEIGHT) - px(4.) * 2. - px(EDITOR_FOCUS_BORDER_HEIGHT);
        for row_height in [px(20.), px(24.)] {
            for line in [15_u16, 17] {
                let top = diagnostic_scroll_top(px(0.), usize::from(line), row_height, viewport);
                assert_eq!(
                    row_height * f32::from(line + 1) - top + row_height * 0.5,
                    viewport
                );
            }
        }
    }
    #[test]
    fn template_changes_request_text_sync_without_resynchronizing_the_key() {
        let mut panel = RuleEditorPanel::default();
        panel.open_new(AuthoredRuleKind::Classification, None);
        assert_eq!(panel.take_inputs_dirty(), (true, true));
        let _ = panel.set_new_key("user.example".into(), None);
        let _ = panel.take_inputs_dirty();
        let _ = panel.set_new_kind(AuthoredRuleKind::Privacy, None);
        assert_eq!(panel.take_inputs_dirty(), (false, true));
        let _ = panel.set_text("hand-written rules".into());
        let _ = panel.take_inputs_dirty();
        let _ = panel.set_new_kind(AuthoredRuleKind::Classification, None);
        assert_eq!(panel.take_inputs_dirty(), (false, false));
    }
}
