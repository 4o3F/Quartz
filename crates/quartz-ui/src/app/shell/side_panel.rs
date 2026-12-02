//! Side-panel selection, dismissal and focus restoration.

use gpui_kit::{Context, KeyDownEvent, Window};

use super::{AppShell, Page, selfreg::PolicyPanel};
use crate::{
    layout::PanelPlacement,
    model::{
        AnnotationEditorMode, DeleteConfirmState, MutationActivity, RulesKeyAction, RulesTab,
        TodayPanelTab, selfreg::settings::SourceDialog,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ActiveSidePanel {
    CategoryEditor,
    Details,
    Annotation,
    SelfregForm,
    Adjudication,
    PolicySettle,
    SignalSourceCreate,
}

impl AppShell {
    /// Identifies the first open surface considered by the shell layout.
    pub(super) fn active_side_panel(&self) -> Option<ActiveSidePanel> {
        if self.page == Page::Rules
            && self.rules_screen.rules.active_tab() == RulesTab::Categories
            && self.rules_screen.rules.category_editor().is_some()
        {
            Some(ActiveSidePanel::CategoryEditor)
        } else if self.today_screen.details.is_some() {
            Some(ActiveSidePanel::Details)
        } else if self.today_screen.annotation_editor.is_panel_open() {
            Some(ActiveSidePanel::Annotation)
        } else if self.page == Page::SelfReg && self.selfreg_screen.selfreg_view.form.is_some() {
            Some(ActiveSidePanel::SelfregForm)
        } else if self.selfreg_screen.adjudication_open() {
            Some(ActiveSidePanel::Adjudication)
        } else if matches!(
            self.selfreg_screen.selfreg_view.panel,
            Some(PolicyPanel::Settle(_))
        ) {
            Some(ActiveSidePanel::PolicySettle)
        } else if self.page == Page::Settings
            && matches!(
                self.settings_screen.selfreg_settings.dialog,
                SourceDialog::Create(_)
            )
        {
            Some(ActiveSidePanel::SignalSourceCreate)
        } else {
            None
        }
    }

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

    /// Applies each panel's close guards and restores focus where its close path requires it.
    fn close_side_panel(
        &mut self,
        panel: ActiveSidePanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match panel {
            ActiveSidePanel::CategoryEditor
            | ActiveSidePanel::Details
            | ActiveSidePanel::Annotation => {
                if self.page == Page::Rules
                    && self.rules_screen.rules.category_editor().is_some()
                    && self.rules_screen.rules.category_mutating() == MutationActivity::Busy
                {
                    return;
                }
                self.today_screen.segment_menu = None;
                self.rules_screen.rules.close_category_editor();
                self.cancel_details(cx);
                self.today_screen.annotation_editor.close_panel();
            }
            ActiveSidePanel::Adjudication => {
                if self.selfreg_screen.selfreg_view.busy {
                    return;
                }
                self.selfreg_screen.close_review_state();
            }
            ActiveSidePanel::SelfregForm => {
                // Form callers apply their own busy guard.
                self.cancel_chain_form(cx);
                return;
            }
            ActiveSidePanel::PolicySettle => {
                self.dismiss_policy_panel(cx);
                return;
            }
            ActiveSidePanel::SignalSourceCreate => {
                self.close_source_dialog(cx);
                return;
            }
        }
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    pub(super) fn close_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_side_panel(ActiveSidePanel::Details, window, cx);
    }

    pub(super) fn close_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_side_panel(ActiveSidePanel::Adjudication, window, cx);
    }

    pub(super) fn handle_side_panel_escape(
        &mut self,
        panel: ActiveSidePanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match panel {
            ActiveSidePanel::CategoryEditor => {
                let effect = self.rules_screen.rules.handle_key(RulesKeyAction::Cancel);
                self.run_rules_effect(effect, cx);
                cx.notify();
                return;
            }
            ActiveSidePanel::Annotation => {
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
                        cx.notify();
                        return;
                    }
                    self.today_screen.annotation_editor.close_draft();
                    cx.notify();
                    return;
                }
            }
            ActiveSidePanel::Details
            | ActiveSidePanel::SelfregForm
            | ActiveSidePanel::Adjudication
            | ActiveSidePanel::PolicySettle
            | ActiveSidePanel::SignalSourceCreate => {}
        }
        self.close_side_panel(panel, window, cx);
    }

    pub(super) fn handle_annotations_escape(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_side_panel_escape(ActiveSidePanel::Annotation, window, cx);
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
            if self.active_side_panel().is_some() {
                if self.today_screen.annotation_editor.is_panel_open()
                    && self.today_screen.annotation_editor.active_tab()
                        == TodayPanelTab::Annotations
                {
                    self.handle_annotations_escape(window, cx);
                } else {
                    self.close_details(window, cx);
                }
                cx.stop_propagation();
            }
        }
    }

    fn dismiss_policy_panel(&mut self, cx: &mut Context<Self>) {
        if !self.selfreg_screen.selfreg_view.busy {
            self.selfreg_screen.close_policy_panel();
            cx.notify();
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
        if self.selfreg_screen.selfreg_view.panel.is_some() {
            self.dismiss_open_policy_panel(window, cx);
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
        if self.page == Page::SelfReg && self.selfreg_screen.selfreg_view.form.is_some() {
            self.handle_side_panel_escape(ActiveSidePanel::SelfregForm, window, cx);
            return true;
        }
        if self.selfreg_screen.adjudication_open() {
            self.handle_side_panel_escape(ActiveSidePanel::Adjudication, window, cx);
            return true;
        }
        false
    }

    fn dismiss_open_policy_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.selfreg_screen.selfreg_view.panel,
            Some(PolicyPanel::Settle(_))
        ) {
            self.close_side_panel(ActiveSidePanel::PolicySettle, window, cx);
        } else {
            self.dismiss_policy_panel(cx);
        }
    }

    pub(super) fn dismiss_side_panel_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page == Page::Settings
            && matches!(
                self.settings_screen.selfreg_settings.dialog,
                SourceDialog::Create(_)
            )
        {
            self.close_side_panel(ActiveSidePanel::SignalSourceCreate, window, cx);
        } else if self.selfreg_screen.selfreg_view.panel.is_some() {
            self.dismiss_open_policy_panel(window, cx);
        } else if self.page == Page::SelfReg && self.selfreg_screen.selfreg_view.form.is_some() {
            if !self.selfreg_screen.selfreg_view.busy {
                self.close_side_panel(ActiveSidePanel::SelfregForm, window, cx);
            }
        } else if self.selfreg_screen.adjudication_open() {
            self.close_review(window, cx);
        } else {
            self.close_details(window, cx);
        }
    }
}
