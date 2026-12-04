//! Week navigation and subtitle decisions independent of GPUI application state.
use crate::{
    format::{Arg, Formatter, Msg},
    model::{WeekEffect, WeekLoadState, WeekPage},
};
use jiff::civil::{Date, Weekday};

pub(super) fn open(week: &mut WeekPage, today: Date, first_weekday: Option<Weekday>) -> WeekEffect {
    let Some(first_weekday) = first_weekday else {
        return WeekEffect::None;
    };
    week.open(today, first_weekday)
}

pub(super) fn subtitle(week: &WeekPage, formatter: &Formatter) -> Option<String> {
    let range = week
        .week_start()
        .zip(week.week_end_inclusive())
        .map(|(start, end)| formatter.week_range(start, end));
    range.map(|range| {
        let status = match week.state() {
            WeekLoadState::Loading => formatter.text(Msg::WeekCalculating),
            WeekLoadState::Ready(data) if data.is_empty() => formatter.text(Msg::WeekNoRecords),
            WeekLoadState::Ready(data) => formatter.text_with(
                Msg::WeekTotal,
                &[Arg::Duration.with(&formatter.duration(data.total_active))],
            ),
            WeekLoadState::Failed { total_active, .. } => total_active
                .map(|total| {
                    formatter.text_with(
                        Msg::WeekTotal,
                        &[Arg::Duration.with(&formatter.duration(total))],
                    )
                })
                .unwrap_or_default(),
        };
        if status.is_empty() {
            range
        } else {
            format!("{range} · {status}")
        }
    })
}

#[cfg(test)]
mod tests;
