//! Shared configuration ownership and derived page inputs, observed independently of navigation.

use std::rc::Rc;

use gpui_kit::{Context, Entity, component::ActiveTheme as _};

use super::{AppShell, Page};

/// Owns shared configuration and derives the page inputs that do not depend on window layout.
#[derive(Debug, Clone)]
pub(in crate::app::shell) struct AppEnv {
    pub formatter: crate::format::Formatter,
    pub tokens: Rc<crate::app::tokens::Tokens>,
    pub text_scale: crate::text_scale::TextScale,
    pub mode: gpui_kit::component::ThemeMode,
    pub today: quartz_schema::topic::LocalDate,
    pub first_weekday: Option<jiff::civil::Weekday>,
    pub hour_cycle: Option<quartz_schema::state::HourCycle>,
    pub enabled: Option<bool>,
    pub link: Option<crate::link::Link>,
}

/// Owns page selection, panel selection and the current window layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::shell) struct ShellNav {
    pub page: Page,
    pub panel: Option<super::side_panel::SidePanel>,
    pub placement: crate::layout::PanelPlacement,
    pub arrangement: crate::layout::ChartArrangement,
    pub focus_two_columns: bool,
}

/// Handles to the independently observable inputs used by pages and their surfaces.
#[derive(Debug, Clone)]
pub(in crate::app::shell) struct PageContext {
    pub env: Entity<AppEnv>,
    pub nav: Entity<ShellNav>,
}

impl PageContext {
    pub(in crate::app::shell) fn observe<T: 'static>(&self, page: Page, cx: &mut Context<T>) {
        let nav = self.nav.clone();
        let mut previous = self.env.read(cx).clone();
        cx.observe(&self.env, move |_, env, cx| {
            let next = env.read(cx);
            let refresh = next.refreshes(&previous, page) && nav.read(cx).page == page;
            previous = next.clone();
            if refresh {
                cx.notify();
            }
        })
        .detach();
        let mut previous = *self.nav.read(cx);
        cx.observe(&self.nav, move |_, nav, cx| {
            let next = *nav.read(cx);
            if next.refreshes(previous, page) {
                cx.notify();
            }
            previous = next;
        })
        .detach();
    }
}

impl ShellNav {
    fn refreshes(self, previous: Self, page: Page) -> bool {
        if self.page != page {
            return false;
        }
        if previous.page != self.page {
            return true;
        }
        match page {
            Page::Week => false,
            Page::Settings | Page::Rules => {
                self.placement != previous.placement || self.arrangement != previous.arrangement
            }
            Page::SelfReg if self.focus_two_columns != previous.focus_two_columns => true,
            Page::Today | Page::SelfReg => {
                self.panel != previous.panel
                    || self.placement != previous.placement
                    || self.arrangement != previous.arrangement
            }
        }
    }
}

#[derive(Debug)]
pub(in crate::app::shell) struct FormatterChanged;
impl gpui_kit::EventEmitter<FormatterChanged> for AppEnv {}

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

impl AppEnv {
    fn refreshes(&self, previous: &Self, page: Page) -> bool {
        if self.formatter != previous.formatter
            || !Rc::ptr_eq(&self.tokens, &previous.tokens)
            || self.mode != previous.mode
            || self.text_scale != previous.text_scale
        {
            return true;
        }
        if page != Page::Today && !self.same_link(previous) {
            return true;
        }
        match page {
            Page::Today => false,
            Page::Week => {
                self.today != previous.today || self.first_weekday != previous.first_weekday
            }
            Page::Rules => self.today != previous.today,
            Page::SelfReg => {
                self.enabled != previous.enabled || self.hour_cycle != previous.hour_cycle
            }
            Page::Settings => {
                self.today != previous.today
                    || self.first_weekday != previous.first_weekday
                    || self.hour_cycle != previous.hour_cycle
            }
        }
    }

    fn same_link(&self, other: &Self) -> bool {
        match (&self.link, &other.link) {
            (Some(a), Some(b)) => a.same_connection(b),
            (None, None) => true,
            _ => false,
        }
    }

    fn replace(&mut self, next: Self, cx: &mut Context<Self>) {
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
            && self.enabled == other.enabled
            && self.same_link(other);
        if unchanged {
            ContextChange::Unchanged
        } else {
            ContextChange::Values
        }
    }
}

impl AppShell {
    pub(super) fn formatter(&self, cx: &gpui_kit::App) -> crate::format::Formatter {
        self.context.env.read(cx).formatter
    }
    pub(super) fn set_formatter(
        &mut self,
        value: crate::format::Formatter,
        cx: &mut Context<Self>,
    ) {
        self.context.env.update(cx, |env, cx| {
            let next = AppEnv {
                formatter: value,
                ..env.clone()
            };
            env.replace(next, cx);
        });
    }
    pub(super) fn tokens(&self, cx: &gpui_kit::App) -> Rc<crate::app::tokens::Tokens> {
        self.context.env.read(cx).tokens.clone()
    }
    pub(super) fn selfreg_enabled(&self, cx: &gpui_kit::App) -> Option<bool> {
        self.context.env.read(cx).enabled
    }
    pub(super) fn set_selfreg_enabled(&mut self, value: Option<bool>, cx: &mut Context<Self>) {
        self.context.env.update(cx, |env, cx| {
            if env.enabled != value {
                env.enabled = value;
                cx.notify();
            }
        });
    }
    pub(super) fn page(&self, cx: &gpui_kit::App) -> Page {
        self.context.nav.read(cx).page
    }
    pub(super) fn set_current_page(&mut self, value: Page, cx: &mut Context<Self>) {
        self.context.nav.update(cx, |nav, cx| {
            if nav.page != value {
                nav.page = value;
                cx.notify();
            }
        });
    }
    pub(super) fn side_panel(&self, cx: &gpui_kit::App) -> Option<super::side_panel::SidePanel> {
        self.context.nav.read(cx).panel
    }
    pub(super) fn set_side_panel(
        &mut self,
        value: Option<super::side_panel::SidePanel>,
        cx: &mut Context<Self>,
    ) {
        self.context.nav.update(cx, |nav, cx| {
            if nav.panel != value {
                nav.panel = value;
                cx.notify();
            }
        });
    }

    pub(in crate::app::shell) fn live_link(&self, cx: &gpui_kit::App) -> Option<crate::link::Link> {
        self.context.env.read(cx).link.clone()
    }

    pub(in crate::app::shell) fn day_snapshot(
        &self,
    ) -> Option<&quartz_schema::state::StateSnapshot> {
        self.snapshot.as_ref()
    }

    pub(in crate::app::shell) fn current_logical_today(
        &self,
        cx: &gpui_kit::App,
    ) -> jiff::civil::Date {
        self.context.env.read(cx).today
    }

    pub(super) fn update_snapshot(
        &mut self,
        snapshot: quartz_schema::state::StateSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.context.env.update(cx, |env, cx| {
            let next = AppEnv {
                today: snapshot.logical_date,
                first_weekday: snapshot
                    .locale
                    .map(|locale| crate::model::weekday_from_protocol(locale.first_day_of_week)),
                hour_cycle: snapshot.locale.map(|locale| locale.hour_cycle),
                ..env.clone()
            };
            env.replace(next, cx);
        });
        self.snapshot = Some(snapshot);
    }

    pub(super) fn refresh_shell_context(&mut self, cx: &mut Context<Self>) {
        let env = AppEnv {
            tokens: crate::app::system_theme::SystemTheme::tokens(cx),
            text_scale: self.text_scale.current(),
            mode: cx.theme().mode,
            ..self.context.env.read(cx).clone()
        };
        self.categories.update(cx, |store, cx| {
            store.sync_context(
                env.formatter,
                env.link.clone(),
                self.page(cx) == Page::Rules,
                cx,
            );
        });
        self.context
            .env
            .update(cx, |shared, cx| shared.replace(env, cx));
    }

    pub(super) fn refresh_shell_layout(
        &mut self,
        placement: crate::layout::PanelPlacement,
        arrangement: crate::layout::ChartArrangement,
        focus_two_columns: bool,
        cx: &mut Context<Self>,
    ) {
        let next = ShellNav {
            placement,
            arrangement,
            focus_two_columns,
            ..*self.context.nav.read(cx)
        };
        if *self.context.nav.read(cx) != next {
            self.context.nav.update(cx, |nav, cx| {
                *nav = next;
                cx.notify();
            });
        }
        let text_scale = self.context.env.read(cx).text_scale;
        self.categories.update(cx, |store, cx| {
            store.sync_layout(text_scale, arrangement, cx)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::runtime::ThemeBundle, format::Formatter, text_scale::TextScale};
    use gpui_kit::component::ThemeMode;
    use jiff::civil::{Weekday, date};

    fn context() -> AppEnv {
        AppEnv {
            formatter: Formatter::new(quartz_i18n::Language::English),
            tokens: ThemeBundle::embedded().expect("embedded theme").tokens(),
            text_scale: TextScale::UNSCALED,
            mode: ThemeMode::Light,
            today: date(2026, 11, 21),
            first_weekday: Some(Weekday::Monday),
            hour_cycle: Some(quartz_schema::state::HourCycle::H24),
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
        type Mutation = fn(&mut AppEnv);
        let mutations: [(&str, Mutation); 8] = [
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

    fn nav() -> ShellNav {
        ShellNav {
            page: Page::Today,
            panel: None,
            placement: crate::layout::PanelPlacement::Closed,
            arrangement: crate::layout::ChartArrangement::Stacked,
            focus_two_columns: false,
        }
    }

    #[test]
    fn navigation_refreshes_only_the_destination_page() {
        let previous = nav();
        let next = ShellNav {
            page: Page::Week,
            ..previous
        };
        for page in [
            Page::Today,
            Page::Week,
            Page::Rules,
            Page::SelfReg,
            Page::Settings,
        ] {
            assert_eq!(next.refreshes(previous, page), page == Page::Week);
        }
    }

    #[test]
    fn week_ignores_panel_and_layout_changes_and_selfreg_refreshes_for_arrangement() {
        let previous = ShellNav {
            page: Page::Week,
            ..nav()
        };
        let next = ShellNav {
            panel: Some(super::super::side_panel::SidePanel::Details),
            placement: crate::layout::PanelPlacement::Overlay,
            arrangement: crate::layout::ChartArrangement::SideBySide,
            ..previous
        };
        assert!(!next.refreshes(previous, Page::Week));
        let previous = ShellNav {
            page: Page::SelfReg,
            ..nav()
        };
        let next = ShellNav {
            arrangement: crate::layout::ChartArrangement::SideBySide,
            ..previous
        };
        assert!(next.refreshes(previous, Page::SelfReg));
    }

    #[test]
    fn environment_changes_refresh_only_the_pages_that_read_them() {
        let original = context();
        type Mutation = fn(&mut AppEnv);
        let cases: [(Mutation, &[Page]); 5] = [
            (|env| env.enabled = Some(true), &[Page::SelfReg]),
            (
                |env| env.hour_cycle = None,
                &[Page::SelfReg, Page::Settings],
            ),
            (
                |env| env.first_weekday = None,
                &[Page::Week, Page::Settings],
            ),
            (
                |env| env.today = date(2026, 11, 22),
                &[Page::Week, Page::Rules, Page::Settings],
            ),
            (
                |env| env.link = Some(crate::link::Link::closed_for_test()),
                &[Page::Week, Page::Rules, Page::SelfReg, Page::Settings],
            ),
        ];
        for (mutate, consumers) in cases {
            let mut next = original.clone();
            mutate(&mut next);
            for page in [
                Page::Today,
                Page::Week,
                Page::Rules,
                Page::SelfReg,
                Page::Settings,
            ] {
                assert_eq!(
                    next.refreshes(&original, page),
                    consumers.contains(&page),
                    "consumer {page:?}"
                );
            }
        }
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
