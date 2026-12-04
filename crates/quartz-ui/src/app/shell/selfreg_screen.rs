//! State owned by the SelfReg page, including policy forms, adjudication and pending tasks.

use quartz_protocol as wire;

use super::{
    Page,
    adjudicate_panel::AdjudicationView,
    selfreg::{Form, Tab, View},
};
use crate::model::selfreg::chains::SelfRegPage;

/// SelfReg page state, effects and independently rendered view.
#[derive(Debug)]
pub(super) struct SelfRegScreen<Focus = gpui_kit::FocusHandle> {
    pub(super) formatter: crate::format::Formatter,
    pub(super) tokens: std::rc::Rc<crate::app::tokens::Tokens>,
    pub(super) text_scale: crate::text_scale::TextScale,
    pub(super) mode: gpui_kit::component::ThemeMode,
    focus: Focus,
    pub(super) panel_focus: Focus,
    pub(super) active: bool,
    pub(super) enabled: Option<bool>,
    pub(super) link: Option<crate::link::Link>,
    pub(super) hour_cycle: Option<quartz_protocol::state::HourCycle>,
    pub(super) categories: Option<crate::model::CategoryCatalog>,
    pub(super) arrangement: crate::layout::ChartArrangement,
    pub(super) focus_two_columns: bool,
    pub(super) placement: crate::layout::PanelPlacement,
    /// Current host selection, supplied by the shell before rendering or dispatching actions.
    pub(super) side_panel: Option<super::side_panel::SidePanel>,
    pub(super) preview_scroll: Option<gpui_kit::ScrollHandle>,
    pub(super) selfreg: SelfRegPage,
    pub(super) selfreg_view: View,
    pub(super) adjudication: AdjudicationView,
}

impl<Focus> SelfRegScreen<Focus> {
    pub(super) fn with_focus(context: SelfRegContext, focus: Focus, panel_focus: Focus) -> Self {
        Self {
            formatter: context.formatter,
            tokens: context.tokens,
            text_scale: context.text_scale,
            mode: context.mode,
            focus,
            panel_focus,
            active: false,
            enabled: None,
            link: None,
            categories: None,
            hour_cycle: None,
            arrangement: crate::layout::ChartArrangement::Stacked,
            focus_two_columns: false,
            placement: crate::layout::PanelPlacement::Closed,
            side_panel: None,
            preview_scroll: None,
            selfreg: Default::default(),
            selfreg_view: Default::default(),
            adjudication: Default::default(),
        }
    }
    pub(super) fn leave_outcome(&self, target: Page) -> super::page_lifecycle::LeaveOutcome {
        if self.selfreg.busy || (target != Page::SelfReg && self.selfreg_view.dirty) {
            super::page_lifecycle::LeaveOutcome::BlockAndPrompt
        } else {
            super::page_lifecycle::LeaveOutcome::Allow
        }
    }

    pub(super) fn sync_selfreg_instance(&mut self) -> bool {
        if !self.selfreg.sync_instance() {
            return false;
        }
        self.close_policy_state();
        self.selfreg_view.open_review = None;
        self.close_review_state();
        self.adjudication.state.intent = None;
        true
    }

    pub(super) fn close_policy_state(&mut self) {
        self.selfreg.close_policy_panel();
        self.selfreg_view.policy_expiry = None;
        self.selfreg_view.policy_preview = None;
    }

    pub(super) fn select_selfreg_tab(&mut self, tab: Tab) {
        self.selfreg_view.tab = tab;
    }

    pub(super) fn review_intent(&mut self, target: wire::selfreg::FocusSuspectRefView) {
        self.adjudication.state.intent = None;
        self.selfreg_view.open_review = Some(wire::selfreg::FocusSuspectRef {
            object: target.object,
            generation: target.generation,
            event_id: target.event_id,
        });
    }

    pub(super) fn cancel_chain_state(&mut self) {
        if matches!(&self.selfreg_view.form, Some(Form::Chain(form)) if form.dirty()) {
            self.selfreg_view.leave = Some(Page::SelfReg);
        } else {
            self.selfreg_view.form = None;
            self.selfreg_view.inputs.clear();
        }
    }
}

#[derive(Debug)]
pub(super) struct SelfRegContext {
    pub(super) formatter: crate::format::Formatter,
    pub(super) tokens: std::rc::Rc<crate::app::tokens::Tokens>,
    pub(super) text_scale: crate::text_scale::TextScale,
    pub(super) mode: gpui_kit::component::ThemeMode,
}

#[derive(Debug)]
pub(super) struct SelfRegDataContext {
    pub(super) link: Option<crate::link::Link>,
    pub(super) enabled: Option<bool>,
    pub(super) active: bool,
    pub(super) panel: Option<super::side_panel::SidePanel>,
    pub(super) formatter: crate::format::Formatter,
    pub(super) hour_cycle: Option<wire::state::HourCycle>,
}

impl SelfRegScreen {
    pub(super) fn sync_data_context(
        &mut self,
        context: SelfRegDataContext,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let SelfRegDataContext {
            link,
            enabled,
            active,
            panel,
            formatter,
            hour_cycle,
        } = context;
        let changed = self.enabled != enabled
            || self.active != active
            || self.side_panel != panel
            || self.formatter != formatter
            || self.hour_cycle != hour_cycle;
        self.link = link;
        self.enabled = enabled;
        self.active = active;
        self.side_panel = panel;
        self.formatter = formatter;
        self.hour_cycle = hour_cycle;
        if changed {
            cx.notify();
        }
    }

    pub(super) fn sync_context(
        &mut self,
        frame: &super::page_lifecycle::PageFrame,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let changed = !std::rc::Rc::ptr_eq(&self.tokens, &frame.tokens)
            || self.mode != frame.mode
            || self.text_scale != frame.text_scale
            || self.placement != frame.placement
            || self.arrangement != frame.arrangement
            || self.focus_two_columns != frame.focus_two_columns
            || self.categories != frame.categories;
        self.tokens = frame.tokens.clone();
        self.mode = frame.mode;
        self.text_scale = frame.text_scale;
        self.categories = frame.categories.clone();
        self.placement = frame.placement;
        self.arrangement = frame.arrangement;
        self.focus_two_columns = frame.focus_two_columns;
        if changed {
            cx.notify();
        }
    }

    pub(super) fn activate(&mut self, cx: &mut gpui_kit::Context<Self>) {
        if self.selfreg_view.form.is_some() {
            self.open_side_panel(super::side_panel::SidePanel::SelfregForm, cx);
        }
        self.open_selfreg_page(cx);
        if matches!(self.selfreg_view.form, Some(Form::Policy(_))) {
            self.load_policy_rule_choices(cx);
        }
    }

    pub(super) fn panel_focus(&self) -> &gpui_kit::FocusHandle {
        &self.panel_focus
    }

    pub(super) fn can_leave(
        &self,
        target: Page,
        cx: &mut gpui_kit::Context<Self>,
    ) -> super::page_lifecycle::LeaveOutcome {
        use super::page_lifecycle::LeaveOutcome;
        let outcome = self.leave_outcome(target);
        if outcome == LeaveOutcome::BlockAndPrompt && !self.selfreg.busy {
            let page = cx.entity();
            cx.defer(move |cx| {
                page.update(cx, |page, cx| {
                    page.selfreg_view.leave = Some(target);
                    cx.notify();
                })
            });
        }
        outcome
    }

    pub(super) fn deactivate(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.close_policy_panel(cx);
        cx.notify();
    }

    pub(super) fn handle_priority_key(
        &mut self,
        _: &gpui_kit::KeyDownEvent,
        _: &mut gpui_kit::Context<Self>,
    ) -> bool {
        false
    }

    pub(super) fn dismiss_transient(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        if self.dismiss_global_transient(cx) {
            return true;
        }
        let previous = self.side_panel;
        if self.tree_key("escape") {
            if self.side_panel != previous {
                self.set_panel(self.side_panel, cx);
            }
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn new(context: SelfRegContext, cx: &mut gpui_kit::Context<Self>) -> Self {
        Self::with_focus(context, cx.focus_handle(), cx.focus_handle())
    }
}

impl gpui_kit::Render for SelfRegScreen {
    fn render(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _};
        self.sync_adjudication(window, cx);
        self.sync_selfreg_inputs(window, cx);
        let tokens = self.tokens.clone();
        let ui = crate::app::widgets::Widgets::new(&tokens, self.mode, self.text_scale);
        gpui_kit::div()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.focus)
            .child(self.render_selfreg(&ui, cx))
    }
}

impl<Focus> SelfRegScreen<Focus> {
    pub(super) fn selfreg_visible(&self) -> bool {
        self.enabled == Some(true)
    }
    pub(super) fn selfreg_write_ready(&self) -> bool {
        self.selfreg_visible() && self.selfreg.write_ready()
    }
    pub(super) fn abandon_ready(&self) -> bool {
        self.selfreg_visible() && self.selfreg.abandon_ready()
    }
    pub(super) fn light_write(
        &self,
        object: wire::selfreg::ProtocolObjectId,
        uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Option<super::selfreg::Write> {
        if !self.selfreg_visible() {
            return None;
        }
        self.selfreg
            .light_write(object, uuid)
            .map(super::selfreg::Write::Policy)
    }
    pub(super) fn extinguish_write(
        &self,
        uuid: wire::selfreg::SelfregRequestUuid,
        now: i64,
    ) -> Option<super::selfreg::Write> {
        if !self.selfreg_visible() {
            return None;
        }
        self.selfreg
            .extinguish_write(uuid, now)
            .map(super::selfreg::Write::Policy)
    }
    pub(super) fn settlement_available(&self) -> bool {
        match &self.selfreg.policies.panel {
            Some(super::selfreg::PolicyPanel::Settle(object)) => self
                .selfreg
                .settlement_policies()
                .iter()
                .any(|policy| policy.definition.id == *object),
            _ => false,
        }
    }
    pub(super) fn cancel_panel(&mut self, panel: Option<super::side_panel::SidePanel>) -> bool {
        use super::side_panel::SidePanel;
        if matches!(
            panel,
            Some(SidePanel::SelfregForm | SidePanel::Adjudication | SidePanel::PolicySettle)
        ) && self.selfreg.busy
        {
            return false;
        }
        match panel {
            Some(SidePanel::SelfregForm) => {
                self.cancel_chain_state();
                self.selfreg_view.form.is_none()
            }
            Some(SidePanel::Adjudication) => {
                self.close_review_state();
                true
            }
            Some(SidePanel::PolicySettle) => {
                self.close_policy_state();
                true
            }
            _ => true,
        }
    }
    pub(super) fn tree_key(&mut self, key: &str) -> bool {
        if self.selfreg.busy {
            return false;
        }
        if key == "escape" && self.selfreg.policies.panel.is_some() {
            self.close_policy_state();
            if self.side_panel == Some(super::side_panel::SidePanel::PolicySettle) {
                self.side_panel = None;
            }
            return true;
        }
        if self.selfreg_view.tab != Tab::Policies
            || self.side_panel == Some(super::side_panel::SidePanel::SelfregForm)
            || self.selfreg.policies.panel.is_some()
        {
            return false;
        }
        match key {
            "up" | "down" => self.selfreg.policies.move_selection(key == "up"),
            "enter" => {
                if let Some(object) = self.selfreg.policies.tree_selected.clone() {
                    if !self.cancel_panel(self.side_panel) {
                        return false;
                    }
                    self.close_policy_state();
                    self.selfreg.policies.panel = Some(super::selfreg::PolicyPanel::Settle(object));
                    self.side_panel = Some(super::side_panel::SidePanel::PolicySettle);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

impl SelfRegScreen {
    pub(super) fn refresh_snapshot(&mut self, cx: &mut gpui_kit::Context<Self>) {
        let effect = self.selfreg.refresh_snapshot(super::selfreg::now());
        self.run_focus_effect(effect, cx);
    }
    pub(super) fn set_panel(
        &mut self,
        next: Option<super::side_panel::SidePanel>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.side_panel = next;
        cx.emit(super::selfreg_host::SelfRegEvent::Panel(next));
        cx.notify();
    }
    pub(super) fn open_side_panel(
        &mut self,
        next: super::side_panel::SidePanel,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        if self.side_panel != Some(next) && !self.cancel_panel(self.side_panel) {
            cx.notify();
            return false;
        }
        self.set_panel(Some(next), cx);
        true
    }
    pub(super) fn close_side_panel(
        &mut self,
        _window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if self.cancel_panel(self.side_panel) {
            self.set_panel(None, cx);
        }
        cx.notify();
    }
    pub(super) fn close_policy_panel(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.close_policy_state();
        if self.side_panel == Some(super::side_panel::SidePanel::PolicySettle) {
            self.set_panel(None, cx);
        }
    }
    pub(super) fn show_policy_settlement(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        if !self.open_side_panel(super::side_panel::SidePanel::PolicySettle, cx) {
            return false;
        }
        self.close_policy_state();
        self.selfreg.policies.panel = Some(super::selfreg::PolicyPanel::Settle(object));
        true
    }
    pub(super) fn close_unavailable_settlement(&mut self, cx: &mut gpui_kit::Context<Self>) {
        if self.side_panel != Some(super::side_panel::SidePanel::PolicySettle) {
            return;
        }
        let available = self.settlement_available();
        if !available {
            self.close_policy_panel(cx);
        }
    }
    pub(super) fn dismiss_global_transient(&mut self, cx: &mut gpui_kit::Context<Self>) -> bool {
        if matches!(
            self.selfreg.policies.panel,
            Some(
                super::selfreg::PolicyPanel::GroupCreate
                    | super::selfreg::PolicyPanel::Freeze(_)
                    | super::selfreg::PolicyPanel::Extinguish(_)
            )
        ) {
            if !self.selfreg.busy {
                self.close_policy_panel(cx);
                cx.notify();
            }
            return true;
        }
        if self.adjudication.copy.is_some() {
            self.adjudication.copy = None;
            self.adjudication.state.copy_text = None;
            cx.notify();
            return true;
        }
        if self.selfreg_view.start_flyout.is_some()
            || self.selfreg_view.menu.is_some()
            || self.selfreg_view.leave.is_some()
        {
            self.selfreg_view.start_flyout = None;
            self.selfreg_view.menu = None;
            self.selfreg_view.leave = None;
            cx.notify();
            return true;
        }
        false
    }
    pub(super) fn handle_page_key(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        let previous = self.side_panel;
        if self.tree_key(&event.keystroke.key) {
            if self.side_panel != previous {
                self.set_panel(self.side_panel, cx);
            }
            cx.notify();
            return true;
        }
        if event.keystroke.modifiers.control
            && matches!(event.keystroke.key.as_str(), "pageup" | "pagedown")
        {
            self.select_selfreg_tab(if self.selfreg_view.tab == Tab::Focus {
                Tab::Policies
            } else {
                Tab::Focus
            });
            cx.notify();
            return true;
        }
        false
    }
    pub(super) fn render_panel(
        &self,
        ui: &crate::app::widgets::Widgets<'_>,
        cx: &gpui_kit::Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        use super::side_panel::SidePanel;
        use gpui_kit::{InteractiveElement as _, IntoElement as _};
        match self.side_panel {
            Some(SidePanel::SelfregForm) => {
                self.selfreg_view.form.as_ref().map(|form| match form {
                    Form::Chain(_) => self
                        .render_chain_panel(ui, self.placement, cx)
                        .track_focus(&self.panel_focus)
                        .into_any_element(),
                    Form::Policy(_) => self
                        .render_policy_form_panel(ui, self.placement, cx)
                        .into_any_element(),
                })
            }
            Some(SidePanel::PolicySettle) => self
                .render_policy_panel(ui, self.placement, cx)
                .map(|panel| panel.into_any_element()),
            Some(SidePanel::Adjudication) => Some(
                self.render_adjudicate_panel(ui, self.placement, cx)
                    .into_any_element(),
            ),
            _ => None,
        }
    }
}
