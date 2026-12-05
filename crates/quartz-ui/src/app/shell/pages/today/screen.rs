//! Today page entity, including live queries, inputs, focus and local rendering.

use crate::app::shell::coordination::{ShellSignal, ShellSignalOutcome};

use super::{data::TodayData, state::TodayState};
use crate::app::shell::{
    Page,
    pages::{categories::CategoryStore, today::host::TodayEvent},
};
use gpui_kit::{Context, Entity, FocusHandle, Window};

pub(in crate::app::shell) use super::layers::{TodayLayerCx, page_bounds_layer};

#[derive(Debug)]
pub(crate) struct TodayScreen {
    pub(in crate::app::shell) context: crate::app::shell::shell_context::PageContext,
    pub(super) state: TodayState,
    pub(super) data: TodayData,
    #[cfg(feature = "preview")]
    pub(super) preview: Option<crate::app::shell::preview::PreviewDay>,
    #[cfg(feature = "preview")]
    pub(super) preview_scroll: Option<gpui_kit::ScrollHandle>,

    pub(super) root_focus: FocusHandle,
    pub(super) panel_focus: FocusHandle,
    categories: Entity<CategoryStore>,
    pub(super) app_icons: Entity<crate::app::shell::app_icons::AppIcons>,
}

impl TodayScreen {
    pub(in crate::app::shell) fn on_shell_signal(
        &mut self,
        signal: &ShellSignal<'_>,
        cx: &mut Context<Self>,
    ) -> ShellSignalOutcome {
        match signal {
            ShellSignal::DayChanged(date) => self.on_annotations_day_changed(*date, cx),
            ShellSignal::Connected { link, snapshot } => {
                self.connect((*link).clone(), (*snapshot).clone(), cx)
            }
            ShellSignal::StateChanged { snapshot, .. } => {
                self.state_changed((*snapshot).clone(), cx)
            }
            ShellSignal::Hiding => self.prepare_hide(),
            ShellSignal::Shown => self.on_shown(cx),
            _ => {}
        }
        ShellSignalOutcome::None
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn new(
        state: TodayState,
        context: crate::app::shell::shell_context::PageContext,
        categories: Entity<CategoryStore>,
        app_icons: Entity<crate::app::shell::app_icons::AppIcons>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        context.observe(crate::app::shell::Page::Today, cx);
        cx.observe_in(&cx.entity(), window, |this, _, window, cx| {
            this.sync_inputs(window, cx);
        })
        .detach();
        cx.subscribe_in(
            &context.env,
            window,
            |this, _, _: &crate::app::shell::shell_context::FormatterChanged, window, cx| {
                this.state.panels.annotations.mark_inputs_dirty();
                this.sync_inputs(window, cx);
            },
        )
        .detach();
        cx.defer_in(window, |this, window, cx| this.sync_inputs(window, cx));

        cx.observe(&categories, |_, _, cx| cx.notify()).detach();
        cx.observe(&app_icons, |_, _, cx| cx.notify()).detach();
        Self {
            context,
            state,
            data: TodayData::default(),
            #[cfg(feature = "preview")]
            preview: None,
            #[cfg(feature = "preview")]
            preview_scroll: None,

            root_focus: cx.focus_handle(),
            panel_focus: cx.focus_handle(),
            categories,
            app_icons,
        }
    }
    pub(in crate::app::shell) fn activate(&mut self, _cx: &mut gpui_kit::Context<Self>) {}

    pub(in crate::app::shell) fn has_details(&self) -> bool {
        self.state.panels.details.is_some()
    }

    pub(in crate::app::shell) fn can_leave(
        &self,
        _: Page,
        _: crate::app::shell::page_lifecycle::LeaveDecision,
        _: &mut Context<Self>,
    ) -> crate::app::shell::page_lifecycle::LeaveOutcome {
        crate::app::shell::page_lifecycle::LeaveOutcome::Allow
    }

    pub(in crate::app::shell) fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.state.reset_navigation();
        cx.notify();
    }

    pub(in crate::app::shell) fn dismiss_transient(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.dismiss_timeline_transient(cx) {
            return true;
        }
        if self.state.calendar.dismiss() {
            cx.notify();
            return true;
        }
        false
    }

    pub(in crate::app::shell) fn handle_priority_key(
        &mut self,
        _: &gpui_kit::KeyDownEvent,
        _: &mut gpui_kit::Context<Self>,
    ) -> bool {
        false
    }

    pub(in crate::app::shell) fn category_store(&self) -> &Entity<CategoryStore> {
        &self.categories
    }

    pub(in crate::app::shell) fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::Navigate(page));
    }

    pub(in crate::app::shell) fn ensure_rules_categories(&mut self, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::EnsureCategories);
    }
    pub(in crate::app::shell) fn reload_rules_categories(&mut self, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::ReloadCategories);
    }
    pub(in crate::app::shell) fn on_rules_mutated(&mut self, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::RulesMutated);
    }
    pub(in crate::app::shell) fn open_prefilled_classification_rule_set(
        &mut self,
        prefill: crate::model::ClassificationRulePrefill,
        cx: &mut Context<Self>,
    ) {
        cx.emit(TodayEvent::Classification(prefill));
    }
    pub(in crate::app::shell) fn open_privacy_rule(
        &mut self,
        condition: crate::model::rule_editor::PrefilledCondition,
        cx: &mut Context<Self>,
    ) {
        cx.emit(TodayEvent::Privacy(condition));
    }
}

impl TodayScreen {
    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_selection_summary();
        self.state
            .panels
            .annotations
            .sync_annotation_inputs_if_needed(self.context.env.read(cx).formatter, window, cx);
        self.sync_selection_inputs(window, cx);
    }
}
