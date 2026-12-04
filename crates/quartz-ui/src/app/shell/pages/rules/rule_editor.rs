//! Rule-set text editor pane: create/edit/override flows, multi-line monospace editor, debounced
//! validation with localized diagnostics, 7-day impact preview, stale reload, and dirty-leave
//! confirmation.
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
        PREVIEW_MAX_SAMPLES, RuleKind, RulePreviewSample, RulePreviewStatistics,
        RuleSetIdentityField, RuleSetSource, RuleView,
    },
    topic::LocalDate,
};

use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::pages::rules::{RulesScreen, host::RulesEvent},
        widgets::{ButtonContent, InfoBarStyle, RampExt as _, Segment, Widgets},
    },
    format::{Arg, Msg},
    layout::ChartArrangement,
    link::{LoadDataError, LoadDataErrorCode, RequestCoreError},
    model::{
        ClassificationRulePrefill, EditorLoadState, LeaveConfirmation, LeaveDecision, LeaveTarget,
        MutationActivity, PreviewState, ProgressUpdate, RuleEditorEffect, RuleEditorMode,
        RuleEditorSession, RulesTab, SaveOutcome, VALIDATE_DEBOUNCE_DELAY, ValidateRuleSetKeyError,
        ValidationState, valid_parents_for_kind,
    },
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

impl RulesScreen {
    /// Synchronizes GPUI input entities with pending programmatic model updates (such as async
    /// export loads, stale reloads, or template switches) during render where `Window` is live.
    pub(in crate::app::shell) fn sync_rule_editor_inputs_if_needed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell_formatter = self.context.env.read(cx).formatter;

        let text_was_synced = self.state.rule_editor_text_input.is_dirty();
        if self.state.rule_editor_key_input.take_dirty()
            && let Some(session) = self.state.rule_editor.session()
            && let RuleEditorMode::CreateNew { key, .. } = &session.mode
        {
            let initial = key.clone();
            let placeholder = shell_formatter.text(Msg::RulesEditorKeyPlaceholder);
            self.sync_rule_editor_key_input(&initial, placeholder, window, cx);
        }
        if self.state.rule_editor_text_input.take_dirty()
            && let Some(session) = self.state.rule_editor.session()
        {
            let initial = session.text().to_owned();
            let placeholder = shell_formatter.text(Msg::RulesEditorTextPlaceholder);
            self.sync_rule_editor_text_input(&initial, placeholder, window, cx);
        }
        self.sync_rule_editor_diagnostics(text_was_synced, cx);
    }

    pub(super) fn sync_rule_editor_diagnostics(&mut self, force: bool, cx: &mut Context<Self>) {
        let shell_page = self.context.nav.read(cx).page;
        let shell_formatter = self.context.env.read(cx).formatter;
        let shell_text_scale = self.context.env.read(cx).text_scale;

        use gpui_kit::{
            base::input::{
                Diagnostic, GutterDecoration, Position, RangeDecoration, RangeDecorationStyle,
            },
            component::ActiveTheme as _,
        };
        let diagnostics = self
            .state
            .rule_editor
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
        let geometry_ready = self
            .state
            .rule_editor_text_input
            .state
            .as_ref()
            .is_some_and(|editor| {
                let state = editor.read(cx);
                state.line_height().is_some()
                    && state
                        .text_bounds()
                        .is_some_and(|bounds| bounds.size.height > px(0.))
            });
        if !force
            && geometry_ready
            && diagnostics == self.state.rule_editor_diagnostics
            && self.state.rule_editor_diagnostic_palette == Some((critical, background))
        {
            return;
        }
        self.state.rule_editor_diagnostics = diagnostics.clone();
        self.state.rule_editor_diagnostic_palette =
            geometry_ready.then_some((critical, background));
        if !geometry_ready
            && !diagnostics.is_empty()
            && self.state.rule_editor.is_open()
            && (shell_page == crate::app::shell::Page::Rules)
            && self.state.rules.active_tab() == RulesTab::RuleSets
        {
            // Recompute after the first layout supplies the actual line height and viewport.
            cx.notify();
        }
        let Some(editor) = self.state.rule_editor_text_input.state.clone() else {
            return;
        };
        let formatter = shell_formatter;
        let (gutter, ranges) = editor.update(cx, |state, cx| {
            if let Some(marks) = state.diagnostics_mut() {
                marks.clear();
            }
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
                if let (Ok(row), Ok(column)) = (
                    u32::try_from(line),
                    u32::try_from(location.column.saturating_sub(1)),
                ) && let Some(marks) = state.diagnostics_mut()
                {
                    marks.push(
                        Diagnostic::new(
                            Position::new(row, column)
                                ..Position::new(row, column.saturating_add(10)),
                            formatter.rule_diagnostic_message(&diagnostic),
                        )
                        .with_code(diagnostic.code),
                    );
                }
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
        if let Some(marks) = &self.state.rule_editor_gutter {
            marks.set(gutter, cx);
        } else {
            self.state.rule_editor_gutter = Some(editor.update(cx, |state, cx| {
                state.create_gutter_decorations_collection(gutter, cx)
            }));
        }
        if let Some(marks) = &self.state.rule_editor_error_background {
            marks.set(ranges, cx);
        } else {
            self.state.rule_editor_error_background = Some(editor.update(cx, |state, cx| {
                state.create_range_decorations_collection(ranges, cx)
            }));
        }
    }

    pub(super) fn sync_rule_editor_key_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.state.rule_editor_key_input.state.clone() {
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
                let before_text = this
                    .state
                    .rule_editor
                    .session()
                    .map(|session| session.text().to_owned());
                let effect = this
                    .state
                    .rule_editor
                    .set_new_key(value, this.state.rules.tree());
                let after_text = this
                    .state
                    .rule_editor
                    .session()
                    .map(|session| session.text().to_owned());
                if before_text != after_text {
                    this.state.rule_editor_text_input.mark_dirty();
                }
                this.run_rule_editor_effect(effect, cx);
                cx.notify();
            }
        })
        .detach();
        self.state.rule_editor_key_input.state = Some(input);
    }

    pub(super) fn sync_rule_editor_text_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.state.rule_editor_text_input.state.clone() {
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
                let effect = this.state.rule_editor.set_text(value);
                this.run_rule_editor_effect(effect, cx);
                cx.notify();
            }
        })
        .detach();
        self.state.rule_editor_text_input.state = Some(editor);
    }

    /// Opens the text editor for an existing user rule set and loads its canonical text.
    pub(in crate::app::shell) fn open_edit_rule_set(
        &mut self,
        key: String,
        kind: RuleKind,
        base_version: u32,
        cx: &mut Context<Self>,
    ) {
        let effect = self.state.open_edit_rule_set(key, kind, base_version);
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    /// Opens the text editor in create mode for a brand-new `user.<slug>` rule set.
    pub(in crate::app::shell) fn open_new_rule_set(&mut self, cx: &mut Context<Self>) {
        if self.state.rule_editor.is_open() {
            self.leave_rule_editor_or(LeaveTarget::OpenNewRuleSet, cx);
            return;
        }
        if self
            .state
            .rule_import
            .session()
            .is_some_and(|session| session.importing == MutationActivity::Busy)
        {
            return;
        }
        self.state.open_new_rule_set();
        cx.notify();
    }

    /// Opens the text editor to create a user child set overriding or disabling a built-in rule.
    pub(in crate::app::shell) fn open_override_child_rule_set(
        &mut self,
        parent: String,
        kind: RuleKind,
        rule_id: String,
        target: String,
        cx: &mut Context<Self>,
    ) {
        let effect = self
            .state
            .open_override_child_rule_set(parent, kind, rule_id, target);
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    /// Opens the text editor in create mode with a classification template prefilled for an
    /// unclassified entity and switches to the Rule sets tab so the editor is visible.
    pub(in crate::app::shell) fn open_prefilled_classification_rule_set(
        &mut self,
        prefill: ClassificationRulePrefill,
        cx: &mut Context<Self>,
    ) {
        let effect = self.state.open_prefilled_classification_rule_set(prefill);
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    pub(in crate::app::shell) fn open_privacy_rule(
        &mut self,
        condition: crate::model::rule_editor::PrefilledCondition,
        cx: &mut Context<Self>,
    ) {
        let shell_formatter = self.context.env.read(cx).formatter;

        let comment = shell_formatter.text(Msg::TodayDetailsPrivacyComment);
        let effect = self.state.open_privacy_rule(condition, &comment);
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    /// Guards navigation or closing while the rule editor is open with unsaved edits.
    pub(in crate::app::shell) fn leave_rule_editor_or(
        &mut self,
        target: LeaveTarget,
        cx: &mut Context<Self>,
    ) {
        match self.state.request_leave_rule_editor(target) {
            LeaveDecision::Proceed(target) => {
                self.apply_leave_target(target, cx);
            }
            LeaveDecision::NeedsConfirm => {
                cx.notify();
            }
            LeaveDecision::Busy => {}
        }
    }

    /// Requests closing the rule editor (asks inline confirm if dirty).
    pub(in crate::app::shell) fn request_close_rule_editor(&mut self, cx: &mut Context<Self>) {
        self.leave_rule_editor_or(LeaveTarget::CloseEditor, cx);
    }

    /// Cancels a pending unsaved-change confirmation and stays in the editor.
    pub(in crate::app::shell) fn cancel_leave_rule_editor(&mut self, cx: &mut Context<Self>) {
        self.state.cancel_leave_rule_editor();
        cx.notify();
    }

    pub(super) fn confirm_leave_rule_editor(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.state.confirm_leave_rule_editor() else {
            return;
        };
        self.apply_leave_target(target, cx);
    }

    pub(super) fn apply_leave_target(&mut self, target: LeaveTarget, cx: &mut Context<Self>) {
        match target {
            LeaveTarget::CloseEditor => {
                self.state.pending_leave_page = None;
                cx.notify();
            }
            LeaveTarget::OpenNewRuleSet => {
                self.open_new_rule_set(cx);
            }
            LeaveTarget::OpenImport => {
                self.state.pending_leave_page = None;
                self.open_rule_import_now(cx);
            }
            LeaveTarget::SelectRuleSet(key) => {
                self.state.pending_leave_page = None;
                let effect = self.state.rules.select(key);
                self.run_rules_effect(effect, cx);
                cx.notify();
            }
            LeaveTarget::SwitchTab(tab) => {
                self.state.pending_leave_page = None;
                self.state.rules.set_active_tab(tab);
                if tab == RulesTab::Unclassified {
                    self.open_unclassified_tab(cx);
                }
                cx.notify();
            }
            LeaveTarget::LeavePage => {
                if let Some(page) = self.state.pending_leave_page.take() {
                    cx.emit(RulesEvent::LeavePage(page));
                }
                cx.notify();
            }
        }
    }

    pub(in crate::app::shell) fn set_rule_editor_kind(
        &mut self,
        kind: RuleKind,
        cx: &mut Context<Self>,
    ) {
        let effect = self.state.set_rule_editor_kind(kind);
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn set_rule_editor_parent(
        &mut self,
        parent: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let effect = self.state.set_rule_editor_parent(parent);
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn retry_rule_editor_load(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.rule_editor.retry_load();
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    pub(in crate::app::shell) fn reload_rule_editor_stale(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.state.rule_editor.session() {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                session.text().to_owned(),
            ));
        }
        self.state.rule_editor_validate_task = None;
        let effect = self.state.rule_editor.reload_after_stale();
        let tree_effect = self.state.rules.reload_tree();
        self.run_rules_effect(tree_effect, cx);
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn preview_rule_editor(&mut self, cx: &mut Context<Self>) {
        let shell_today = self.context.env.read(cx).today;

        let today = shell_today;
        let effect = self.state.rule_editor.request_preview(today);
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn save_rule_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(key_input) = self.state.rule_editor_key_input.state.as_ref()
            && matches!(
                self.state
                    .rule_editor
                    .session()
                    .map(|session| &session.mode),
                Some(RuleEditorMode::CreateNew { .. })
            )
        {
            let value = key_input.read(cx).value().to_string();
            let _ = self
                .state
                .rule_editor
                .set_new_key(value, self.state.rules.tree());
        }
        if let Some(text_input) = self.state.rule_editor_text_input.state.as_ref()
            && matches!(
                self.state
                    .rule_editor
                    .session()
                    .map(|session| &session.load_state),
                Some(EditorLoadState::Ready)
            )
        {
            let value = text_input.read(cx).value().to_string();
            let _ = self.state.rule_editor.set_text(value);
        }
        let effect = self.state.rule_editor.submit_save(self.state.rules.tree());
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn run_rule_editor_effect(
        &mut self,
        effect: RuleEditorEffect,
        cx: &mut Context<Self>,
    ) {
        let shell_link = self.context.env.read(cx).link.clone();

        match effect {
            RuleEditorEffect::None => {}
            RuleEditorEffect::ExportText { key, generation } => {
                let Some(link) = shell_link.clone() else {
                    let next = self.state.rule_editor.apply_export_loaded(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    self.run_rule_editor_effect(next, cx);
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.export_rule_set_text(key).await;
                    let _ = this.update(cx, |this, cx| {
                        let loaded_ok = result.is_ok();
                        let next = this
                            .state
                            .rule_editor
                            .apply_export_loaded(generation, result);
                        if loaded_ok {
                            this.state.rule_editor_text_input.mark_dirty();
                        }
                        this.run_rule_editor_effect(next, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            RuleEditorEffect::ReloadStale { key, generation } => {
                let Some(link) = shell_link.clone() else {
                    let next = self.state.rule_editor.apply_stale_reloaded(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    self.run_rule_editor_effect(next, cx);
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = async {
                        let detail = link.get_rule_set(key.clone(), RuleView::Own).await?;
                        let exported = link.export_rule_set_text(key).await?;
                        if detail.versions != exported.versions {
                            return Err(LoadDataError::Stale);
                        }
                        Ok((detail.version, exported))
                    }
                    .await;
                    let _ = this.update(cx, |this, cx| {
                        let loaded_ok = result.is_ok();
                        let next = this
                            .state
                            .rule_editor
                            .apply_stale_reloaded(generation, result);
                        if loaded_ok {
                            this.state.rule_editor_text_input.mark_dirty();
                        }
                        this.run_rule_editor_effect(next, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            RuleEditorEffect::ScheduleValidate { generation } => {
                let delay = cx.background_executor().timer(VALIDATE_DEBOUNCE_DELAY);
                self.state.rule_editor_validate_task = Some(cx.spawn(async move |this, cx| {
                    delay.await;
                    let _ = this.update(cx, |this, cx| {
                        let next = this.state.rule_editor.trigger_validate(generation);
                        this.run_rule_editor_effect(next, cx);
                        cx.notify();
                    });
                }));
            }
            RuleEditorEffect::Validate {
                request,
                generation,
            } => {
                let Some(link) = shell_link.clone() else {
                    self.state.rule_editor.apply_validation_finished(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.validate_rule_set_text(request).await;
                    let _ = this.update(cx, |this, cx| {
                        this.state
                            .rule_editor
                            .apply_validation_finished(generation, result);
                        cx.notify();
                    });
                })
                .detach();
            }
            RuleEditorEffect::Preview {
                request,
                buffer_generation,
                preview_generation,
            } => {
                let Some(link) = shell_link.clone() else {
                    self.state.rule_editor.apply_preview_finished(
                        buffer_generation,
                        preview_generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                let (progress_tx, mut progress_rx) = tokio::sync::watch::channel(None);
                cx.spawn(async move |this, cx| {
                    while progress_rx.changed().await.is_ok() {
                        let Some(progress) = *progress_rx.borrow_and_update() else {
                            continue;
                        };
                        let keep_listening = this
                            .update(cx, |this, cx| {
                                if this.state.rule_editor.apply_preview_progress(
                                    buffer_generation,
                                    preview_generation,
                                    progress,
                                ) == ProgressUpdate::Applied
                                {
                                    cx.notify();
                                    true
                                } else {
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !keep_listening {
                            break;
                        }
                    }
                })
                .detach();
                cx.spawn(async move |this, cx| {
                    let result = link.preview_rules(request, progress_tx).await;
                    let _ = this.update(cx, |this, cx| {
                        this.state.rule_editor.apply_preview_finished(
                            buffer_generation,
                            preview_generation,
                            result,
                        );
                        cx.notify();
                    });
                })
                .detach();
            }
            RuleEditorEffect::Save {
                request,
                generation,
            } => {
                let Some(link) = shell_link.clone() else {
                    let _ = self.state.rule_editor.apply_save_finished(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.edit_rule_set(request).await;
                    let _ = this.update(cx, |this, cx| {
                        match this
                            .state
                            .rule_editor
                            .apply_save_finished(generation, result)
                        {
                            SaveOutcome::Saved { key } => {
                                this.state.rule_editor_validate_task = None;
                                this.state.pending_leave_page = None;
                                let next = this.state.rules.reload_tree_selecting(key);
                                this.run_rules_effect(next, cx);
                                this.on_rules_mutated(cx);
                            }
                            SaveOutcome::Ignored | SaveOutcome::Failed => {}
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// Renders the rule-set text editor pane (header, notices, create metadata, monospace editor,
    /// diagnostics list, action bar, and 7-day preview).
    pub(in crate::app::shell) fn render_rule_editor_pane(
        &self,
        ui: &Widgets<'_>,
        arrangement: ChartArrangement,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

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

        let Some(session) = self.state.rule_editor.session() else {
            return card.into_any_element();
        };

        let header = self.render_editor_header(ui, session, cx);
        let notices = self.render_editor_notices(ui, session, cx);

        let body = match &session.load_state {
            EditorLoadState::Loading => div()
                .py(space.l)
                .ramp(ui, Ramp::Body)
                .text_color(ui.palette.text_secondary)
                .child(shell_formatter.text(Msg::RulesEditorLoading))
                .into_any_element(),
            EditorLoadState::Failed(error) => self
                .render_editor_load_failed(ui, error, cx)
                .into_any_element(),
            EditorLoadState::Ready => self
                .render_editor_ready_body(ui, session, cx)
                .into_any_element(),
        };

        card.child(header)
            .children(notices)
            .child(body)
            .into_any_element()
    }

    pub(in crate::app::shell) fn render_validation_state(
        &self,
        ui: &Widgets<'_>,
        validation: &ValidationState,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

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
                            shell_formatter.rule_diagnostic_message(diagnostic),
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
        ui: &Widgets<'_>,
        session: &RuleEditorSession,
        cx: &Context<Self>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;
        let can_preview = self.state.rule_editor.can_preview();
        let can_save = self.state.rule_editor.can_save();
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
}
