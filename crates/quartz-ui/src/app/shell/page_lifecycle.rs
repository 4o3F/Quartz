//! Dispatch of navigation and keyboard lifecycle calls to the selected page.

use gpui_kit::{Context, IntoElement as _, KeyDownEvent, Window};

use super::{AppShell, Page};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeaveOutcome {
    Allow,
    BlockAndPrompt,
}

/// Values shared with page bodies and the separately rendered page surfaces.
#[derive(Debug)]
pub(super) struct PageFrame {
    pub(super) formatter: crate::format::Formatter,
    pub(super) tokens: std::rc::Rc<crate::app::tokens::Tokens>,
    pub(super) text_scale: crate::text_scale::TextScale,
    pub(super) mode: gpui_kit::component::ThemeMode,
    pub(super) today: quartz_protocol::topic::LocalDate,
    pub(super) first_weekday: Option<jiff::civil::Weekday>,
    pub(super) hour_cycle: Option<quartz_protocol::state::HourCycle>,
    pub(super) page: Page,
    pub(super) panel: Option<super::side_panel::SidePanel>,
    pub(super) placement: crate::layout::PanelPlacement,
    pub(super) arrangement: crate::layout::ChartArrangement,
    pub(super) focus_two_columns: bool,
    pub(super) categories: Option<crate::model::CategoryCatalog>,
    pub(super) link: Option<crate::link::Link>,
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
    pub(super) fn sync_page_contexts(
        &mut self,
        placement: crate::layout::PanelPlacement,
        arrangement: crate::layout::ChartArrangement,
        focus_two_columns: bool,
        cx: &mut Context<Self>,
    ) {
        self.sync_selfreg_data_context(cx);
        let frame = PageFrame {
            formatter: self.formatter,
            tokens: crate::app::system_theme::SystemTheme::tokens(cx),
            text_scale: self.text_scale.current(),
            mode: {
                use gpui_kit::component::ActiveTheme as _;
                cx.theme().mode
            },
            today: self.current_logical_today(cx),
            first_weekday: self.effective_first_weekday(cx),
            hour_cycle: self
                .day_snapshot(cx)
                .and_then(|snapshot| snapshot.locale.as_ref())
                .map(|locale| locale.hour_cycle),
            page: self.page,
            panel: self.side_panel,
            placement,
            arrangement,
            focus_two_columns,
            categories: self.categories.read(cx).model().categories().cloned(),
            link: self.live_link(cx),
        };
        for page in [
            Page::Today,
            Page::Settings,
            Page::Week,
            Page::Rules,
            Page::SelfReg,
        ] {
            dispatch_page!(self, page, cx, |screen, cx| screen.sync_context(&frame, cx));
        }
    }

    pub(super) fn page_element(&mut self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        dispatch_page!(self, self.page, cx, |_page, cx| cx
            .entity()
            .into_any_element())
    }

    pub(super) fn activate_page(&mut self, cx: &mut Context<Self>) {
        self.sync_rules_data_context(cx);
        self.sync_week_context(cx);
        self.sync_selfreg_data_context(cx);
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
