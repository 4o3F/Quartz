//! Week page events and shared context supplied by the shell.

use gpui_kit::{AppContext as _, Context, Entity, EventEmitter, component::ActiveTheme as _};
use quartz_protocol::topic::LocalDate;

use super::{
    AppShell, Page,
    week_screen::{WeekContext, WeekScreen},
};

#[derive(Debug)]
pub(super) enum WeekEvent {
    EnsureCategories,
}
impl EventEmitter<WeekEvent> for WeekScreen {}

impl AppShell {
    pub(super) fn new_week(context: WeekContext, cx: &mut Context<Self>) -> Entity<WeekScreen> {
        let page = cx.new(|cx| WeekScreen::new(context, cx));
        cx.subscribe(&page, |this, page, event: &WeekEvent, cx| {
            match event {
                WeekEvent::EnsureCategories => {
                    this.ensure_rules_categories(cx);
                    page.update(cx, |page, cx| page.load_week(cx));
                }
            }
            cx.notify();
        })
        .detach();
        page
    }

    pub(super) fn sync_week_categories(&mut self, cx: &mut Context<Self>) {
        let week = self.week_screen.clone();
        self.rules_page().update(cx, |rules, cx| {
            let categories = rules.state.rules.categories();
            week.update(cx, |page, cx| {
                if page.categories.as_ref() != categories {
                    page.categories = categories.cloned();
                    cx.notify();
                }
            });
        });
    }

    /// Passes frame context without invalidating the page when values have not changed.
    pub(super) fn sync_week_context(&mut self, cx: &mut Context<Self>) {
        let formatter = self.formatter;
        let scale = self.text_scale.current();
        let today = self.current_logical_today();
        let first_weekday = self.effective_first_weekday();
        let active = self.page == Page::Week;
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let mode = cx.theme().mode;
        let link = self.live.as_ref().map(|live| live.link.clone());
        self.sync_week_categories(cx);
        self.week_screen.update(cx, |page, cx| {
            let changed = !std::rc::Rc::ptr_eq(&page.tokens, &tokens)
                || page.mode != mode
                || page.active != active
                || page.formatter != formatter
                || page.text_scale != scale
                || page.today != today
                || page.first_weekday != first_weekday;
            page.tokens = tokens;
            page.mode = mode;
            page.active = active;
            page.formatter = formatter;
            page.text_scale = scale;
            page.today = today;
            page.first_weekday = first_weekday;
            page.link = link;
            if changed {
                cx.notify();
            }
        });
    }

    pub(super) fn open_week_page(&mut self, cx: &mut Context<Self>) {
        self.sync_week_context(cx);
        self.week_screen
            .update(cx, |page, cx| page.open_week_page(cx));
    }

    pub(super) fn on_week_day_changed(&mut self, date: LocalDate, cx: &mut Context<Self>) {
        self.sync_week_context(cx);
        self.week_screen
            .update(cx, |page, cx| page.on_day_changed(date, cx));
    }

    pub(super) fn on_week_rules_mutated(&mut self, cx: &mut Context<Self>) {
        self.sync_week_context(cx);
        self.week_screen
            .update(cx, |page, cx| page.on_rules_mutated(cx));
    }

    pub(super) fn on_week_snapshot_changed(
        &mut self,
        previous_today: LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.sync_week_context(cx);
        self.week_screen
            .update(cx, |page, cx| page.on_snapshot_changed(previous_today, cx));
    }
}
