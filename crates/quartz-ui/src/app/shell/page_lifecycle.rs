//! Dispatch of navigation and keyboard lifecycle calls to the selected page.

use gpui_kit::{Context, IntoElement as _, KeyDownEvent, Window};

use super::{AppShell, Page};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeaveOutcome {
    Allow,
    BlockAndPrompt,
}

/// Navigation that retains a draft is used when opening a related editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeaveDecision {
    Check,
    RetainDraft,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EscapeOutcome {
    Continue,
    Handled,
    ClosePanel,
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

    pub(super) fn can_leave_page(
        &mut self,
        target: Page,
        decision: LeaveDecision,
        cx: &mut Context<Self>,
    ) -> LeaveOutcome {
        dispatch_page!(self, self.page, cx, |page, cx| page
            .can_leave(target, decision, cx))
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
