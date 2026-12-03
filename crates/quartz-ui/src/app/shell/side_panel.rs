//! Side-panel selection, dismissal and focus restoration.

use gpui_kit::{Context, KeyDownEvent, Window};

use super::{AppShell, Page};
use crate::layout::PanelPlacement;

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
            self.today_page().update(cx, |page, cx| {
                page.state.hover = None;
                cx.notify();
            });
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
                self.today_page().read(cx).panel_focus.clone()
            };
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        } else if placement == PanelPlacement::Closed && previous != PanelPlacement::Closed {
            let focus = self.root_focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
    }

    /// Applies the visible panel's cancel path and restores focus after it closes.
    pub(super) fn close_side_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had_details = self.today_page().read(cx).state.details.is_some();
        if !self.accept_side_panel_change(None, cx) || !self.replace_side_panel(None, cx) {
            cx.notify();
            return;
        }
        if had_details && self.today_page().read(cx).state.details.is_none() {
            self.send_detail_intent(None, cx);
        }
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    pub(super) fn open_side_panel(&mut self, panel: SidePanel, cx: &mut Context<Self>) -> bool {
        let had_details = self.today_page().read(cx).state.details.is_some();
        let opened = self.accept_side_panel_change(Some(panel), cx)
            && self.replace_side_panel(Some(panel), cx);
        if !opened {
            cx.notify();
        }
        if had_details && self.today_page().read(cx).state.details.is_none() {
            self.send_detail_intent(None, cx);
        }
        opened
    }

    /// Runs shell-owned cancel checks before a page changes its selection or draft.
    pub(super) fn accept_side_panel_change(
        &mut self,
        next: Option<SidePanel>,
        cx: &mut Context<Self>,
    ) -> bool {
        (self.side_panel != Some(SidePanel::CategoryEditor)
            || self.side_panel == next
            || self.close_rules_category_panel(cx))
            && (self.side_panel != Some(SidePanel::SignalSourceCreate)
                || self.side_panel == next
                || self.close_settings_source(cx))
            && self.close_selfreg_panel_for(next, cx)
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
                if self.today_page().update(cx, |page, cx| {
                    let dismissed = page.state.dismiss_annotation_draft();
                    if dismissed {
                        cx.notify();
                    }
                    dismissed
                }) {
                    return;
                }
            }
            Some(_) | None => {}
        }
        self.close_side_panel(window, cx);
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

impl AppShell {
    /// Page navigation retains clean SelfReg forms so returning restores the editor.
    pub(super) fn leave_side_panel_page(&mut self, page: Page, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.side_panel.filter(|panel| panel.page() != page) else {
            return false;
        };
        self.side_panel = None;
        if matches!(panel, SidePanel::Details | SidePanel::Annotation) {
            return self.today_page().update(cx, |page, cx| {
                page.side_panel = None;
                page.state.annotation_editor.close_draft();
                let had_details = page.state.details.take().is_some();
                cx.notify();
                had_details
            });
        }
        false
    }
    /// Runs the Today cancel path after the other pages have accepted replacement.
    pub(super) fn replace_side_panel(
        &mut self,
        next: Option<SidePanel>,
        cx: &mut Context<Self>,
    ) -> bool {
        let current = self.side_panel;
        if !self.today_page().update(cx, |page, cx| {
            let accepted = page.state.cancel_panel(current, next);
            if accepted {
                page.side_panel = next;
                cx.notify();
            }
            accepted
        }) {
            return false;
        }
        self.side_panel = next;
        true
    }
}
