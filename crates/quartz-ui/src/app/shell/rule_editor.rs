//! Rule-set text editor pane: create/edit/override flows, multi-line monospace editor, debounced
//! validation with localized diagnostics, 7-day impact preview, stale reload, and dirty-leave
//! confirmation.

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
use quartz_protocol::{
    ErrorKind,
    rules::{
        PREVIEW_MAX_SAMPLES, RuleKind, RulePreviewSample, RulePreviewStatistics,
        RuleSetIdentityField, RuleSetSource, RuleView, RulesPreviewResponse,
    },
    topic::LocalDate,
};

use super::{AppShell, InputSyncState};
use crate::{
    app::{
        metrics::{Density, Ramp},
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
pub(super) const EDITOR_TEXTAREA_HEIGHT: f32 = 328.;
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

impl AppShell {
    /// Synchronizes GPUI input entities with pending programmatic model updates (such as async
    /// export loads, stale reloads, or template switches) during render where `Window` is live.
    pub(super) fn sync_rule_editor_inputs_if_needed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text_was_synced = self.rule_editor_text_sync == InputSyncState::NeedsSync;
        if self.rule_editor_key_sync == InputSyncState::NeedsSync {
            self.rule_editor_key_sync = InputSyncState::Synced;
            if let Some(session) = self.rule_editor.session()
                && let RuleEditorMode::CreateNew { key, .. } = &session.mode
            {
                let initial = key.clone();
                let placeholder = self.formatter.text(Msg::RulesEditorKeyPlaceholder);
                self.sync_rule_editor_key_input(&initial, placeholder, window, cx);
            }
        }
        if self.rule_editor_text_sync == InputSyncState::NeedsSync {
            self.rule_editor_text_sync = InputSyncState::Synced;
            if let Some(session) = self.rule_editor.session() {
                let initial = session.text().to_owned();
                let placeholder = self.formatter.text(Msg::RulesEditorTextPlaceholder);
                self.sync_rule_editor_text_input(&initial, placeholder, window, cx);
            }
        }
        self.sync_rule_editor_diagnostics(text_was_synced, cx);
    }

    fn sync_rule_editor_diagnostics(&mut self, force: bool, cx: &mut Context<Self>) {
        use gpui_kit::{
            base::input::{
                Diagnostic, GutterDecoration, Position, RangeDecoration, RangeDecorationStyle,
            },
            component::ActiveTheme as _,
        };
        let diagnostics = self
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
        let geometry_ready = self.rule_editor_text_input.as_ref().is_some_and(|editor| {
            let state = editor.read(cx);
            state.line_height().is_some()
                && state
                    .text_bounds()
                    .is_some_and(|bounds| bounds.size.height > px(0.))
        });
        if !force
            && geometry_ready
            && diagnostics == self.rule_editor_diagnostics
            && self.rule_editor_diagnostic_palette == Some((critical, background))
        {
            return;
        }
        self.rule_editor_diagnostics = diagnostics.clone();
        self.rule_editor_diagnostic_palette = geometry_ready.then_some((critical, background));
        if !geometry_ready
            && !diagnostics.is_empty()
            && self.rule_editor.is_open()
            && self.page == super::Page::Rules
            && self.rules.active_tab() == RulesTab::RuleSets
        {
            // Recompute after the first layout supplies the actual line height and viewport.
            cx.notify();
        }
        let Some(editor) = self.rule_editor_text_input.clone() else {
            return;
        };
        let formatter = self.formatter;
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
                    .unwrap_or(px(20.) * self.text_scale.current().for_gpui());
                let viewport = state
                    .text_bounds()
                    .map(|bounds| bounds.size.height)
                    .filter(|height| *height > px(0.))
                    .unwrap_or(px(EDITOR_TEXTAREA_HEIGHT) * self.text_scale.current().for_gpui());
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
        if let Some(marks) = &self.rule_editor_gutter {
            marks.set(gutter, cx);
        } else {
            self.rule_editor_gutter = Some(editor.update(cx, |state, cx| {
                state.create_gutter_decorations_collection(gutter, cx)
            }));
        }
        if let Some(marks) = &self.rule_editor_error_background {
            marks.set(ranges, cx);
        } else {
            self.rule_editor_error_background = Some(editor.update(cx, |state, cx| {
                state.create_range_decorations_collection(ranges, cx)
            }));
        }
    }

    fn sync_rule_editor_key_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.rule_editor_key_input.clone() {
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
                    .rule_editor
                    .session()
                    .map(|session| session.text().to_owned());
                let effect = this.rule_editor.set_new_key(value, this.rules.tree());
                let after_text = this
                    .rule_editor
                    .session()
                    .map(|session| session.text().to_owned());
                if before_text != after_text {
                    this.rule_editor_text_sync = InputSyncState::NeedsSync;
                }
                this.run_rule_editor_effect(effect, cx);
                cx.notify();
            }
        })
        .detach();
        self.rule_editor_key_input = Some(input);
    }

    fn sync_rule_editor_text_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.rule_editor_text_input.clone() {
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
                let effect = this.rule_editor.set_text(value);
                this.run_rule_editor_effect(effect, cx);
                cx.notify();
            }
        })
        .detach();
        self.rule_editor_text_input = Some(editor);
    }

    /// Opens the text editor for an existing user rule set and loads its canonical text.
    pub(super) fn open_edit_rule_set(
        &mut self,
        key: String,
        kind: RuleKind,
        base_version: u32,
        cx: &mut Context<Self>,
    ) {
        self.close_rule_import_silently();
        self.rule_editor_validate_task = None;
        self.pending_leave_page = None;
        let effect = self.rule_editor.open_edit(key, kind, base_version);
        self.rule_editor_text_sync = InputSyncState::NeedsSync;
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    /// Opens the text editor in create mode for a brand-new `user.<slug>` rule set.
    pub(super) fn open_new_rule_set(&mut self, cx: &mut Context<Self>) {
        if self.rule_editor.is_open() {
            self.leave_rule_editor_or(LeaveTarget::OpenNewRuleSet, cx);
            return;
        }
        if self
            .rule_import
            .session()
            .is_some_and(|session| session.importing == MutationActivity::Busy)
        {
            return;
        }
        self.close_rule_import_silently();
        self.rule_editor_validate_task = None;
        self.pending_leave_page = None;
        let default_kind = self
            .rules
            .selected_node()
            .map_or(RuleKind::Classification, |node| node.kind);
        self.rule_editor.open_new(default_kind, self.rules.tree());
        self.rule_editor_key_sync = InputSyncState::NeedsSync;
        self.rule_editor_text_sync = InputSyncState::NeedsSync;
        cx.notify();
    }

    /// Opens the text editor to create a user child set overriding or disabling a built-in rule.
    pub(super) fn open_override_child_rule_set(
        &mut self,
        parent: String,
        kind: RuleKind,
        rule_id: String,
        target: String,
        cx: &mut Context<Self>,
    ) {
        self.close_rule_import_silently();
        self.rule_editor_validate_task = None;
        self.pending_leave_page = None;
        let effect =
            self.rule_editor
                .open_override_child(parent, kind, &rule_id, target, self.rules.tree());
        self.rule_editor_key_sync = InputSyncState::NeedsSync;
        self.rule_editor_text_sync = InputSyncState::NeedsSync;
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    /// Opens the text editor in create mode with a classification template prefilled for an
    /// unclassified entity and switches to the Rule sets tab so the editor is visible.
    pub(super) fn open_prefilled_classification_rule_set(
        &mut self,
        prefill: ClassificationRulePrefill,
        cx: &mut Context<Self>,
    ) {
        self.close_rule_import_silently();
        self.rule_editor_validate_task = None;
        self.pending_leave_page = None;
        self.rules.set_active_tab(RulesTab::RuleSets);
        let effect = self
            .rule_editor
            .open_prefilled_classification(prefill, self.rules.tree());
        self.rule_editor_key_sync = InputSyncState::NeedsSync;
        self.rule_editor_text_sync = InputSyncState::NeedsSync;
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn open_privacy_rule(
        &mut self,
        condition: crate::model::rule_editor::PrefilledCondition,
        cx: &mut Context<Self>,
    ) {
        self.close_rule_import_silently();
        self.rule_editor_validate_task = None;
        self.pending_leave_page = None;
        self.rules.set_active_tab(RulesTab::RuleSets);
        let comment = self.formatter.text(Msg::TodayDetailsPrivacyComment);
        let effect =
            self.rule_editor
                .open_prefilled_privacy(condition, &comment, self.rules.tree());
        self.rule_editor_key_sync = InputSyncState::NeedsSync;
        self.rule_editor_text_sync = InputSyncState::NeedsSync;
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    /// Guards navigation or closing while the rule editor is open with unsaved edits.
    pub(super) fn leave_rule_editor_or(&mut self, target: LeaveTarget, cx: &mut Context<Self>) {
        match self.rule_editor.request_leave(target) {
            LeaveDecision::Proceed(target) => {
                self.rule_editor_validate_task = None;
                self.pending_leave_page = None;
                self.apply_leave_target(target, cx);
            }
            LeaveDecision::NeedsConfirm => {
                cx.notify();
            }
            LeaveDecision::Busy => {}
        }
    }

    /// Requests closing the rule editor (asks inline confirm if dirty).
    pub(super) fn request_close_rule_editor(&mut self, cx: &mut Context<Self>) {
        self.leave_rule_editor_or(LeaveTarget::CloseEditor, cx);
    }

    /// Cancels a pending unsaved-change confirmation and stays in the editor.
    pub(super) fn cancel_leave_rule_editor(&mut self, cx: &mut Context<Self>) {
        self.pending_leave_page = None;
        self.rule_editor.cancel_leave();
        cx.notify();
    }

    fn confirm_leave_rule_editor(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.rule_editor.confirm_leave() else {
            return;
        };
        self.rule_editor_validate_task = None;
        self.apply_leave_target(target, cx);
    }

    fn apply_leave_target(&mut self, target: LeaveTarget, cx: &mut Context<Self>) {
        match target {
            LeaveTarget::CloseEditor => {
                self.pending_leave_page = None;
                cx.notify();
            }
            LeaveTarget::OpenNewRuleSet => {
                self.open_new_rule_set(cx);
            }
            LeaveTarget::OpenImport => {
                self.pending_leave_page = None;
                self.open_rule_import_now(cx);
            }
            LeaveTarget::SelectRuleSet(key) => {
                self.pending_leave_page = None;
                let effect = self.rules.select(key);
                self.run_rules_effect(effect, cx);
                cx.notify();
            }
            LeaveTarget::SwitchTab(tab) => {
                self.pending_leave_page = None;
                self.rules.set_active_tab(tab);
                if tab == RulesTab::Unclassified {
                    self.open_unclassified_tab(cx);
                }
                cx.notify();
            }
            LeaveTarget::LeavePage => {
                if let Some(page) = self.pending_leave_page.take() {
                    self.page = page;
                    self.hover = None;
                    self.cancel_details(cx);
                }
                cx.notify();
            }
        }
    }

    pub(super) fn set_rule_editor_kind(&mut self, kind: RuleKind, cx: &mut Context<Self>) {
        let before_text = self
            .rule_editor
            .session()
            .map(|session| session.text().to_owned());
        let effect = self.rule_editor.set_new_kind(kind, self.rules.tree());
        let after_text = self
            .rule_editor
            .session()
            .map(|session| session.text().to_owned());
        if before_text != after_text {
            self.rule_editor_text_sync = InputSyncState::NeedsSync;
        }
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    fn set_rule_editor_parent(&mut self, parent: Option<String>, cx: &mut Context<Self>) {
        let before_text = self
            .rule_editor
            .session()
            .map(|session| session.text().to_owned());
        let effect = self.rule_editor.set_new_parent(parent, self.rules.tree());
        let after_text = self
            .rule_editor
            .session()
            .map(|session| session.text().to_owned());
        if before_text != after_text {
            self.rule_editor_text_sync = InputSyncState::NeedsSync;
        }
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    fn retry_rule_editor_load(&mut self, cx: &mut Context<Self>) {
        let effect = self.rule_editor.retry_load();
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn reload_rule_editor_stale(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.rule_editor.session() {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                session.text().to_owned(),
            ));
        }
        self.rule_editor_validate_task = None;
        let effect = self.rule_editor.reload_after_stale();
        let tree_effect = self.rules.reload_tree();
        self.run_rules_effect(tree_effect, cx);
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    fn preview_rule_editor(&mut self, cx: &mut Context<Self>) {
        let today = self
            .day_snapshot()
            .map(|snapshot| snapshot.logical_date)
            .unwrap_or_else(|| self.day.date());
        let effect = self.rule_editor.request_preview(today);
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    fn save_rule_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(key_input) = self.rule_editor_key_input.as_ref()
            && matches!(
                self.rule_editor.session().map(|session| &session.mode),
                Some(RuleEditorMode::CreateNew { .. })
            )
        {
            let value = key_input.read(cx).value().to_string();
            let _ = self.rule_editor.set_new_key(value, self.rules.tree());
        }
        if let Some(text_input) = self.rule_editor_text_input.as_ref()
            && matches!(
                self.rule_editor
                    .session()
                    .map(|session| &session.load_state),
                Some(EditorLoadState::Ready)
            )
        {
            let value = text_input.read(cx).value().to_string();
            let _ = self.rule_editor.set_text(value);
        }
        let effect = self.rule_editor.submit_save(self.rules.tree());
        self.run_rule_editor_effect(effect, cx);
        cx.notify();
    }

    fn run_rule_editor_effect(&mut self, effect: RuleEditorEffect, cx: &mut Context<Self>) {
        match effect {
            RuleEditorEffect::None => {}
            RuleEditorEffect::ExportText { key, generation } => {
                let Some(link) = self.live.as_ref().map(|live| live.link.clone()) else {
                    let next = self.rule_editor.apply_export_loaded(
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
                        let next = this.rule_editor.apply_export_loaded(generation, result);
                        if loaded_ok {
                            this.rule_editor_text_sync = InputSyncState::NeedsSync;
                        }
                        this.run_rule_editor_effect(next, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            RuleEditorEffect::ReloadStale { key, generation } => {
                let Some(link) = self.live.as_ref().map(|live| live.link.clone()) else {
                    let next = self.rule_editor.apply_stale_reloaded(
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
                        let next = this.rule_editor.apply_stale_reloaded(generation, result);
                        if loaded_ok {
                            this.rule_editor_text_sync = InputSyncState::NeedsSync;
                        }
                        this.run_rule_editor_effect(next, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            RuleEditorEffect::ScheduleValidate { generation } => {
                let delay = cx.background_executor().timer(VALIDATE_DEBOUNCE_DELAY);
                self.rule_editor_validate_task = Some(cx.spawn(async move |this, cx| {
                    delay.await;
                    let _ = this.update(cx, |this, cx| {
                        let next = this.rule_editor.trigger_validate(generation);
                        this.run_rule_editor_effect(next, cx);
                        cx.notify();
                    });
                }));
            }
            RuleEditorEffect::Validate {
                request,
                generation,
            } => {
                let Some(link) = self.live.as_ref().map(|live| live.link.clone()) else {
                    self.rule_editor.apply_validation_finished(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.validate_rule_set_text(request).await;
                    let _ = this.update(cx, |this, cx| {
                        this.rule_editor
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
                let Some(link) = self.live.as_ref().map(|live| live.link.clone()) else {
                    self.rule_editor.apply_preview_finished(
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
                                if this.rule_editor.apply_preview_progress(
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
                        this.rule_editor.apply_preview_finished(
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
                let Some(link) = self.live.as_ref().map(|live| live.link.clone()) else {
                    let _ = self.rule_editor.apply_save_finished(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.edit_rule_set(request).await;
                    let _ = this.update(cx, |this, cx| {
                        match this.rule_editor.apply_save_finished(generation, result) {
                            SaveOutcome::Saved { key } => {
                                this.rule_editor_validate_task = None;
                                this.pending_leave_page = None;
                                let next = this.rules.reload_tree_selecting(key);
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
    pub(super) fn render_rule_editor_pane(
        &self,
        ui: &Widgets<'_>,
        arrangement: ChartArrangement,
        cx: &Context<Self>,
    ) -> AnyElement {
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

        let Some(session) = self.rule_editor.session() else {
            return card.into_any_element();
        };

        let header = self.render_editor_header(ui, session, cx);
        let notices = self.render_editor_notices(ui, session, cx);

        let body = match &session.load_state {
            EditorLoadState::Loading => div()
                .py(space.l)
                .ramp(ui, Ramp::Body)
                .text_color(ui.palette.text_secondary)
                .child(self.formatter.text(Msg::RulesEditorLoading))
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

    fn render_editor_header(
        &self,
        ui: &Widgets<'_>,
        session: &RuleEditorSession,
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let busy = session.saving == MutationActivity::Busy;
        let title = match &session.mode {
            RuleEditorMode::EditExisting { key, .. } => self.formatter.text_with(
                Msg::RulesEditorTitleEdit,
                &[Arg::Name.with(
                    self.rules
                        .tree()
                        .and_then(|tree| tree.find(key))
                        .map_or(key.as_str(), |node| node.name.as_str()),
                )],
            ),
            RuleEditorMode::CreateNew { .. } => self.formatter.text(Msg::RulesEditorTitleNew),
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
                            .child(self.formatter.text(Msg::RulesEditorFormat)),
                    ),
            )
    }

    fn render_editor_notices(
        &self,
        ui: &Widgets<'_>,
        session: &RuleEditorSession,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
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
                                    .child(self.formatter.text(Msg::RulesEditorUnsavedPrompt)),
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
                                        self.formatter.text(Msg::RulesEditorUnsavedDiscard),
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
                                        self.formatter.text(Msg::RulesEditorUnsavedStay),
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
                            .child(div().ramp(ui, Ramp::Body).child(self.formatter.text(msg)))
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

    fn render_editor_load_failed(
        &self,
        ui: &Widgets<'_>,
        error: &LoadDataError,
        cx: &Context<Self>,
    ) -> Div {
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
                            .child(self.formatter.text(if error.is_busy() {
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
                        ButtonContent::Label(self.formatter.text(Msg::RetryDay)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.retry_rule_editor_load(cx))),
                ),
            )
    }

    fn render_editor_ready_body(
        &self,
        ui: &Widgets<'_>,
        session: &RuleEditorSession,
        cx: &Context<Self>,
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

        let text_control = match &self.rule_editor_text_input {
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

        let validation_section = self.render_validation_state(ui, &session.validation);
        let action_bar = self.render_editor_action_bar(ui, session, cx);
        let preview_section =
            self.render_preview_state(ui, &session.preview, session.preview_range);

        div()
            .flex()
            .flex_col()
            .gap(space.m)
            .children(create_fields)
            .child(text_control)
            .child(validation_section)
            .children(preview_section)
            .child(action_bar)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "renders all metadata controls for create mode from disjoint borrowed fields"
    )]
    fn render_create_metadata_fields(
        &self,
        ui: &Widgets<'_>,
        key: &str,
        kind: RuleKind,
        selected_parent: Option<&str>,
        key_error: Option<ValidateRuleSetKeyError>,
        busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;

        let kind_control = ui.segmented(
            "rule-editor-kind",
            [
                Segment {
                    id: "rule-editor-kind-classification",
                    label: self.formatter.text(Msg::RulesKindClassification),
                    value: RuleKind::Classification,
                },
                Segment {
                    id: "rule-editor-kind-extraction",
                    label: self.formatter.text(Msg::RulesKindExtraction),
                    value: RuleKind::Extraction,
                },
                Segment {
                    id: "rule-editor-kind-privacy",
                    label: self.formatter.text(Msg::RulesKindPrivacy),
                    value: RuleKind::Privacy,
                },
            ]
            .into_iter()
            .chain((kind == RuleKind::PolicyCheck).then(|| Segment {
                id: "rule-editor-kind-policy",
                label: self.formatter.text(Msg::PolicyRuleKind),
                value: RuleKind::PolicyCheck,
            })),
            kind,
            |next_kind| {
                cx.listener(move |this, _, _, cx| {
                    this.set_rule_editor_kind(next_kind, cx);
                })
            },
        );

        let key_control = match (&self.rule_editor_key_input, busy) {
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
                .child(self.formatter.text(msg))
        });

        let parent_options = self
            .rules
            .tree()
            .map_or_else(Vec::new, |tree| valid_parents_for_kind(tree, kind));

        let none_selected = selected_parent.is_none();
        let none_label = self.formatter.text(Msg::RulesEditorParentNone);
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
                    RuleSetSource::Builtin => self.formatter.text(Msg::RulesSourceBuiltin),
                    RuleSetSource::User => self.formatter.text(Msg::RulesSourceUser),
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
                            .child(self.formatter.text(Msg::RulesEditorKindLabel)),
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
                            .child(self.formatter.text(Msg::RulesEditorKeyLabel)),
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
                            .child(self.formatter.text(Msg::RulesEditorParentLabel)),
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

    pub(super) fn render_validation_state(
        &self,
        ui: &Widgets<'_>,
        validation: &ValidationState,
    ) -> Div {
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
                        .child(self.formatter.text(Msg::RulesEditorValidationPending)),
                );
            }
            ValidationState::Validating => {
                section = section.child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(palette.text_secondary)
                        .child(self.formatter.text(Msg::RulesEditorValidationChecking)),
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
                                self.formatter.text_with(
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
                            self.formatter.rule_diagnostic_message(diagnostic),
                        )
                    })
                    .collect();
                let copy = details
                    .iter()
                    .map(|(location, message)| format!("{location}\n{message}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                let title = self.formatter.text_with(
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
                                            self.formatter.text(Msg::RulesEditorCopyDiagnostics),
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
                            .child(self.formatter.text_with(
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
                                .child(div().ramp(ui, Ramp::Caption).child(self.formatter.text(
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

    fn render_editor_action_bar(
        &self,
        ui: &Widgets<'_>,
        session: &RuleEditorSession,
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let can_preview = self.rule_editor.can_preview();
        let can_save = self.rule_editor.can_save();
        let saving = session.saving == MutationActivity::Busy;

        let preview_content = ButtonContent::IconLabel(
            IconName::Eye,
            self.formatter.text(Msg::RulesEditorActionPreview),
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
            self.formatter.text(Msg::RulesEditorActionSaving)
        } else {
            self.formatter.text(Msg::RulesEditorActionSave)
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

        let cancel_content = ButtonContent::Label(self.formatter.text(Msg::RulesActionCancel));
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
                    .child(self.formatter.text(Msg::RulesPreviewHintValidateFirst))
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

    pub(super) fn render_preview_state(
        &self,
        ui: &Widgets<'_>,
        preview: &PreviewState,
        preview_range: Option<(LocalDate, LocalDate)>,
    ) -> Option<Div> {
        let space = &ui.metrics.space;
        let palette = ui.palette;

        match preview {
            PreviewState::Idle => None,
            PreviewState::Loading(progress) => Some(
                super::progress::query_progress_view(ui, self.formatter, *progress).unwrap_or_else(
                    || {
                        div()
                            .p(space.m)
                            .rounded(ui.metrics.radius.control)
                            .bg(palette.fill_card_secondary)
                            .border_1()
                            .border_color(palette.stroke_card)
                            .ramp(ui, Ramp::Body)
                            .text_color(palette.text_secondary)
                            .child(self.formatter.text(Msg::RulesPreviewLoading))
                    },
                ),
            ),
            PreviewState::Failed(error) => {
                let colors = ui.info_bar_colors(InfoBarStyle::Critical);
                Some(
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
                                .gap(space.xxs)
                                .child(div().ramp(ui, Ramp::Body).child(self.formatter.text(
                                    if error.is_busy() {
                                        Msg::DayBusy
                                    } else {
                                        Msg::RulesPreviewFailed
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
                )
            }
            PreviewState::Ready(response) => {
                Some(self.render_preview_results(ui, preview_range, response))
            }
        }
    }

    fn render_preview_results(
        &self,
        ui: &Widgets<'_>,
        preview_range: Option<(LocalDate, LocalDate)>,
        response: &RulesPreviewResponse,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let range_label = match preview_range {
            Some((start, end)) => {
                let last_day = end.yesterday().unwrap_or(end);
                self.formatter.week_range(start, last_day)
            }
            None => String::new(),
        };

        let before_dur = self
            .formatter
            .detail_duration(ms_to_duration(response.totals.before.active_ms));
        let after_dur = self
            .formatter
            .detail_duration(ms_to_duration(response.totals.after.active_ms));

        let summary_row = div()
            .flex()
            .flex_wrap()
            .gap_x(space.xxl)
            .gap_y(space.s)
            .children(
                [
                    (
                        self.formatter.text(Msg::RulesPreviewActive),
                        format!("{before_dur} → {after_dur}"),
                    ),
                    (
                        self.formatter.text(Msg::RulesPreviewDocuments),
                        response.document_change_count.to_string(),
                    ),
                    (
                        self.formatter.text(Msg::RulesPreviewHidden),
                        response.further_hidden_count.to_string(),
                    ),
                ]
                .into_iter()
                .map(|(label, value)| {
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(palette.text_secondary)
                                .child(label),
                        )
                        .child(div().ramp(ui, Ramp::Body).tabular_figures().child(value))
                }),
            );
        let category_rows = self.render_preview_category_totals(ui, response);
        let rules_block = self.render_preview_rules(ui, &response.rules);
        #[cfg(not(feature = "preview"))]
        let show_samples = true;
        #[cfg(feature = "preview")]
        let show_samples = self.preview.is_none();
        let samples_block =
            self.render_preview_samples(ui, &response.samples, response.samples_truncated);

        div()
            .flex()
            .flex_col()
            .gap(space.m)
            .p(space.m)
            .rounded(ui.metrics.radius.control)
            .bg(palette.fill_card_secondary)
            .border_1()
            .border_color(palette.stroke_card)
            .child(
                div()
                    .ramp(ui, Ramp::BodyStrong)
                    .text_color(palette.text_primary)
                    .child(
                        self.formatter
                            .text_with(Msg::RulesPreviewHeading, &[Arg::Range.with(&range_label)]),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_tertiary)
                    .child(self.formatter.text(Msg::RulesPreviewUnsaved)),
            )
            .child(summary_row)
            .children(category_rows)
            .child(rules_block)
            .when(show_samples, |report| report.child(samples_block))
    }

    fn render_preview_category_totals(
        &self,
        ui: &Widgets<'_>,
        response: &RulesPreviewResponse,
    ) -> Option<Div> {
        let mut totals: BTreeMap<String, (i64, i64)> = BTreeMap::new();
        let mut order = Vec::new();
        for (before, ranks) in [
            (true, &response.totals.before.categories),
            (false, &response.totals.after.categories),
        ] {
            for rank in ranks {
                let name = self.formatter.preview_category_ref(&rank.category);
                if !totals.contains_key(&name) {
                    order.push(name.clone());
                }
                let total = totals.entry(name).or_default();
                if before {
                    total.0 += rank.active_ms;
                } else {
                    total.1 += rank.active_ms;
                }
            }
        }
        if totals.is_empty() {
            return None;
        }
        let space = &ui.metrics.space;
        Some(
            div()
                .flex()
                .flex_col()
                .gap(space.xs)
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(self.formatter.text(Msg::RulesPreviewCategoriesHeading)),
                )
                .children(order.into_iter().filter_map(|name| {
                    let (before, after) = totals.remove(&name)?;
                    let color = self
                        .rules
                        .categories()
                        .and_then(|catalog| {
                            catalog.items.iter().find(|item| {
                                self.formatter.category_name(&item.display_name) == name
                            })
                        })
                        .map(|item| item.color);
                    let difference = after - before;
                    let delta = format!(
                        "{}{}",
                        if difference < 0 { "−" } else { "+" },
                        self.formatter
                            .detail_duration(ms_to_duration(difference.saturating_abs()))
                    );
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(space.m)
                            .ramp(ui, Ramp::Body)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(space.xs)
                                    .px(space.xs)
                                    .rounded(ui.metrics.radius.control)
                                    .bg(ui.palette.fill_subtle_hover)
                                    .children(color.map(|color| {
                                        ui.category_mark(
                                            ui.swatch(ui.palette.category(color)),
                                            color,
                                        )
                                    }))
                                    .child(name),
                            )
                            .child(div().flex_1().tabular_figures().child(format!(
                                "{} → {}",
                                self.formatter.detail_duration(ms_to_duration(before)),
                                self.formatter.detail_duration(ms_to_duration(after))
                            )))
                            .child(div().text_color(ui.palette.text_secondary).child(delta)),
                    )
                })),
        )
    }

    fn render_preview_rules(&self, ui: &Widgets<'_>, rules: &[RulePreviewStatistics]) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let mut block = div().flex().flex_col().gap(space.xs).child(
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(palette.text_secondary)
                .child(self.formatter.text(Msg::RulesPreviewRulesHeading)),
        );
        if rules.is_empty() {
            return block.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_tertiary)
                    .child(self.formatter.text(Msg::RulesPreviewRulesEmpty)),
            );
        }
        block = block.children(rules.iter().enumerate().map(|(index, stat)| {
            let stats_line = self.formatter.text_with(
                Msg::RulesPreviewHitCount,
                &[Arg::Count.with(&stat.matched_count.to_string())],
            );
            let rule_name = match self.rules.detail_state() {
                crate::model::LoadState::Ready(detail) => Some(detail),
                _ => None,
            }
            .and_then(|detail| {
                detail.entries.iter().find(|entry| {
                    entry
                        .qualified_target(self.rules.selected_key().unwrap_or(""))
                        .as_deref()
                        == Some(stat.rule.as_str())
                })
            })
            .map(|entry| self.formatter.rule_entry_label(&entry.label))
            .unwrap_or_else(|| stat.rule.clone());
            div()
                .id(("rule-preview-stat", index))
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(space.s)
                .px(space.s)
                .py(space.xs)
                .rounded(ui.metrics.radius.control)
                .child(
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(palette.text_primary)
                        .child(rule_name),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .tabular_figures()
                        .text_color(palette.text_secondary)
                        .child(stats_line),
                )
        }));
        block
    }

    fn render_preview_samples(
        &self,
        ui: &Widgets<'_>,
        samples: &[RulePreviewSample],
        truncated: bool,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let visible_count = samples.len().min(PREVIEW_MAX_SAMPLES);
        let mut block = div().flex().flex_col().gap(space.xs).child(
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(palette.text_secondary)
                .child(self.formatter.text_with(
                    Msg::RulesPreviewSamplesHeading,
                    &[Arg::Count.with(&visible_count.to_string())],
                )),
        );
        if truncated {
            block = block.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(space.xs)
                    .px(space.s)
                    .py(space.xs)
                    .rounded(ui.metrics.radius.control)
                    .bg(palette.fill_subtle_hover)
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_secondary)
                    .child(ui.icon(
                        IconName::TriangleAlert,
                        Density::Compact,
                        palette.status_caution,
                    ))
                    .child(self.formatter.text_with(
                        Msg::RulesPreviewSamplesTruncated,
                        &[Arg::Count.with(&visible_count.to_string())],
                    )),
            );
        }
        if visible_count == 0 {
            return block.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_tertiary)
                    .child(self.formatter.text(Msg::RulesPreviewSamplesEmpty)),
            );
        }
        block.child(
            div()
                .id("rule-preview-samples-scroll")
                .flex()
                .flex_col()
                .gap(space.xs)
                .max_h(px(PREVIEW_SAMPLES_MAX_HEIGHT))
                .overflow_y_scroll()
                .children(
                    samples
                        .iter()
                        .take(PREVIEW_MAX_SAMPLES)
                        .enumerate()
                        .map(|(index, sample)| self.render_preview_sample_row(ui, index, sample)),
                ),
        )
    }

    fn render_preview_sample_row(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        sample: &RulePreviewSample,
    ) -> impl IntoElement {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let duration = self.formatter.detail_duration(ms_to_duration(
            sample.end_utc_ms.saturating_sub(sample.start_utc_ms),
        ));
        let change = format!(
            "{} → {}",
            self.formatter.preview_output(&sample.before),
            self.formatter.preview_output(&sample.after),
        );
        div()
            .id(("rule-preview-sample", index))
            .flex()
            .flex_col()
            .gap(space.xxs)
            .px(space.s)
            .py(space.xs)
            .rounded(ui.metrics.radius.control)
            .bg(palette.fill_card)
            .border_1()
            .border_color(palette.stroke_card)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(space.xs)
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .font(ui.mono_font())
                            .text_color(palette.text_primary)
                            .child(sample.rule.clone()),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .tabular_figures()
                            .text_color(palette.text_tertiary)
                            .child(duration),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_secondary)
                    .whitespace_normal()
                    .child(
                        self.formatter
                            .text_with(Msg::RulesPreviewSampleChange, &[Arg::Value.with(&change)]),
                    ),
            )
    }
}

pub(super) fn ms_to_duration(millis: i64) -> Duration {
    Duration::from_millis(u64::try_from(millis.max(0)).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_reveal_keeps_the_whole_row_and_half_a_line_clearance() {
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
