//! Rules page entity, with its own focus, inputs, tasks and rendering.

use gpui_kit::{
    Context, FocusHandle, IntoElement, ParentElement as _, Render, ScrollHandle, Styled as _,
    Window, component::ThemeMode, div,
};
use quartz_protocol::topic::LocalDate;

use crate::{
    app::{
        shell::{Page, pages::rules::state::RulesState},
        tokens::Tokens,
        widgets::Widgets,
    },
    format::Formatter,
    layout::{ChartArrangement, PanelPlacement},
    link::Link,
    text_scale::TextScale,
};

#[derive(Debug)]
pub(in crate::app::shell) struct RulesContext {
    pub(in crate::app::shell) formatter: Formatter,
    pub(in crate::app::shell) tokens: std::rc::Rc<Tokens>,
    pub(in crate::app::shell) text_scale: TextScale,
    pub(in crate::app::shell) today: LocalDate,
    pub(in crate::app::shell) mode: ThemeMode,
}

#[derive(Debug)]
pub(crate) struct RulesScreen {
    pub(super) state: RulesState,
    pub(super) categories: gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,
    pub(super) app_icons: gpui_kit::Entity<crate::app::shell::app_icons::AppIcons>,
    pub(super) formatter: Formatter,
    pub(super) tokens: std::rc::Rc<Tokens>,
    pub(super) text_scale: TextScale,
    pub(super) today: LocalDate,
    pub(super) mode: ThemeMode,
    pub(super) active: bool,
    pub(super) arrangement: ChartArrangement,
    pub(super) placement: PanelPlacement,
    pub(super) link: Option<Link>,
    pub(super) focus: FocusHandle,
    pub(super) preview_scroll: Option<ScrollHandle>,
    #[cfg(feature = "preview")]
    pub(super) preview: bool,
    #[cfg(feature = "preview")]
    pub(super) preview_conflict: bool,
}

impl RulesScreen {
    pub(in crate::app::shell) fn sync_context(
        &mut self,
        frame: &crate::app::shell::page_lifecycle::PageFrame,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let active = frame.page == crate::app::shell::Page::Rules;

        let changed = !std::rc::Rc::ptr_eq(&self.tokens, &frame.tokens)
            || self.mode != frame.mode
            || self.active != active
            || self.formatter != frame.formatter
            || self.text_scale != frame.text_scale
            || self.today != frame.today
            || self.arrangement != frame.arrangement
            || self.placement != frame.placement;
        self.tokens = frame.tokens.clone();
        self.mode = frame.mode;
        self.active = active;
        self.formatter = frame.formatter;
        self.text_scale = frame.text_scale;
        self.today = frame.today;
        self.arrangement = frame.arrangement;
        self.placement = frame.placement;
        self.categories.update(cx, |store, cx| {
            store.sync_layout(frame.text_scale, frame.arrangement, cx);
            store.sync_context(frame.formatter, frame.link.clone(), active, cx)
        });
        self.link = frame.link.clone();
        if changed {
            cx.notify();
        }
    }

    pub(in crate::app::shell) fn new(
        context: RulesContext,
        app_icons: gpui_kit::Entity<crate::app::shell::app_icons::AppIcons>,
        categories: gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&categories, |_, _, cx| cx.notify()).detach();
        cx.observe(&app_icons, |_, _, cx| cx.notify()).detach();
        Self {
            state: RulesState::new(),
            categories,
            app_icons,
            formatter: context.formatter,
            tokens: context.tokens,
            text_scale: context.text_scale,
            today: context.today,
            mode: context.mode,
            active: false,
            arrangement: ChartArrangement::Stacked,
            placement: PanelPlacement::Closed,
            link: None,
            focus: cx.focus_handle(),
            preview_scroll: None,
            #[cfg(feature = "preview")]
            preview: false,
            #[cfg(feature = "preview")]
            preview_conflict: false,
        }
    }

    pub(in crate::app::shell) fn sync_data_context(
        &mut self,
        today: LocalDate,
        formatter: Formatter,
        link: Option<Link>,
        current_page: Page,
    ) {
        self.today = today;
        self.formatter = formatter;
        self.link = link;
        self.active = current_page == Page::Rules;
    }

    pub(in crate::app::shell) fn sync_day_context(
        &mut self,
        today: LocalDate,
        current_page: Page,
        date: LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.today = today;
        self.active = current_page == Page::Rules;
        self.on_day_changed(date, cx);
    }

    pub(in crate::app::shell) fn activate(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.active = true;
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
        self.active = false;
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
        self.sync_rule_editor_inputs_if_needed(window, cx);
        self.sync_rule_import_input_if_needed(window, cx);
        self.sync_unclassified_search_input_if_needed(window, cx);
        let tokens = self.tokens.clone();
        let ui = Widgets::new(&tokens, self.mode, self.text_scale);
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
