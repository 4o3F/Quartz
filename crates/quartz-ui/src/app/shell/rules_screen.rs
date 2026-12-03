//! Rules page entity, with its own focus, inputs, tasks and rendering.

use gpui_kit::{
    Context, FocusHandle, IntoElement, ParentElement as _, Render, ScrollHandle, Styled as _,
    Window, component::ThemeMode, div,
};
use quartz_protocol::topic::LocalDate;

use super::{Page, rules_host::RulesEvent, rules_state::RulesState};
use crate::{
    app::{tokens::Tokens, widgets::Widgets},
    format::Formatter,
    layout::{ChartArrangement, PanelPlacement},
    link::Link,
    model::{MutationActivity, RulesKeyAction},
    text_scale::TextScale,
};

#[derive(Debug)]
pub(super) struct RulesContext {
    pub(super) formatter: Formatter,
    pub(super) tokens: std::rc::Rc<Tokens>,
    pub(super) text_scale: TextScale,
    pub(super) today: LocalDate,
    pub(super) mode: ThemeMode,
}

#[derive(Debug)]
pub(crate) struct RulesScreen {
    pub(super) state: RulesState,
    pub(super) app_icons: gpui_kit::Entity<super::app_icons::AppIcons>,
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
    pub(super) panel_focus: FocusHandle,
    pub(super) preview_scroll: Option<ScrollHandle>,
    #[cfg(feature = "preview")]
    pub(super) preview: bool,
    #[cfg(feature = "preview")]
    pub(super) preview_conflict: bool,
}

impl RulesScreen {
    pub(super) fn new(
        context: RulesContext,
        app_icons: gpui_kit::Entity<super::app_icons::AppIcons>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&app_icons, |_, _, cx| cx.notify()).detach();
        Self {
            state: RulesState::new(),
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
            panel_focus: cx.focus_handle(),
            preview_scroll: None,
            #[cfg(feature = "preview")]
            preview: false,
            #[cfg(feature = "preview")]
            preview_conflict: false,
        }
    }

    pub(super) fn request_leave_page(&mut self, page: Page, cx: &mut Context<Self>) -> bool {
        let can_leave = self.state.request_leave_page(page);
        cx.notify();
        can_leave
    }

    pub(super) fn cancel_category_editor(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.rules.handle_key(RulesKeyAction::Cancel);
        self.run_rules_effect(effect, cx);
        self.category_editor_finished(cx);
        cx.notify();
    }

    pub(super) fn close_category_panel(&mut self, cx: &mut Context<Self>) -> bool {
        if self.state.rules.category_mutating() == MutationActivity::Busy {
            return false;
        }
        self.state.rules.close_category_editor();
        cx.notify();
        true
    }

    pub(super) fn category_editor_finished(&mut self, cx: &mut Context<Self>) {
        if self.state.rules.category_editor().is_none() {
            cx.emit(RulesEvent::CategoryPanel(false));
        }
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
