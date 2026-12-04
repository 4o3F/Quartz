use crate::app::{shell::pages::today::TodayScreen, widgets::Widgets};
use gpui_kit::{AnyElement, Context};
use jiff::civil::{Date, Weekday};

use crate::app::shell::calendar::*;

impl TodayScreen {
    pub(super) fn current_logical_today(&self) -> jiff::civil::Date {
        self.day_snapshot()
            .map(|snapshot| snapshot.logical_date)
            .unwrap_or_else(|| self.state.day.date())
    }

    /// Uses the core locale for both the calendar and the Week page.
    pub(super) fn effective_first_weekday(&self) -> Option<Weekday> {
        self.day_snapshot()
            .and_then(|snapshot| snapshot.locale)
            .map(|locale| crate::model::weekday_from_protocol(locale.first_day_of_week))
    }

    pub(super) fn toggle_calendar(&mut self, cx: &mut Context<Self>) {
        if self
            .day_snapshot()
            .and_then(|snapshot| snapshot.locale)
            .is_none()
        {
            return;
        }
        self.state.calendar = match self.state.calendar {
            None => Some(CalendarMonth::new(self.state.day.date())),
            Some(_) => None,
        };
        self.state.hover = None;
        cx.notify();
    }

    fn move_calendar_target(
        &mut self,
        _: CalendarTarget,
        direction: MonthDirection,
        cx: &mut Context<Self>,
    ) {
        let Some(month) = self.state.calendar else {
            return;
        };
        let Some(today) = self.day_snapshot().map(|snapshot| snapshot.logical_date) else {
            return;
        };
        if let Some(next) = month.step(direction, today) {
            self.state.calendar = Some(next);
            cx.notify();
        }
    }

    fn select_calendar_date(&mut self, _: CalendarTarget, date: Date, cx: &mut Context<Self>) {
        self.select_date(date, cx);
        self.state.calendar = None;
        cx.notify();
    }

    fn dismiss_calendar(&mut self, _: CalendarTarget, cx: &mut Context<Self>) {
        self.state.calendar = None;
        cx.notify();
    }

    pub(super) fn render_calendar(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let shell_formatter = self.context.env.read(cx).formatter;

        let month = self.state.calendar?;
        let snapshot = self.day_snapshot()?;
        let locale = snapshot.locale?;
        let first_weekday = crate::model::weekday_from_protocol(locale.first_day_of_week);
        let today = snapshot.logical_date;
        Some(render_calendar_popover(
            shell_formatter,
            ui,
            CalendarPopover {
                month,
                selected: Some(self.state.day.date()),
                today,
                max_selectable: today,
                first_weekday,
                left: FLYOUT_LEFT,
                target: CalendarTarget::TodayDate,
            },
            cx,
            CalendarActions {
                move_month: Self::move_calendar_target,
                select: Self::select_calendar_date,
                dismiss: Self::dismiss_calendar,
            },
        ))
    }
}
