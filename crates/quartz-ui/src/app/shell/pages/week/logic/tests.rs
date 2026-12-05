use super::*;
use crate::{
    model::{PageVisibility, ProgressUpdate, QueryProgress},
    request::{LoadDataError, RequestCoreError},
};
use jiff::civil::date;

#[test]
fn opening_uses_the_current_date_and_requires_a_locale() {
    let mut week = WeekPage::new();
    let today = date(2026, 11, 21);
    assert_eq!(open(&mut week, today, None), WeekEffect::None);
    assert!(week.week_start().is_none());
    let WeekEffect::Query {
        week_start,
        today: requested_today,
        ..
    } = open(&mut week, today, Some(Weekday::Sunday))
    else {
        panic!("opening a localized week requests its data");
    };
    assert_eq!(week_start, date(2026, 11, 15));
    assert_eq!(requested_today, today);
}

#[test]
fn hidden_week_realigns_on_rollover_and_waits_until_opened() {
    let mut week = WeekPage::new();
    let previous_today = date(2026, 11, 21);
    let today = date(2026, 11, 23);
    let _ = open(&mut week, previous_today, Some(Weekday::Monday));
    assert_eq!(
        week.on_snapshot_changed(
            previous_today,
            today,
            Some(Weekday::Monday),
            PageVisibility::Hidden
        ),
        WeekEffect::None
    );
    assert_eq!(week.week_start(), Some(today));
    assert!(matches!(
        open(&mut week, today, Some(Weekday::Monday)),
        WeekEffect::Query { .. }
    ));
}

#[test]
fn losing_locale_clears_range_and_rejects_old_progress_and_results() {
    let mut week = WeekPage::new();
    let WeekEffect::Query {
        generation,
        week_start,
        today,
        ..
    } = open(&mut week, date(2026, 11, 21), Some(Weekday::Monday))
    else {
        panic!("opening a localized week requests its data");
    };
    let progress = QueryProgress { done: 1, total: 6 };
    assert_eq!(
        week.apply_progress(generation, progress),
        ProgressUpdate::Applied
    );
    assert_eq!(
        week.on_snapshot_changed(today, today, None, PageVisibility::Hidden),
        WeekEffect::None
    );
    assert!(week.week_start().is_none());
    let formatter = Formatter::new(quartz_i18n::Language::English);
    assert!(subtitle(&week, &formatter).is_none());
    assert_eq!(
        week.apply_progress(generation, progress),
        ProgressUpdate::Ignored
    );
    assert_eq!(
        week.apply_loaded(
            generation,
            week_start,
            today,
            Err(LoadDataError::from(RequestCoreError::Disconnected)),
            None
        ),
        WeekEffect::None
    );
    assert!(matches!(week.state(), WeekLoadState::Loading));
}

#[test]
fn failed_subtitle_retains_the_selected_week_range() {
    let mut week = WeekPage::new();
    let WeekEffect::Query {
        generation,
        week_start,
        today,
        ..
    } = open(&mut week, date(2026, 11, 21), Some(Weekday::Monday))
    else {
        panic!("opening a localized week requests its data");
    };
    let _ = week.apply_loaded(
        generation,
        week_start,
        today,
        Err(LoadDataError::from(RequestCoreError::Disconnected)),
        None,
    );
    let formatter = Formatter::new(quartz_i18n::Language::English);
    assert_eq!(
        subtitle(&week, &formatter),
        Some(formatter.week_range(week_start, date(2026, 11, 22)))
    );
    #[cfg(feature = "preview")]
    {
        let total = std::time::Duration::from_secs((32 * 60 + 3) * 60);
        week.set_failure_total(total);
        assert!(
            subtitle(&week, &formatter)
                .expect("preview subtitle")
                .contains(&formatter.duration(total))
        );
    }
}
