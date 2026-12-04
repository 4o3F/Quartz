//! Dispatch of navigation and keyboard lifecycle calls to the selected page.

use gpui_kit::{Context, IntoElement as _, KeyDownEvent, Window};

use super::{AppShell, Page};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeaveOutcome {
    Allow,
    BlockAndPrompt,
}

/// A busy self-regulation write blocks navigation; a dirty form blocks leaving its page.
pub(super) fn selfreg_leave_outcome(
    page: &crate::model::selfreg::chains::SelfRegPage,
    dirty: bool,
    target: Page,
) -> LeaveOutcome {
    if page.busy() || (target != Page::SelfReg && dirty) {
        LeaveOutcome::BlockAndPrompt
    } else {
        LeaveOutcome::Allow
    }
}

pub(super) fn selfreg_panel_can_close(
    page: &crate::model::selfreg::chains::SelfRegPage,
    panel: Option<super::side_panel::SidePanel>,
) -> bool {
    use super::side_panel::SidePanel;
    !page.busy()
        || !matches!(
            panel,
            Some(SidePanel::SelfregForm | SidePanel::Adjudication | SidePanel::PolicySettle)
        )
}

// Each arm supplies the page's own GPUI context to the same inherent method call.
macro_rules! dispatch_page {
    ($shell:expr, $page:expr, $cx:expr, |$screen:ident, $page_cx:ident| $body:expr) => {
        match $page {
            Page::Today => $shell.today_page().update($cx, |$screen, $page_cx| $body),
            Page::Week => $shell.week_screen.update($cx, |$screen, $page_cx| $body),
            Page::Rules => $shell.rules_page().update($cx, |$screen, $page_cx| $body),
            Page::SelfReg => $shell.selfreg_page().update($cx, |$screen, $page_cx| $body),
            Page::Settings => $shell
                .settings_screen
                .update($cx, |$screen, $page_cx| $body),
        }
    };
}

impl AppShell {
    pub(super) fn page_element(&mut self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        dispatch_page!(self, self.page, cx, |_page, cx| cx
            .entity()
            .into_any_element())
    }

    pub(super) fn activate_page(&mut self, cx: &mut Context<Self>) {
        self.sync_shell_context(cx);
        dispatch_page!(self, self.page, cx, |page, cx| page.activate(cx));
    }

    pub(super) fn can_leave_page(&mut self, target: Page, cx: &mut Context<Self>) -> LeaveOutcome {
        dispatch_page!(self, self.page, cx, |page, cx| page.can_leave(target, cx))
    }

    pub(super) fn deactivate_page(&mut self, cx: &mut Context<Self>) {
        dispatch_page!(self, self.page, cx, |page, cx| page.deactivate(cx));
    }

    pub(super) fn handle_root_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if dispatch_page!(self, self.page, cx, |page, cx| page
            .handle_priority_key(event, cx))
            || self.dismiss_shell_side_panel_on_escape(event, window, cx)
        {
            return true;
        }
        if event.keystroke.key == "escape" {
            return dispatch_page!(self, self.page, cx, |page, cx| page
                .dismiss_transient(window, cx));
        }
        dispatch_page!(self, self.page, cx, |page, cx| page
            .handle_page_key(event, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::super::side_panel::SidePanel;
    use super::*;
    use crate::model::selfreg::chains::SelfRegPage;

    #[test]
    fn dirty_forms_block_leaving_and_busy_writes_also_block_reselecting() {
        let mut page = SelfRegPage::default();
        assert_eq!(
            selfreg_leave_outcome(&page, false, Page::Today),
            LeaveOutcome::Allow
        );
        assert_eq!(
            selfreg_leave_outcome(&page, true, Page::Settings),
            LeaveOutcome::BlockAndPrompt
        );
        assert_eq!(
            selfreg_leave_outcome(&page, true, Page::SelfReg),
            LeaveOutcome::Allow
        );
        page.set_busy(true);
        for target in [
            Page::Today,
            Page::Week,
            Page::Rules,
            Page::SelfReg,
            Page::Settings,
        ] {
            assert_eq!(
                selfreg_leave_outcome(&page, false, target),
                LeaveOutcome::BlockAndPrompt
            );
            assert_eq!(
                selfreg_leave_outcome(&page, true, target),
                LeaveOutcome::BlockAndPrompt
            );
        }
    }

    #[test]
    fn busy_selfreg_panels_cannot_close_or_be_replaced() {
        let mut page = SelfRegPage::default();
        for panel in [
            SidePanel::SelfregForm,
            SidePanel::Adjudication,
            SidePanel::PolicySettle,
        ] {
            assert!(selfreg_panel_can_close(&page, Some(panel)));
            page.set_busy(true);
            assert!(!selfreg_panel_can_close(&page, Some(panel)));
            page.set_busy(false);
        }
        page.set_busy(true);
        assert!(selfreg_panel_can_close(&page, None));
        assert!(selfreg_panel_can_close(&page, Some(SidePanel::Details)));
    }
}
