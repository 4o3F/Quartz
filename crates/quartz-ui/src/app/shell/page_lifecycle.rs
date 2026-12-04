//! Dispatch of navigation and keyboard lifecycle calls to the selected page.

use gpui_kit::{Context, IntoElement as _, KeyDownEvent, Window};

use super::pages::{
    rules::RulesScreen, selfreg::SelfRegScreen, settings::SettingsScreen, today::TodayScreen,
    week::WeekScreen,
};
use super::{AppShell, Page, side_panel::SidePanel};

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

/// Page-owned reactions to shell input that can reach page transients.
trait PageHooks: Sized + 'static {
    fn on_navigation(&mut self, _: &mut Context<Self>) {}
    fn on_pointer_down(&mut self, _: &mut Context<Self>) {}
    fn on_escape(&mut self, _: Option<SidePanel>, _: &mut Context<Self>) -> EscapeOutcome {
        EscapeOutcome::Continue
    }
}
impl PageHooks for TodayScreen {}
impl PageHooks for WeekScreen {}
impl PageHooks for RulesScreen {}
impl PageHooks for SettingsScreen {
    fn on_navigation(&mut self, cx: &mut Context<Self>) {
        self.reset_navigation(cx);
    }
    fn on_pointer_down(&mut self, cx: &mut Context<Self>) {
        self.dismiss_index(cx);
    }
}
impl PageHooks for SelfRegScreen {
    fn on_escape(&mut self, panel: Option<SidePanel>, cx: &mut Context<Self>) -> EscapeOutcome {
        self.global_escape(panel, cx)
    }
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
        match self.page(cx) {
            Page::Today => self.today_page().clone().into_any_element(),
            Page::Week => self.week_screen.clone().into_any_element(),
            Page::Rules => self.rules_page().clone().into_any_element(),
            Page::SelfReg => self.selfreg_page().clone().into_any_element(),
            Page::Settings => self.settings_screen.clone().into_any_element(),
        }
    }

    pub(super) fn page_panel_focus(
        &mut self,
        page: Page,
        cx: &mut Context<Self>,
    ) -> gpui_kit::FocusHandle {
        dispatch_page!(self, page, cx, |page, cx| page.panel_focus(cx))
    }

    pub(super) fn handle_pointer_down(&mut self, cx: &mut Context<Self>) {
        for page in Page::LIFECYCLE_ORDER {
            dispatch_page!(self, page, cx, |page, cx| page.on_pointer_down(cx));
        }
    }

    pub(super) fn navigation_changed(&mut self, cx: &mut Context<Self>) {
        for page in Page::LIFECYCLE_ORDER {
            dispatch_page!(self, page, cx, |page, cx| page.on_navigation(cx));
        }
    }

    pub(super) fn global_escape(&mut self, cx: &mut Context<Self>) -> EscapeOutcome {
        let panel = self.side_panel(cx);
        for page in Page::LIFECYCLE_ORDER {
            let outcome = dispatch_page!(self, page, cx, |page, cx| page.on_escape(panel, cx));
            if outcome != EscapeOutcome::Continue {
                return outcome;
            }
        }
        EscapeOutcome::Continue
    }

    pub(super) fn activate_page(&mut self, cx: &mut Context<Self>) {
        self.refresh_shell_context(cx);
        dispatch_page!(self, self.page(cx), cx, |page, cx| page.activate(cx));
    }

    pub(super) fn can_leave_page(
        &mut self,
        target: Page,
        decision: LeaveDecision,
        cx: &mut Context<Self>,
    ) -> LeaveOutcome {
        dispatch_page!(self, self.page(cx), cx, |page, cx| page
            .can_leave(target, decision, cx))
    }

    pub(super) fn deactivate_page(&mut self, cx: &mut Context<Self>) {
        dispatch_page!(self, self.page(cx), cx, |page, cx| page.deactivate(cx));
    }

    pub(super) fn handle_root_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if dispatch_page!(self, self.page(cx), cx, |page, cx| page
            .handle_priority_key(event, cx))
            || self.dismiss_shell_side_panel_on_escape(event, window, cx)
        {
            return true;
        }
        if event.keystroke.key == "escape" {
            return dispatch_page!(self, self.page(cx), cx, |page, cx| page
                .dismiss_transient(window, cx));
        }
        dispatch_page!(self, self.page(cx), cx, |page, cx| page
            .handle_page_key(event, window, cx))
    }
}
