//! Side-panel selection, dismissal and focus restoration.

use gpui_kit::{Context, KeyDownEvent, Window};

use super::{AppShell, Page, selfreg::Tab};
use crate::{
    layout::PanelPlacement,
    model::{AnnotationEditorMode, DeleteConfirmState, MutationActivity, RulesKeyAction},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SidePanel {
    CategoryEditor,
    Details,
    Annotation,
    SelfregForm,
    Adjudication,
    PolicySettle,
    SignalSourceCreate,
}

impl SidePanel {
    fn page(self) -> Page {
        match self {
            Self::Details | Self::Annotation => Page::Today,
            Self::CategoryEditor => Page::Rules,
            Self::SelfregForm | Self::Adjudication | Self::PolicySettle => Page::SelfReg,
            Self::SignalSourceCreate => Page::Settings,
        }
    }
}

impl AppShell {
    /// Notes the placement of this frame. When the panel starts to float, the tooltip of the
    /// content below it is dropped and the keyboard focus moves into the panel, so `Esc` reaches
    /// it whether it opened floating or a resize made it float (07 section 2.2).
    pub(super) fn enter_placement(
        &mut self,
        placement: PanelPlacement,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let previous = std::mem::replace(&mut self.placement, placement);
        if placement == PanelPlacement::Overlay && previous != PanelPlacement::Overlay {
            self.today_screen.hover = None;
            let focus = self.panel_focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        } else if placement == PanelPlacement::Closed && previous != PanelPlacement::Closed {
            let focus = self.root_focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
    }

    /// Applies the visible panel's cancel path and restores focus after it closes.
    pub(super) fn close_side_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had_details = self.today_screen.details.is_some();
        if !self.replace_side_panel(None) {
            cx.notify();
            return;
        }
        if had_details && self.today_screen.details.is_none() {
            self.send_detail_intent(None, cx);
        }
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    pub(super) fn open_side_panel(&mut self, panel: SidePanel, cx: &mut Context<Self>) -> bool {
        let had_details = self.today_screen.details.is_some();
        let opened = self.replace_side_panel(Some(panel));
        if !opened {
            cx.notify();
        }
        if had_details && self.today_screen.details.is_none() {
            self.send_detail_intent(None, cx);
        }
        opened
    }

    pub(super) fn handle_side_panel_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.side_panel {
            Some(SidePanel::CategoryEditor) => {
                let effect = self.rules_screen.rules.handle_key(RulesKeyAction::Cancel);
                self.run_rules_effect(effect, cx);
                self.category_editor_finished();
                cx.notify();
                return;
            }
            Some(SidePanel::Annotation) => {
                if self.dismiss_timeline_transient(cx) {
                    return;
                }
                if let Some(draft) = self.today_screen.annotation_editor.draft() {
                    if matches!(
                        draft.mode,
                        AnnotationEditorMode::Edit {
                            delete_confirm: DeleteConfirmState::Confirming,
                            ..
                        }
                    ) {
                        self.today_screen.annotation_editor.cancel_delete();
                    } else {
                        self.today_screen.annotation_editor.close_draft();
                    }
                    cx.notify();
                    return;
                }
            }
            Some(_) | None => {}
        }
        self.close_side_panel(window, cx);
    }

    /// Closes the panel on `Esc` while it floats over the main area (07 section 2.2).
    pub(super) fn dismiss_overlay_on_escape(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            if self.dismiss_timeline_transient(cx) {
                cx.stop_propagation();
                return;
            }
            if self.side_panel.is_some() {
                self.handle_side_panel_escape(window, cx);
                cx.stop_propagation();
            }
        }
    }

    /// Preserves the shell's Esc order before tree navigation and settings shortcuts.
    pub(super) fn dismiss_shell_side_panel_on_escape(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.keystroke.key != "escape" {
            return false;
        }
        if self.side_panel == Some(SidePanel::PolicySettle) {
            self.handle_side_panel_escape(window, cx);
            return true;
        }
        if matches!(
            self.selfreg_screen.selfreg_view.panel,
            Some(
                super::selfreg::PolicyPanel::GroupCreate
                    | super::selfreg::PolicyPanel::Freeze(_)
                    | super::selfreg::PolicyPanel::Extinguish(_)
            )
        ) {
            if !self.selfreg_screen.selfreg.busy {
                self.selfreg_screen.close_policy_panel();
                cx.notify();
            }
            return true;
        }
        if self.selfreg_screen.adjudication.copy.is_some() {
            self.selfreg_screen.adjudication.copy = None;
            self.selfreg_screen.adjudication.copy_text = None;
            cx.notify();
            return true;
        }
        if self.selfreg_screen.selfreg_view.start_flyout.is_some()
            || self.selfreg_screen.selfreg_view.menu.is_some()
            || self.selfreg_screen.selfreg_view.leave.is_some()
        {
            self.selfreg_screen.selfreg_view.start_flyout = None;
            self.selfreg_screen.selfreg_view.menu = None;
            self.selfreg_screen.selfreg_view.leave = None;
            cx.notify();
            return true;
        }
        if matches!(
            self.side_panel,
            Some(SidePanel::SelfregForm | SidePanel::Adjudication | SidePanel::PolicySettle)
        ) {
            self.handle_side_panel_escape(window, cx);
            return true;
        }
        false
    }
}

impl<Focus> AppShell<Focus> {
    pub(super) fn selfreg_tree_key(&mut self, key: &str) -> bool {
        if self.selfreg_screen.selfreg.busy {
            return false;
        }
        if key == "escape" && self.selfreg_screen.selfreg_view.panel.is_some() {
            self.close_policy_panel();
            return true;
        }
        if self.selfreg_screen.selfreg_view.tab != Tab::Policies
            || self.side_panel == Some(SidePanel::SelfregForm)
            || self.selfreg_screen.selfreg_view.panel.is_some()
        {
            return false;
        }
        let rows = &self.selfreg_screen.selfreg_view.policies.rows;
        match key {
            "up" | "down" if !rows.is_empty() => {
                let current = rows.iter().position(|r| {
                    Some(&r.policy.definition.id)
                        == self.selfreg_screen.selfreg_view.tree_selected.as_ref()
                });
                let next = match (current, key) {
                    (Some(index), "up") => index.checked_sub(1).unwrap_or(rows.len() - 1),
                    (Some(index), _) => index
                        .checked_add(1)
                        .filter(|n| *n < rows.len())
                        .unwrap_or(0),
                    (None, _) => 0,
                };
                self.selfreg_screen.selfreg_view.tree_selected =
                    rows.get(next).map(|r| r.policy.definition.id.clone());
                true
            }
            "enter" => {
                if let Some(object) = self.selfreg_screen.selfreg_view.tree_selected.clone() {
                    self.show_policy_settlement(object);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// Page navigation retains clean SelfReg forms so returning restores the editor.
    pub(super) fn leave_side_panel_page(&mut self, page: Page) -> bool {
        let Some(panel) = self.side_panel.filter(|panel| panel.page() != page) else {
            return false;
        };
        self.side_panel = None;
        match panel {
            SidePanel::CategoryEditor => self.rules_screen.rules.close_category_editor(),
            SidePanel::Details | SidePanel::Annotation => {
                self.today_screen.annotation_editor.close_draft();
                return self.today_screen.details.take().is_some();
            }
            SidePanel::SelfregForm => {}
            SidePanel::Adjudication => self.selfreg_screen.close_review_state(),
            SidePanel::PolicySettle => self.close_policy_panel(),
            SidePanel::SignalSourceCreate => {
                self.settings_screen.close_source_dialog();
            }
        }
        false
    }

    pub(super) fn close_unavailable_settlement(&mut self) {
        if self.side_panel != Some(SidePanel::PolicySettle) {
            return;
        }
        let available = match &self.selfreg_screen.selfreg_view.panel {
            Some(super::selfreg::PolicyPanel::Settle(object)) => self
                .selfreg_screen
                .settlement_policies()
                .iter()
                .any(|policy| policy.definition.id == *object),
            _ => false,
        };
        if !available {
            self.close_policy_panel();
        }
    }

    pub(super) fn show_details_tab(&mut self) {
        self.side_panel = self
            .today_screen
            .details
            .as_ref()
            .map(|_| SidePanel::Details);
    }

    pub(super) fn annotation_visibility(&self) -> crate::model::PageVisibility {
        if self.side_panel == Some(SidePanel::Annotation) {
            crate::model::PageVisibility::Visible
        } else {
            crate::model::PageVisibility::Hidden
        }
    }

    pub(super) fn close_policy_panel(&mut self) {
        self.selfreg_screen.close_policy_panel();
        if self.side_panel == Some(SidePanel::PolicySettle) {
            self.side_panel = None;
        }
    }

    pub(super) fn show_policy_settlement(
        &mut self,
        object: quartz_protocol::selfreg::ProtocolObjectId,
    ) -> bool {
        if !self.replace_side_panel(Some(SidePanel::PolicySettle)) {
            return false;
        }
        self.selfreg_screen.close_policy_panel();
        self.selfreg_screen.selfreg_view.panel = Some(super::selfreg::PolicyPanel::Settle(object));
        true
    }

    /// Replacing a panel runs its cancel path. Today's tabs share their selection and draft.
    pub(super) fn replace_side_panel(&mut self, next: Option<SidePanel>) -> bool {
        if self.side_panel == next {
            return true;
        }
        if matches!(
            (self.side_panel, next),
            (Some(SidePanel::Details), Some(SidePanel::Annotation))
                | (Some(SidePanel::Annotation), Some(SidePanel::Details))
        ) {
            self.side_panel = next;
            return true;
        }
        match self.side_panel {
            Some(SidePanel::CategoryEditor) => {
                if self.rules_screen.rules.category_mutating() == MutationActivity::Busy {
                    return false;
                }
                self.rules_screen.rules.close_category_editor();
            }
            Some(SidePanel::Annotation)
                if self.today_screen.annotation_editor.mutating() == MutationActivity::Busy =>
            {
                return false;
            }
            Some(SidePanel::Details | SidePanel::Annotation) => {
                self.today_screen.segment_menu = None;
                self.today_screen.details = None;
                self.today_screen.annotation_editor.close_draft();
            }
            Some(SidePanel::SelfregForm) => {
                if self.selfreg_screen.selfreg.busy {
                    return false;
                }
                self.selfreg_screen.cancel_chain_form();
                if self.selfreg_screen.selfreg_view.form.is_some() {
                    return false;
                }
            }
            Some(SidePanel::Adjudication) => {
                if self.selfreg_screen.selfreg.busy {
                    return false;
                }
                self.selfreg_screen.close_review_state();
            }
            Some(SidePanel::PolicySettle) => {
                if self.selfreg_screen.selfreg.busy {
                    return false;
                }
                self.selfreg_screen.close_policy_panel();
            }
            Some(SidePanel::SignalSourceCreate) if !self.settings_screen.close_source_dialog() => {
                return false;
            }
            Some(SidePanel::SignalSourceCreate) | None => {}
        }
        self.side_panel = next;
        true
    }

    pub(super) fn category_editor_finished(&mut self) {
        if self.side_panel == Some(SidePanel::CategoryEditor)
            && self.rules_screen.rules.category_editor().is_none()
        {
            self.side_panel = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::timeline::tests::shell;
    use super::*;
    use crate::model::{DetailsSubject, SegmentId};

    #[test]
    fn today_tabs_keep_selection_and_draft_until_the_panel_is_closed() {
        let mut shell = shell();
        let subject = DetailsSubject::Segment(SegmentId::new(1));
        shell.today_screen.details = super::super::open_details(&shell.today_screen.day, subject);
        assert!(shell.today_screen.details.is_some());
        shell.side_panel = Some(SidePanel::Details);
        shell.today_screen.annotation_editor.open_create(
            crate::link::UtcRange {
                start: 0,
                end: 60_000,
            },
            None,
        );
        assert!(shell.replace_side_panel(Some(SidePanel::Annotation)));
        assert!(shell.today_screen.details.is_some());
        assert!(shell.today_screen.annotation_editor.draft().is_some());
        assert!(shell.replace_side_panel(Some(SidePanel::Details)));
        assert!(shell.today_screen.annotation_editor.draft().is_some());
        assert!(shell.replace_side_panel(None));
        assert!(shell.today_screen.details.is_none());
        assert!(shell.today_screen.annotation_editor.draft().is_none());
        assert_eq!(shell.side_panel, None);
    }

    #[test]
    fn replacement_cancels_the_previous_panel() {
        let mut shell = shell();
        shell.side_panel = Some(SidePanel::Adjudication);
        shell.selfreg_screen.adjudication.panel = super::super::adjudicate_panel::Panel::Loading;
        assert!(shell.replace_side_panel(Some(SidePanel::SignalSourceCreate)));
        assert_eq!(shell.side_panel, Some(SidePanel::SignalSourceCreate));
        assert!(matches!(
            shell.selfreg_screen.adjudication.panel,
            super::super::adjudicate_panel::Panel::Closed
        ));
    }

    #[test]
    fn busy_panel_blocks_close_and_replacement() {
        let mut shell = shell();
        shell.side_panel = Some(SidePanel::Adjudication);
        shell.selfreg_screen.selfreg.busy = true;
        assert!(!shell.replace_side_panel(None));
        assert!(!shell.replace_side_panel(Some(SidePanel::Annotation)));
        assert_eq!(shell.side_panel, Some(SidePanel::Adjudication));
    }

    #[test]
    fn cached_data_does_not_reserve_a_panel_slot() {
        let mut shell = shell();
        shell.today_screen.annotation_editor.open_create(
            crate::link::UtcRange {
                start: 0,
                end: 60_000,
            },
            None,
        );
        shell.selfreg_screen.adjudication.panel = super::super::adjudicate_panel::Panel::Loading;
        assert_eq!(shell.side_panel, None);
        assert_eq!(
            shell.annotation_visibility(),
            crate::model::PageVisibility::Hidden
        );
    }
    #[test]
    fn details_tab_without_a_selection_closes_the_panel_slot() {
        let mut shell = shell();
        shell.side_panel = Some(SidePanel::Annotation);
        shell.show_details_tab();
        assert_eq!(shell.side_panel, None);
        assert_eq!(
            shell.annotation_visibility(),
            crate::model::PageVisibility::Hidden
        );
    }

    #[test]
    fn page_navigation_closes_only_panels_owned_by_another_page() {
        let mut shell = shell();
        shell.side_panel = Some(SidePanel::Annotation);
        shell.leave_side_panel_page(Page::Today);
        assert_eq!(shell.side_panel, Some(SidePanel::Annotation));
        shell.leave_side_panel_page(Page::Week);
        assert_eq!(shell.side_panel, None);
    }
    #[test]
    fn replacing_a_dirty_chain_waits_for_the_existing_discard_confirmation() {
        use super::super::selfreg::Form;
        use crate::model::selfreg::chains::{ChainForm, TaskMode};
        let mut shell = shell();
        let mut form = ChainForm::new(
            "00000000-0000-4000-8000-000000000001"
                .parse()
                .expect("chain id"),
            "00000000-0000-4000-8000-000000000002"
                .parse()
                .expect("reservation id"),
        );
        form.name = "Research".into();
        form.marker = "At desk".into();
        form.task = TaskMode::Open;
        assert!(form.dirty());
        shell.selfreg_screen.selfreg_view.form = Some(Form::Chain(Box::new(form)));
        shell.side_panel = Some(SidePanel::SelfregForm);
        assert!(!shell.replace_side_panel(Some(SidePanel::Adjudication)));
        assert_eq!(shell.side_panel, Some(SidePanel::SelfregForm));
        assert_eq!(shell.selfreg_screen.selfreg_view.leave, Some(Page::SelfReg));
        assert!(shell.selfreg_screen.selfreg_view.form.is_some());
    }
    #[test]
    fn a_removed_settlement_target_releases_the_panel_slot() {
        let mut shell = shell();
        let object = "00000000-0000-4000-8000-000000000001"
            .parse()
            .expect("policy id");
        assert!(shell.show_policy_settlement(object));
        shell.close_unavailable_settlement();
        assert_eq!(shell.side_panel, None);
        assert!(shell.selfreg_screen.selfreg_view.panel.is_none());
    }
}
