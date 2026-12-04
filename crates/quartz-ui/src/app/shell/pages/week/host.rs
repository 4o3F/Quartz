//! Week page events and shared context supplied by the shell.

use gpui_kit::{AppContext as _, Context, Entity, EventEmitter, component::ActiveTheme as _};
use quartz_protocol::topic::LocalDate;

use crate::app::shell::{
    AppShell, Page,
    pages::week::{WeekContext, WeekScreen},
};

#[derive(Debug)]
pub(in crate::app::shell) enum WeekEvent {
    EnsureCategories,
}
impl EventEmitter<WeekEvent> for WeekScreen {}

impl AppShell {
    pub(in crate::app::shell) fn new_week(
        context: WeekContext,
        cx: &mut Context<Self>,
    ) -> Entity<WeekScreen> {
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

    pub(in crate::app::shell) fn sync_week_categories(&mut self, cx: &mut Context<Self>) {
        let week = self.week_screen.clone();
        self.categories.update(cx, |store, cx| {
            let categories = store.model().categories();
            week.update(cx, |page, cx| page.sync_categories(categories, cx));
        });
    }

    /// Passes frame context without invalidating the page when values have not changed.
    pub(in crate::app::shell) fn sync_week_context(&mut self, cx: &mut Context<Self>) {
        let formatter = self.formatter;
        let scale = self.text_scale.current();
        let today = self.current_logical_today(cx);
        let first_weekday = self.effective_first_weekday(cx);
        let active = self.page == Page::Week;
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let mode = cx.theme().mode;
        let link = self.live_link(cx);
        self.sync_week_categories(cx);
        self.week_screen.update(cx, |page, cx| {
            page.sync_data_context(
                WeekContext {
                    formatter,
                    tokens,
                    text_scale: scale,
                    today,
                    first_weekday,
                    mode,
                },
                active,
                link,
                cx,
            )
        });
    }

    pub(in crate::app::shell) fn open_week_page(&mut self, cx: &mut Context<Self>) {
        self.sync_week_context(cx);
        self.week_screen.update(cx, |page, cx| page.activate(cx));
    }

    pub(in crate::app::shell) fn on_week_day_changed(
        &mut self,
        date: LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.sync_week_context(cx);
        self.week_screen
            .update(cx, |page, cx| page.on_day_changed(date, cx));
    }

    pub(in crate::app::shell) fn on_week_rules_mutated(&mut self, cx: &mut Context<Self>) {
        self.sync_week_context(cx);
        self.week_screen
            .update(cx, |page, cx| page.on_rules_mutated(cx));
    }

    pub(in crate::app::shell) fn on_week_snapshot_changed(
        &mut self,
        previous_today: LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.sync_week_context(cx);
        self.week_screen
            .update(cx, |page, cx| page.on_snapshot_changed(previous_today, cx));
    }
}
