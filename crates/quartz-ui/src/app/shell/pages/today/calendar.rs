//! The Today date popover owns its open month and month navigation.
use crate::app::{
    shell::{calendar::*, pages::today::TodayScreen},
    widgets::Widgets,
};
use gpui_kit::{AnyElement, Context};
use jiff::civil::Date;

#[derive(Debug, Default)]
pub(super) struct TodayCalendar {
    month: Option<CalendarMonth>,
}

impl TodayCalendar {
    pub(super) fn toggle(&mut self, selected: Date) {
        self.month = match self.month {
            None => Some(CalendarMonth::new(selected)),
            Some(_) => None,
        };
    }

    pub(super) fn dismiss(&mut self) -> bool {
        self.month.take().is_some()
    }

    #[cfg(any(test, feature = "preview"))]
    pub(super) fn open(&mut self, selected: Date) {
        self.month = Some(CalendarMonth::new(selected));
    }

    pub(super) fn is_open(&self) -> bool {
        self.month.is_some()
    }

    pub(super) fn step(&mut self, direction: MonthDirection, today: Date) -> bool {
        let Some(next) = self.month.and_then(|month| month.step(direction, today)) else {
            return false;
        };
        self.month = Some(next);
        true
    }

    pub(super) fn render(
        &self,
        ui: &Widgets<'_>,
        formatter: crate::format::Formatter,
        selected: Date,
        snapshot: Option<&quartz_schema::state::StateSnapshot>,
        cx: &Context<TodayScreen>,
    ) -> Option<AnyElement> {
        let month = self.month?;
        let snapshot = snapshot?;
        let locale = snapshot.locale?;
        Some(render_calendar_popover(
            formatter,
            ui,
            CalendarPopover {
                month,
                selected: Some(selected),
                today: snapshot.logical_date,
                max_selectable: snapshot.logical_date,
                first_weekday: crate::model::weekday_from_protocol(locale.first_day_of_week),
                left: FLYOUT_LEFT,
                target: CalendarTarget::TodayDate,
            },
            cx,
            CalendarActions {
                move_month: |page, _, direction, cx| page.move_calendar_month(direction, cx),
                select: |page, _, date, cx| page.select_calendar_date(date, cx),
                dismiss: |page, _, cx| {
                    page.state.calendar.dismiss();
                    cx.notify();
                },
            },
        ))
    }
}

impl TodayScreen {
    pub(super) fn current_logical_today(&self) -> jiff::civil::Date {
        self.day_snapshot()
            .map(|snapshot| snapshot.logical_date)
            .unwrap_or_else(|| self.state.day.date())
    }

    pub(super) fn toggle_calendar(&mut self, cx: &mut Context<Self>) {
        if self
            .day_snapshot()
            .and_then(|snapshot| snapshot.locale)
            .is_none()
        {
            return;
        }
        self.state.calendar.toggle(self.state.day.date());
        self.state.timeline.clear_pointer_hover();
        cx.notify();
    }

    pub(super) fn move_calendar_month(
        &mut self,
        direction: crate::app::shell::calendar::MonthDirection,
        cx: &mut Context<Self>,
    ) {
        let Some(today) = self.day_snapshot().map(|snapshot| snapshot.logical_date) else {
            return;
        };
        if self.state.calendar.step(direction, today) {
            cx.notify();
        }
    }

    pub(super) fn select_calendar_date(&mut self, date: jiff::civil::Date, cx: &mut Context<Self>) {
        self.select_date(date, cx);
        self.state.calendar.dismiss();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_and_dismiss_keep_the_popover_state_private() {
        let selected = Date::new(2026, 12, 4).expect("valid date");
        let mut calendar = TodayCalendar::default();
        calendar.toggle(selected);
        assert!(calendar.is_open());
        calendar.toggle(selected);
        assert!(!calendar.is_open());
        assert!(!calendar.dismiss());
        calendar.open(selected);
        assert!(calendar.dismiss());
    }

    #[test]
    fn month_navigation_stops_at_the_current_month() {
        let today = Date::new(2026, 12, 4).expect("valid date");
        let mut calendar = TodayCalendar::default();
        assert!(!calendar.step(MonthDirection::Previous, today));
        calendar.open(today);
        assert!(!calendar.step(MonthDirection::Next, today));
        assert!(calendar.step(MonthDirection::Previous, today));
        assert!(calendar.step(MonthDirection::Next, today));
        assert!(!calendar.step(MonthDirection::Next, today));
    }
}
