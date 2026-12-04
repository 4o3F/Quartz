//! Rules page entity, with its own focus, inputs, tasks and rendering.

#[cfg(feature = "preview")]
use gpui_kit::ScrollHandle;
use gpui_kit::{
    Context, FocusHandle, IntoElement, ParentElement as _, Render, Styled as _, Window, div,
};

use crate::{
    app::{
        shell::{Page, pages::rules::state::RulesState},
        widgets::Widgets,
    },
    link::{LoadDataError, RequestCoreError},
    model::{
        ImportOutcome, LeaveTarget, ProgressUpdate, RuleImportEffect, VALIDATE_DEBOUNCE_DELAY,
    },
};

#[derive(Debug)]
pub(crate) struct RulesScreen {
    pub(in crate::app::shell) context: crate::app::shell::shell_context::PageContext,
    pub(super) state: RulesState,
    pub(super) categories: gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,
    pub(super) app_icons: gpui_kit::Entity<crate::app::shell::app_icons::AppIcons>,

    pub(super) focus: FocusHandle,
    #[cfg(feature = "preview")]
    pub(super) preview_scroll: Option<ScrollHandle>,
}

impl RulesScreen {
    pub(in crate::app::shell) fn new(
        context: crate::app::shell::shell_context::PageContext,
        app_icons: gpui_kit::Entity<crate::app::shell::app_icons::AppIcons>,
        categories: gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        context.observe(crate::app::shell::Page::Rules, cx);

        cx.observe(&categories, |_, _, cx| cx.notify()).detach();
        cx.observe(&app_icons, |_, _, cx| cx.notify()).detach();
        Self {
            context,
            state: RulesState::new(),
            categories,
            app_icons,

            focus: cx.focus_handle(),
            #[cfg(feature = "preview")]
            preview_scroll: None,
        }
    }

    pub(in crate::app::shell) fn activate(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.open_rules_page(cx);
    }

    pub(in crate::app::shell) fn can_leave(
        &self,
        target: Page,
        _: crate::app::shell::page_lifecycle::LeaveDecision,
        cx: &mut Context<Self>,
    ) -> crate::app::shell::page_lifecycle::LeaveOutcome {
        let outcome = self.state.leave_outcome(target);
        if target != Page::Rules {
            let page = cx.entity();
            // Apply the editor's leave action once GPUI releases the read-only guard call.
            cx.defer(move |cx| {
                page.update(cx, |page, cx| {
                    page.state.request_leave_page(target);
                    cx.notify();
                })
            });
        }
        outcome
    }

    pub(in crate::app::shell) fn deactivate(&mut self, cx: &mut Context<Self>) {
        if self.categories.read(cx).model().category_editor().is_some() {
            self.categories.update(cx, |store, cx| {
                store.close_panel(cx);
            });
        }
        cx.notify();
    }

    pub(in crate::app::shell) fn handle_priority_key(
        &mut self,
        _: &gpui_kit::KeyDownEvent,
        _: &mut gpui_kit::Context<Self>,
    ) -> bool {
        false
    }
}

impl Render for RulesScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shell_tokens = self.context.env.read(cx).tokens.clone();
        let shell_mode = self.context.env.read(cx).mode;
        let shell_text_scale = self.context.env.read(cx).text_scale;

        self.sync_rule_editor_inputs_if_needed(window, cx);
        self.state.rule_import.sync_rule_import_input_if_needed(
            self.context.env.read(cx).formatter,
            window,
            cx,
        );
        self.sync_unclassified_search_input_if_needed(window, cx);
        let tokens = shell_tokens;
        let ui = Widgets::new(&tokens, shell_mode, shell_text_scale);
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.render_rules(&ui, cx))
    }
}

impl RulesScreen {
    pub(in crate::app::shell) fn show_unclassified(&mut self, cx: &mut Context<Self>) {
        self.state
            .rules
            .set_active_tab(crate::model::RulesTab::Unclassified);
        self.open_unclassified_tab(cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn prepare_hide(&mut self) {
        self.state.rule_editor_validate_task = None;
        self.state.rule_import.cancel_validation();
        self.state.unclassified_query_task = None;
    }
}

impl RulesScreen {
    pub(in crate::app::shell) fn panel_focus(&self, cx: &gpui_kit::App) -> FocusHandle {
        self.categories.read(cx).focus().clone()
    }
    pub(in crate::app::shell) fn dismiss_panel_transient(
        &mut self,
        _: crate::app::shell::side_panel::SidePanel,
        cx: &mut Context<Self>,
    ) -> bool {
        self.categories
            .update(cx, |store, cx| store.cancel_editor(cx));
        cx.notify();
        true
    }
}

impl RulesScreen {
    pub(in crate::app::shell) fn open_rule_import(&mut self, cx: &mut Context<Self>) {
        if self.state.rule_import.is_open() {
            return;
        }
        if self.state.rule_editor.is_open() {
            self.leave_rule_editor_or(LeaveTarget::OpenImport, cx);
            return;
        }
        self.open_rule_import_now(cx);
    }

    pub(in crate::app::shell) fn open_rule_import_now(&mut self, cx: &mut Context<Self>) {
        self.state.open_rule_import_now();
        cx.notify();
    }

    pub(in crate::app::shell) fn close_rule_import(&mut self, cx: &mut Context<Self>) {
        if self.state.rule_import.busy() {
            return;
        }
        self.state.close_rule_import_silently();
        cx.notify();
    }

    pub(in crate::app::shell) fn sync_rule_import_with_tree(&mut self, cx: &mut Context<Self>) {
        if !self.state.rule_import.is_open() {
            return;
        }
        let effect = self.state.rule_import.sync_tree(self.state.rules.tree());
        self.run_rule_import_effect(effect, cx);
    }

    pub(super) fn reload_rule_import_stale(&mut self, cx: &mut Context<Self>) {
        self.state.rule_import.cancel_validation();
        let tree_effect = self.state.rules.reload_tree();
        self.run_rules_effect(tree_effect, cx);
        cx.notify();
    }

    pub(super) fn preview_rule_import(&mut self, cx: &mut Context<Self>) {
        let shell_today = self.context.env.read(cx).today;

        let today = shell_today;
        let effect = self.state.rule_import.request_preview(today);
        self.run_rule_import_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn submit_rule_import(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.rule_import.submit(self.state.rules.tree(), cx);
        self.run_rule_import_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn run_rule_import_effect(
        &mut self,
        effect: RuleImportEffect,
        cx: &mut Context<Self>,
    ) {
        let shell_link = self.context.env.read(cx).link.clone();

        match effect {
            RuleImportEffect::None => {}
            RuleImportEffect::ScheduleValidate { generation } => {
                let delay = cx.background_executor().timer(VALIDATE_DEBOUNCE_DELAY);
                self.state
                    .rule_import
                    .set_validation_task(cx.spawn(async move |this, cx| {
                        delay.await;
                        let _ = this.update(cx, |this, cx| {
                            let next = this.state.rule_import.trigger_validate(generation);
                            this.run_rule_import_effect(next, cx);
                            cx.notify();
                        });
                    }));
            }
            RuleImportEffect::Validate {
                request,
                generation,
            } => {
                let Some(link) = shell_link.clone() else {
                    self.state.rule_import.apply_validation_finished(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.validate_rule_set_text(request).await;
                    let _ = this.update(cx, |this, cx| {
                        this.state
                            .rule_import
                            .apply_validation_finished(generation, result);
                        cx.notify();
                    });
                })
                .detach();
            }
            RuleImportEffect::Preview {
                request,
                buffer_generation,
                preview_generation,
            } => {
                let Some(link) = shell_link.clone() else {
                    self.state.rule_import.apply_preview_finished(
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
                                if this.state.rule_import.apply_preview_progress(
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
                        this.state.rule_import.apply_preview_finished(
                            buffer_generation,
                            preview_generation,
                            result,
                        );
                        cx.notify();
                    });
                })
                .detach();
            }
            RuleImportEffect::Import {
                request,
                generation,
            } => {
                let Some(link) = shell_link.clone() else {
                    let _ = self.state.rule_import.apply_import_finished(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.import_rule_set_text(request).await;
                    let _ = this.update(cx, |this, cx| {
                        match this
                            .state
                            .rule_import
                            .apply_import_finished(generation, result)
                        {
                            ImportOutcome::Imported { key } => {
                                let next = this.state.rules.reload_tree_selecting(key);
                                this.run_rules_effect(next, cx);
                                this.on_rules_mutated(cx);
                            }
                            ImportOutcome::Ignored | ImportOutcome::Failed => {}
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    pub(super) fn set_rule_import_text(&mut self, text: String, cx: &mut Context<Self>) {
        let effect = self
            .state
            .rule_import
            .set_text(text, self.state.rules.tree());
        self.run_rule_import_effect(effect, cx);
        cx.notify();
    }
}
