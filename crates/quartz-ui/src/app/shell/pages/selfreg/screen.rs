//! State owned by the SelfReg page, including policy forms, adjudication and pending tasks.

use quartz_schema as wire;

use crate::{
    app::shell::{
        Page,
        pages::selfreg::{
            adjudicate_panel::AdjudicationView,
            view::{Form, Tab, View},
        },
    },
    model::selfreg::chains::SelfRegPage,
};

/// SelfReg page state, effects and independently rendered view.
#[derive(Debug)]
pub(in crate::app::shell) struct SelfRegScreen {
    pub(in crate::app::shell) context: crate::app::shell::shell_context::PageContext,

    focus: gpui_kit::FocusHandle,
    pub(super) panel_focus: gpui_kit::FocusHandle,

    pub(super) categories: gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,

    #[cfg(feature = "preview")]
    pub(super) preview_scroll: Option<gpui_kit::ScrollHandle>,
    pub(super) tree: super::policy_tree::PolicyTree,
    pub(super) selfreg: SelfRegPage,
    pub(super) selfreg_view: View,
    pub(super) adjudication: AdjudicationView,
}

impl SelfRegScreen {
    pub(in crate::app::shell) fn sync_selfreg_instance(&mut self) -> bool {
        if !self.selfreg.sync_instance() {
            return false;
        }
        self.close_policy_state();
        self.selfreg_view.open_review = None;
        self.close_review_state();
        self.adjudication.state.intent = None;
        true
    }

    pub(in crate::app::shell) fn close_policy_state(&mut self) {
        self.selfreg.close_policy_panel();
        self.tree.cancel_preview();
    }

    pub(in crate::app::shell) fn select_selfreg_tab(&mut self, tab: Tab) {
        self.selfreg_view.tab = tab;
    }

    pub(in crate::app::shell) fn review_intent(
        &mut self,
        target: wire::selfreg::FocusSuspectRefView,
    ) {
        self.adjudication.state.intent = None;
        self.selfreg_view.open_review = Some(wire::selfreg::FocusSuspectRef {
            object: target.object,
            generation: target.generation,
            event_id: target.event_id,
        });
    }

    pub(in crate::app::shell) fn cancel_chain_state(&mut self) {
        if matches!(&self.selfreg_view.form, Some(Form::Chain(form)) if form.dirty()) {
            self.selfreg_view.leave = Some(Page::SelfReg);
        } else {
            self.selfreg_view.form = None;
            self.selfreg_view.inputs.clear();
        }
    }
}

impl SelfRegScreen {
    pub(in crate::app::shell) fn activate(&mut self, cx: &mut gpui_kit::Context<Self>) {
        if self.selfreg_view.form.is_some() {
            self.open_side_panel(crate::app::shell::side_panel::SidePanel::SelfregForm, cx);
        }
        self.open_selfreg_page(cx);
        if matches!(self.selfreg_view.form, Some(Form::Policy(_))) {
            self.load_policy_rule_choices(cx);
        }
    }

    pub(in crate::app::shell) fn panel_focus(&self) -> &gpui_kit::FocusHandle {
        &self.panel_focus
    }

    pub(in crate::app::shell) fn can_leave(
        &self,
        target: Page,
        decision: crate::app::shell::page_lifecycle::LeaveDecision,
        cx: &mut gpui_kit::Context<Self>,
    ) -> crate::app::shell::page_lifecycle::LeaveOutcome {
        use crate::app::shell::page_lifecycle::LeaveOutcome;
        let outcome = super::lifecycle::leave_outcome(
            &self.selfreg,
            self.selfreg_view.dirty,
            target,
            decision,
        );
        if outcome == LeaveOutcome::BlockAndPrompt && !self.selfreg.busy() {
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

    pub(in crate::app::shell) fn deactivate(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.close_policy_panel(cx);
        cx.notify();
    }

    pub(in crate::app::shell) fn handle_priority_key(
        &mut self,
        _: &gpui_kit::KeyDownEvent,
        _: &mut gpui_kit::Context<Self>,
    ) -> bool {
        false
    }

    pub(in crate::app::shell) fn dismiss_transient(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        if self.dismiss_global_transient(cx) {
            return true;
        }
        if self.tree_key("escape", cx) {
            self.sync_tree_panel(cx);
            cx.notify();
            return true;
        }
        false
    }

    pub(in crate::app::shell) fn new(
        context: crate::app::shell::shell_context::PageContext,
        categories: gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self {
        context.observe(crate::app::shell::Page::SelfReg, cx);

        cx.observe(&categories, |_, _, cx| cx.notify()).detach();

        Self {
            context,

            focus: cx.focus_handle(),
            panel_focus: cx.focus_handle(),

            categories,

            #[cfg(feature = "preview")]
            preview_scroll: None,
            tree: Default::default(),
            selfreg: Default::default(),
            selfreg_view: Default::default(),
            adjudication: Default::default(),
        }
    }
}

impl gpui_kit::Render for SelfRegScreen {
    fn render(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        let shell_tokens = self.context.env.read(cx).tokens.clone();
        let shell_mode = self.context.env.read(cx).mode;
        let shell_text_scale = self.context.env.read(cx).text_scale;

        use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _};
        self.sync_adjudication(window, cx);
        self.sync_selfreg_inputs(window, cx);
        let tokens = shell_tokens;
        let ui = crate::app::widgets::Widgets::new(&tokens, shell_mode, shell_text_scale);
        gpui_kit::div()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.focus)
            .child(self.render_selfreg(&ui, cx))
    }
}

impl SelfRegScreen {
    pub(in crate::app::shell) fn selfreg_visible(&self, cx: &gpui_kit::App) -> bool {
        let shell_enabled = self.context.env.read(cx).enabled;

        shell_enabled == Some(true)
    }
    pub(in crate::app::shell) fn selfreg_write_ready(&self, cx: &gpui_kit::App) -> bool {
        self.selfreg_visible(cx) && self.selfreg.write_ready()
    }
    pub(in crate::app::shell) fn abandon_ready(&self, cx: &gpui_kit::App) -> bool {
        self.selfreg_visible(cx) && self.selfreg.abandon_ready()
    }
    pub(in crate::app::shell) fn light_write(
        &self,
        object: wire::selfreg::ProtocolObjectId,
        uuid: wire::selfreg::SelfregRequestUuid,
        cx: &gpui_kit::App,
    ) -> Option<crate::app::shell::pages::selfreg::view::Write> {
        if !self.selfreg_visible(cx) {
            return None;
        }
        self.selfreg
            .light_write(object, uuid)
            .map(crate::app::shell::pages::selfreg::view::Write::Policy)
    }
    pub(in crate::app::shell) fn extinguish_write(
        &self,
        uuid: wire::selfreg::SelfregRequestUuid,
        now: i64,
        cx: &gpui_kit::App,
    ) -> Option<crate::app::shell::pages::selfreg::view::Write> {
        if !self.selfreg_visible(cx) {
            return None;
        }
        self.selfreg
            .extinguish_write(uuid, now)
            .map(crate::app::shell::pages::selfreg::view::Write::Policy)
    }
    pub(in crate::app::shell) fn settlement_available(&self) -> bool {
        match &self.selfreg.policies().panel() {
            Some(crate::app::shell::pages::selfreg::view::PolicyPanel::Settle(object)) => self
                .selfreg
                .settlement_policies()
                .iter()
                .any(|policy| policy.definition.id == *object),
            _ => false,
        }
    }
    pub(in crate::app::shell) fn cancel_panel(
        &mut self,
        panel: Option<crate::app::shell::side_panel::SidePanel>,
    ) -> bool {
        use crate::app::shell::side_panel::SidePanel;
        if !super::lifecycle::panel_can_close(&self.selfreg, panel) {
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
    pub(in crate::app::shell) fn tree_key(&mut self, key: &str, cx: &gpui_kit::App) -> bool {
        let shell_panel = self.context.nav.read(cx).panel;

        if self.selfreg.busy() {
            return false;
        }
        if key == "escape" && self.selfreg.policies().panel().is_some() {
            self.close_policy_state();
            return true;
        }
        if self.selfreg_view.tab != Tab::Policies
            || shell_panel == Some(crate::app::shell::side_panel::SidePanel::SelfregForm)
            || self.selfreg.policies().panel().is_some()
        {
            return false;
        }
        match key {
            "up" | "down" => self.selfreg.policies_mut().move_selection(key == "up"),
            "enter" => {
                if let Some(object) = self.selfreg.policies().tree_selected().clone() {
                    if !self.cancel_panel(shell_panel) {
                        return false;
                    }
                    self.close_policy_state();
                    self.selfreg.policies_mut().set_panel(Some(
                        crate::app::shell::pages::selfreg::view::PolicyPanel::Settle(object),
                    ));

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
    pub(in crate::app::shell) fn refresh_snapshot(&mut self, cx: &mut gpui_kit::Context<Self>) {
        let effect = self
            .selfreg
            .refresh_snapshot(crate::app::shell::pages::selfreg::view::now());
        self.run_focus_effect(effect, cx);
    }
    fn sync_tree_panel(&mut self, cx: &mut gpui_kit::Context<Self>) {
        let shell_panel = self.context.nav.read(cx).panel;

        use crate::app::shell::side_panel::SidePanel;
        let current = shell_panel;
        let next = matches!(
            self.selfreg.policies().panel(),
            Some(crate::app::shell::pages::selfreg::view::PolicyPanel::Settle(_))
        )
        .then_some(SidePanel::PolicySettle);
        if next != current && (next.is_some() || current == Some(SidePanel::PolicySettle)) {
            self.set_panel(next, cx);
        }
    }
    pub(in crate::app::shell) fn set_panel(
        &mut self,
        next: Option<crate::app::shell::side_panel::SidePanel>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        cx.emit(crate::app::shell::pages::selfreg::host::SelfRegEvent::Panel(next));
        cx.notify();
    }
    pub(in crate::app::shell) fn open_side_panel(
        &mut self,
        next: crate::app::shell::side_panel::SidePanel,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        let shell_panel = self.context.nav.read(cx).panel;

        if shell_panel != Some(next) && !self.cancel_panel(shell_panel) {
            cx.notify();
            return false;
        }
        self.set_panel(Some(next), cx);
        true
    }
    pub(in crate::app::shell) fn close_side_panel(
        &mut self,
        _window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let shell_panel = self.context.nav.read(cx).panel;

        if self.cancel_panel(shell_panel) {
            self.set_panel(None, cx);
        }
        cx.notify();
    }
    pub(in crate::app::shell) fn close_policy_panel(&mut self, cx: &mut gpui_kit::Context<Self>) {
        let shell_panel = self.context.nav.read(cx).panel;

        self.close_policy_state();
        if shell_panel == Some(crate::app::shell::side_panel::SidePanel::PolicySettle) {
            self.set_panel(None, cx);
        }
    }
    pub(in crate::app::shell) fn show_policy_settlement(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        if !self.open_side_panel(crate::app::shell::side_panel::SidePanel::PolicySettle, cx) {
            return false;
        }
        self.close_policy_state();
        self.selfreg.policies_mut().set_panel(Some(
            crate::app::shell::pages::selfreg::view::PolicyPanel::Settle(object),
        ));
        true
    }
    pub(in crate::app::shell) fn close_unavailable_settlement(
        &mut self,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let shell_panel = self.context.nav.read(cx).panel;

        if shell_panel != Some(crate::app::shell::side_panel::SidePanel::PolicySettle) {
            return;
        }
        let available = self.settlement_available();
        if !available {
            self.close_policy_panel(cx);
        }
    }
    pub(in crate::app::shell) fn dismiss_global_transient(
        &mut self,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        if matches!(
            self.selfreg.policies().panel(),
            Some(
                crate::app::shell::pages::selfreg::view::PolicyPanel::GroupCreate
                    | crate::app::shell::pages::selfreg::view::PolicyPanel::Freeze(_)
                    | crate::app::shell::pages::selfreg::view::PolicyPanel::Extinguish(_)
            )
        ) {
            if !self.selfreg.busy() {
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
    pub(in crate::app::shell) fn handle_page_key(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        if self.tree_key(&event.keystroke.key, cx) {
            self.sync_tree_panel(cx);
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
    pub(in crate::app::shell) fn render_panel(
        &self,
        ui: &crate::app::widgets::Widgets<'_>,
        cx: &gpui_kit::Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let shell_panel = self.context.nav.read(cx).panel;
        let shell_placement = self.context.nav.read(cx).placement;

        use crate::app::shell::side_panel::SidePanel;
        use gpui_kit::{InteractiveElement as _, IntoElement as _};
        match shell_panel {
            Some(SidePanel::SelfregForm) => {
                self.selfreg_view.form.as_ref().map(|form| match form {
                    Form::Chain(_) => self
                        .render_chain_panel(ui, shell_placement, cx)
                        .track_focus(&self.panel_focus)
                        .into_any_element(),
                    Form::Policy(_) => self
                        .policy_tree()
                        .render_policy_form_panel(ui, shell_placement, cx)
                        .into_any_element(),
                })
            }
            Some(SidePanel::PolicySettle) => self
                .policy_tree()
                .render_policy_panel(ui, shell_placement, cx)
                .map(|panel| panel.into_any_element()),
            Some(SidePanel::Adjudication) => Some(
                self.render_adjudicate_panel(ui, shell_placement, cx)
                    .into_any_element(),
            ),
            _ => None,
        }
    }
}

impl SelfRegScreen {
    pub(in crate::app::shell) fn pending_count(&self) -> u64 {
        self.selfreg
            .snapshot()
            .as_ref()
            .map_or(0, |snapshot| snapshot.pending_count)
    }
    pub(in crate::app::shell) fn apply_chains(
        &mut self,
        chains: wire::selfreg::FocusChainsResponse,
    ) {
        self.selfreg.apply_chains(chains);
    }
    pub(in crate::app::shell) fn ignores_snapshot(
        &self,
        snapshot: &wire::selfreg::SelfregSnapshot,
    ) -> bool {
        self.selfreg.snapshot().as_ref().is_some_and(|old| {
            old.instance_id == snapshot.instance_id && old.version > snapshot.version
        })
    }
    pub(in crate::app::shell) fn apply_snapshot(
        &mut self,
        snapshot: wire::selfreg::SelfregSnapshot,
    ) {
        self.observe_toast_feedback(snapshot.toast_feedback);
        self.selfreg.apply_snapshot(snapshot);
    }
    pub(in crate::app::shell) fn version_conflict(&mut self) {
        self.selfreg.version_conflict();
    }
}

impl SelfRegScreen {
    pub(super) fn policy_tree(&self) -> super::policy_tree::PolicyTreeView<'_> {
        self.tree.view(
            &self.selfreg,
            &self.context,
            &self.selfreg_view,
            &self.panel_focus,
        )
    }
    pub(super) fn policy_model(&mut self) -> &mut SelfRegPage {
        &mut self.selfreg
    }
    pub(super) fn policy_form_mut(&mut self) -> &mut Option<Form> {
        &mut self.selfreg_view.form
    }
    pub(super) fn mark_policy_form_dirty(&mut self) {
        self.selfreg_view.dirty = true;
    }
    pub(super) fn set_selfreg_menu(&mut self, menu: Option<wire::selfreg::ProtocolObjectId>) {
        self.selfreg_view.menu = menu;
    }
    pub(super) fn policy_panel(
        &self,
        cx: &gpui_kit::App,
    ) -> Option<crate::app::shell::side_panel::SidePanel> {
        self.context.nav.read(cx).panel
    }
}

impl SelfRegScreen {
    pub(in crate::app::shell) fn global_escape(
        &mut self,
        panel: Option<crate::app::shell::side_panel::SidePanel>,
        cx: &mut gpui_kit::Context<Self>,
    ) -> crate::app::shell::page_lifecycle::EscapeOutcome {
        use crate::app::shell::{page_lifecycle::EscapeOutcome, side_panel::SidePanel};
        if panel == Some(SidePanel::PolicySettle) {
            return EscapeOutcome::ClosePanel;
        }
        if self.dismiss_global_transient(cx) {
            return EscapeOutcome::Handled;
        }
        if matches!(
            panel,
            Some(SidePanel::SelfregForm | SidePanel::Adjudication)
        ) {
            return EscapeOutcome::ClosePanel;
        }
        EscapeOutcome::Continue
    }
}
