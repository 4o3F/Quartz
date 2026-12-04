//! Rules page entity, with its own focus, inputs, tasks and rendering.

#[cfg(feature = "preview")]
use gpui_kit::ScrollHandle;
use gpui_kit::{
    Context, FocusHandle, IntoElement, ParentElement as _, Render, Styled as _, Window, div,
};

use crate::app::{
    shell::{Page, pages::rules::state::RulesState},
    widgets::Widgets,
};

#[derive(Debug)]
pub(crate) struct RulesScreen {
    pub(in crate::app::shell) context:
        gpui_kit::Entity<crate::app::shell::shell_context::ShellContext>,
    pub(super) state: RulesState,
    pub(super) categories: gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,
    pub(super) app_icons: gpui_kit::Entity<crate::app::shell::app_icons::AppIcons>,

    pub(super) focus: FocusHandle,
    #[cfg(feature = "preview")]
    pub(super) preview_scroll: Option<ScrollHandle>,
}

impl RulesScreen {
    pub(in crate::app::shell) fn new(
        context: gpui_kit::Entity<crate::app::shell::shell_context::ShellContext>,
        app_icons: gpui_kit::Entity<crate::app::shell::app_icons::AppIcons>,
        categories: gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&context, |_, context, cx| {
            if crate::app::shell::shell_context::should_refresh_page(
                context.read(cx).page,
                crate::app::shell::Page::Rules,
            ) {
                cx.notify();
            }
        })
        .detach();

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
        let shell = self.context.read(cx).clone();

        self.sync_rule_editor_inputs_if_needed(window, cx);
        self.sync_rule_import_input_if_needed(window, cx);
        self.sync_unclassified_search_input_if_needed(window, cx);
        let tokens = shell.tokens.clone();
        let ui = Widgets::new(&tokens, shell.mode, shell.text_scale);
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
        self.state.rule_import_validate_task = None;
        self.state.unclassified_query_task = None;
    }
}
