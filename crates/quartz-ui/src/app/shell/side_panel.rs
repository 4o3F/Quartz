//! Side-panel selection, dismissal and focus restoration.

use gpui_kit::{Context, KeyDownEvent, Window};

use super::{AppShell, Page};
use crate::{
    layout::PanelPlacement,
    model::{AnnotationEditorMode, DeleteConfirmState, MutationActivity},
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
            let focus = if self.side_panel == Some(SidePanel::SignalSourceCreate) {
                self.settings_screen.read(cx).panel_focus.clone()
            } else if self.side_panel == Some(SidePanel::CategoryEditor) {
                self.rules_page().read(cx).panel_focus.clone()
            } else if matches!(
                self.side_panel,
                Some(SidePanel::SelfregForm | SidePanel::Adjudication | SidePanel::PolicySettle)
            ) {
                self.selfreg_page().read(cx).panel_focus.clone()
            } else {
                self.panel_focus.clone()
            };
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        } else if placement == PanelPlacement::Closed && previous != PanelPlacement::Closed {
            let focus = self.root_focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
    }

    /// Applies the visible panel's cancel path and restores focus after it closes.
    pub(super) fn close_side_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had_details = self.today_screen.details.is_some();
        if (self.side_panel == Some(SidePanel::CategoryEditor)
            && !self.close_rules_category_panel(cx))
            || (self.side_panel == Some(SidePanel::SignalSourceCreate)
                && !self.close_settings_source(cx))
            || !self.close_selfreg_panel_for(None, cx)
            || !self.replace_side_panel(None)
        {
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
        let opened = (self.side_panel != Some(SidePanel::CategoryEditor)
            || self.side_panel == Some(panel)
            || self.close_rules_category_panel(cx))
            && (self.side_panel != Some(SidePanel::SignalSourceCreate)
                || self.side_panel == Some(panel)
                || self.close_settings_source(cx))
            && self.close_selfreg_panel_for(Some(panel), cx)
            && self.replace_side_panel(Some(panel));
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
                self.rules_page()
                    .update(cx, |page, cx| page.cancel_category_editor(cx));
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
        if self
            .selfreg_page()
            .update(cx, |page, cx| page.dismiss_transient(cx))
        {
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

impl<Focus, S, W> AppShell<Focus, S, W> {
    /// Page navigation retains clean SelfReg forms so returning restores the editor.
    pub(super) fn leave_side_panel_page(&mut self, page: Page) -> bool {
        let Some(panel) = self.side_panel.filter(|panel| panel.page() != page) else {
            return false;
        };
        self.side_panel = None;
        match panel {
            SidePanel::CategoryEditor => {}
            SidePanel::Details | SidePanel::Annotation => {
                self.today_screen.annotation_editor.close_draft();
                return self.today_screen.details.take().is_some();
            }
            SidePanel::SelfregForm => {}
            SidePanel::Adjudication | SidePanel::PolicySettle => {}
            SidePanel::SignalSourceCreate => {}
        }
        false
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

    /// Replaces the selection after page-owned cancel checks. Today's tabs share their selection and draft.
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
            Some(SidePanel::CategoryEditor) => {}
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
            Some(SidePanel::SelfregForm | SidePanel::Adjudication | SidePanel::PolicySettle) => {}
            Some(SidePanel::SignalSourceCreate) | None => {}
        }
        self.side_panel = next;
        true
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
    fn cached_data_does_not_reserve_a_panel_slot() {
        let mut shell = shell();
        shell.today_screen.annotation_editor.open_create(
            crate::link::UtcRange {
                start: 0,
                end: 60_000,
            },
            None,
        );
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
}
