//! Shell values shared by page bodies and their separately rendered surfaces.

use std::rc::Rc;

use gpui_kit::{Context, component::ActiveTheme as _};

use super::{AppShell, Page};

#[derive(Debug, Clone)]
pub(in crate::app::shell) struct ShellContext {
    pub formatter: crate::format::Formatter,
    pub tokens: Rc<crate::app::tokens::Tokens>,
    pub text_scale: crate::text_scale::TextScale,
    pub mode: gpui_kit::component::ThemeMode,
    pub today: quartz_protocol::topic::LocalDate,
    pub first_weekday: Option<jiff::civil::Weekday>,
    pub hour_cycle: Option<quartz_protocol::state::HourCycle>,
    pub page: Page,
    pub panel: Option<super::side_panel::SidePanel>,
    pub placement: crate::layout::PanelPlacement,
    pub arrangement: crate::layout::ChartArrangement,
    pub focus_two_columns: bool,
    pub enabled: Option<bool>,
    pub link: Option<crate::link::Link>,
}

#[derive(Debug)]
pub(in crate::app::shell) struct FormatterChanged;
impl gpui_kit::EventEmitter<FormatterChanged> for ShellContext {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextChange {
    Unchanged,
    Values,
    Formatter,
}
impl ContextChange {
    fn should_notify(self) -> bool {
        self != Self::Unchanged
    }
}

pub(super) fn should_refresh_page(selected: Page, page: Page) -> bool {
    selected == page
}

impl ShellContext {
    pub(in crate::app::shell) fn replace(&mut self, next: Self, cx: &mut Context<Self>) {
        let change = self.change(&next);
        if !change.should_notify() {
            return;
        }
        *self = next;
        if change == ContextChange::Formatter {
            cx.emit(FormatterChanged);
        }
        cx.notify();
    }

    fn change(&self, other: &Self) -> ContextChange {
        if self.formatter != other.formatter {
            return ContextChange::Formatter;
        }
        let unchanged = Rc::ptr_eq(&self.tokens, &other.tokens)
            && self.text_scale == other.text_scale
            && self.mode == other.mode
            && self.today == other.today
            && self.first_weekday == other.first_weekday
            && self.hour_cycle == other.hour_cycle
            && self.page == other.page
            && self.panel == other.panel
            && self.placement == other.placement
            && self.arrangement == other.arrangement
            && self.focus_two_columns == other.focus_two_columns
            && self.enabled == other.enabled
            && match (&self.link, &other.link) {
                (Some(a), Some(b)) => a.same_connection(b),
                (None, None) => true,
                _ => false,
            };
        if unchanged {
            ContextChange::Unchanged
        } else {
            ContextChange::Values
        }
    }
}

impl AppShell {
    pub(super) fn sync_panel_context(&mut self, cx: &mut Context<Self>) {
        let panel = self.side_panel;
        if self.context.read(cx).panel != panel {
            self.context.update(cx, |shared, cx| {
                shared.panel = panel;
                cx.notify();
            });
        }
    }

    pub(super) fn sync_shell_context(&mut self, cx: &mut Context<Self>) {
        let previous = self.context.read(cx);
        let context = ShellContext {
            formatter: self.formatter,
            tokens: crate::app::system_theme::SystemTheme::tokens(cx),
            text_scale: self.text_scale.current(),
            mode: cx.theme().mode,
            today: self.current_logical_today(cx),
            first_weekday: self.effective_first_weekday(cx),
            hour_cycle: self
                .day_snapshot(cx)
                .and_then(|snapshot| snapshot.locale.as_ref())
                .map(|locale| locale.hour_cycle),
            page: self.page,
            panel: self.side_panel,
            placement: previous.placement,
            arrangement: previous.arrangement,
            focus_two_columns: previous.focus_two_columns,
            enabled: self.selfreg_enabled,
            link: self.live_link(cx),
        };
        if previous.change(&context).should_notify() {
            self.categories.update(cx, |store, cx| {
                store.sync_context(
                    context.formatter,
                    context.link.clone(),
                    context.page == Page::Rules,
                    cx,
                );
            });
            self.context.update(cx, |shared, cx| {
                shared.replace(context, cx);
            });
        }
    }

    pub(super) fn sync_shell_layout(
        &mut self,
        placement: crate::layout::PanelPlacement,
        arrangement: crate::layout::ChartArrangement,
        focus_two_columns: bool,
        cx: &mut Context<Self>,
    ) {
        self.sync_shell_context(cx);
        let shared = self.context.read(cx);
        if shared.placement != placement
            || shared.arrangement != arrangement
            || shared.focus_two_columns != focus_two_columns
        {
            self.context.update(cx, |shared, cx| {
                shared.placement = placement;
                shared.arrangement = arrangement;
                shared.focus_two_columns = focus_two_columns;
                cx.notify();
            });
        }
        let shared = self.context.read(cx).clone();
        self.categories.update(cx, |store, cx| {
            store.sync_layout(shared.text_scale, shared.arrangement, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::runtime::ThemeBundle, format::Formatter, text_scale::TextScale};
    use gpui_kit::component::ThemeMode;
    use jiff::civil::{Weekday, date};

    fn context() -> ShellContext {
        ShellContext {
            formatter: Formatter::new(quartz_i18n::Language::English),
            tokens: ThemeBundle::embedded().expect("embedded theme").tokens(),
            text_scale: TextScale::UNSCALED,
            mode: ThemeMode::Light,
            today: date(2026, 11, 21),
            first_weekday: Some(Weekday::Monday),
            hour_cycle: Some(quartz_protocol::state::HourCycle::H24),
            page: Page::Today,
            panel: None,
            placement: crate::layout::PanelPlacement::Closed,
            arrangement: crate::layout::ChartArrangement::Stacked,
            focus_two_columns: false,
            enabled: None,
            link: None,
        }
    }

    #[test]
    fn unchanged_values_do_not_request_notification() {
        let context = context();
        let change = context.change(&context.clone());
        assert_eq!(change, ContextChange::Unchanged);
        assert!(!change.should_notify());
    }

    #[test]
    fn every_shared_input_change_requests_notification() {
        type Mutation = fn(&mut ShellContext);
        let mutations: [(&str, Mutation); 13] = [
            ("tokens", |c| {
                c.tokens = ThemeBundle::embedded().expect("embedded theme").tokens()
            }),
            ("text_scale", |c| {
                c.text_scale = TextScale::try_new(1.25).expect("valid scale")
            }),
            ("mode", |c| c.mode = ThemeMode::Dark),
            ("today", |c| c.today = date(2026, 11, 22)),
            ("first_weekday", |c| c.first_weekday = None),
            ("hour_cycle", |c| c.hour_cycle = None),
            ("page", |c| c.page = Page::Week),
            ("panel", |c| {
                c.panel = Some(super::super::side_panel::SidePanel::Details)
            }),
            ("placement", |c| {
                c.placement = crate::layout::PanelPlacement::Beside
            }),
            ("arrangement", |c| {
                c.arrangement = crate::layout::ChartArrangement::SideBySide
            }),
            ("focus_two_columns", |c| c.focus_two_columns = true),
            ("enabled", |c| c.enabled = Some(true)),
            ("link", |c| {
                c.link = Some(crate::link::Link::closed_for_test())
            }),
        ];
        let original = context();
        for (name, mutate) in mutations {
            let mut next = original.clone();
            mutate(&mut next);
            let change = original.change(&next);
            assert_eq!(change, ContextChange::Values, "changed input: {name}");
            assert!(change.should_notify(), "changed input: {name}");
        }
    }

    #[test]
    fn formatter_change_also_requests_settings_input_synchronization() {
        let original = context();
        let mut next = original.clone();
        next.formatter = Formatter::new(quartz_i18n::Language::SimplifiedChinese);
        next.today = date(2026, 11, 22);
        assert_eq!(original.change(&next), ContextChange::Formatter);
        assert!(original.change(&next).should_notify());
    }

    #[test]
    fn only_the_selected_page_refreshes_after_a_context_change() {
        let pages = [
            Page::Today,
            Page::Week,
            Page::Rules,
            Page::SelfReg,
            Page::Settings,
        ];
        for selected in pages {
            let refreshed: Vec<_> = pages
                .into_iter()
                .filter(|page| should_refresh_page(selected, *page))
                .collect();
            assert_eq!(refreshed, vec![selected]);
        }
        let original = context();
        let mut next = original.clone();
        next.today = date(2026, 11, 22);
        assert!(original.change(&next).should_notify());
        assert!(!should_refresh_page(next.page, Page::Week));
        next.page = Page::Week;
        assert!(original.change(&next).should_notify());
        assert!(should_refresh_page(next.page, Page::Week));
    }

    #[test]
    fn cloned_connection_is_unchanged_and_reconnection_and_disconnect_notify() {
        let mut connected = context();
        connected.link = Some(crate::link::Link::closed_for_test());
        assert_eq!(
            connected.change(&connected.clone()),
            ContextChange::Unchanged
        );
        let mut next = connected.clone();
        next.link = Some(crate::link::Link::closed_for_test());
        assert_eq!(connected.change(&next), ContextChange::Values);
        next.link = None;
        assert_eq!(connected.change(&next), ContextChange::Values);
        assert_eq!(next.change(&connected), ContextChange::Values);
    }
}
