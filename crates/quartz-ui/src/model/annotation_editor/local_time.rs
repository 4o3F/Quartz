//! Logical-day endpoints, local clock parsing and daylight saving time resolution.

use jiff::tz::AmbiguousOffset;
use quartz_schema as wire;
use snafu::Snafu;

use crate::request::UtcRange;

/// Default duration in minutes when creating an annotation without a preselected range.
const DEFAULT_CREATE_DURATION_MINUTES: i64 = 30;
/// Default local start hour when creating an annotation from the list button.
const DEFAULT_CREATE_START_HOUR: i8 = 9;
/// Milliseconds in one minute.
pub(super) const MILLIS_PER_MINUTE: i64 = 60_000;
/// Maximum distance from a logical day boundary that still uses an adjacent-day label
/// (25 hours covers DST fall-back days).
const MAX_ADJACENT_DAY_MS: i64 = 25 * 60 * MILLIS_PER_MINUTE;
/// Maximum accepted hour value (`24:00` marks the exclusive end of a midnight-based day).
const MAX_HOUR_END_OF_DAY: u8 = 24;
/// Minutes per hour for `HH:MM` parsing.
const MINUTES_PER_HOUR_U8: u8 = 60;
/// Required length of the minute digits in `HH:MM`.
const MINUTE_DIGITS_LEN: usize = 2;
/// Allowed length range of the hour digits in `H:MM` or `HH:MM`.
const MAX_HOUR_DIGITS_LEN: usize = 2;
/// Logical-day time bounds and time zone copied from the loaded live `Day`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DayTimeContext {
    pub(crate) date: wire::topic::LocalDate,
    pub(crate) bounds: UtcRange,
    pub(crate) zone: jiff::tz::TimeZone,
}

/// Which boundary of a half-open `[start, end)` annotation range is being resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EndpointRole {
    Start,
    End,
}

/// Whether an annotation endpoint lies inside the shown logical day (editable via `HH:MM`) or
/// outside its bounds (shown read-only with a day hint and preserved verbatim on save).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EndpointBoundary {
    InDay,
    OutsideDay,
}

/// Day-relative display hint for a read-only annotation endpoint outside the shown logical day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OutsideDayHint {
    PreviousDay { hm: String },
    NextDay { hm: String },
    DateTime { text: String },
}

/// Disambiguation choice when a local `HH:MM` repeats during a DST fall-back fold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FoldChoice {
    #[default]
    Earlier,
    Later,
}

/// Parsed `HH:MM` value prior to logical-day and DST resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedClockTime {
    hour: u8,
    minute: u8,
}

/// Client-side validation failure for annotation start/end `HH:MM` inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
pub(crate) enum ValidateAnnotationTimeError {
    #[snafu(display("annotation time must use HH:MM format"))]
    InvalidFormat,
    #[snafu(display("annotation time falls in a daylight saving time gap"))]
    DstGap,
    #[snafu(display("annotation time is outside the shown logical day"))]
    OutsideDay,
    #[snafu(display("annotation end time must be after start time"))]
    EndNotAfterStart,
}

fn parse_hm(raw: &str) -> Result<ParsedClockTime, ValidateAnnotationTimeError> {
    let trimmed = raw.trim();
    let (hour_str, minute_str) = trimmed
        .split_once(':')
        .ok_or(ValidateAnnotationTimeError::InvalidFormat)?;
    if hour_str.is_empty()
        || hour_str.len() > MAX_HOUR_DIGITS_LEN
        || minute_str.len() != MINUTE_DIGITS_LEN
        || !hour_str.bytes().all(|byte| byte.is_ascii_digit())
        || !minute_str.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(ValidateAnnotationTimeError::InvalidFormat);
    }
    let hour: u8 = hour_str
        .parse()
        .map_err(|_| ValidateAnnotationTimeError::InvalidFormat)?;
    let minute: u8 = minute_str
        .parse()
        .map_err(|_| ValidateAnnotationTimeError::InvalidFormat)?;
    if minute >= MINUTES_PER_HOUR_U8 {
        return Err(ValidateAnnotationTimeError::InvalidFormat);
    }
    if hour > MAX_HOUR_END_OF_DAY || (hour == MAX_HOUR_END_OF_DAY && minute > 0) {
        return Err(ValidateAnnotationTimeError::OutsideDay);
    }
    Ok(ParsedClockTime { hour, minute })
}

impl DayTimeContext {
    /// Formats a UTC millisecond timestamp as `HH:MM` in this day's time zone, using `24:00`
    /// when `role` is [`EndpointRole::End`] at the exclusive midnight end of the day.
    #[must_use]
    pub(crate) fn format_endpoint_hm(&self, utc_ms: i64, role: EndpointRole) -> String {
        let Ok(end_ts) = jiff::Timestamp::from_millisecond(self.bounds.end) else {
            return String::new();
        };
        let end_zdt = end_ts.to_zoned_datetime(self.zone.clone());
        if role == EndpointRole::End
            && utc_ms == self.bounds.end
            && end_zdt.time() == jiff::civil::time(0, 0, 0, 0)
        {
            return "24:00".to_owned();
        }
        let Ok(ts) = jiff::Timestamp::from_millisecond(utc_ms) else {
            return String::new();
        };
        let local = ts.to_zoned_datetime(self.zone.clone());
        format!("{:02}:{:02}", local.hour(), local.minute())
    }

    /// Detects whether `utc_ms` lies in the later occurrence of a DST fall-back fold.
    #[must_use]
    pub(crate) fn detect_fold_choice(&self, utc_ms: i64) -> FoldChoice {
        let Ok(ts) = jiff::Timestamp::from_millisecond(utc_ms) else {
            return FoldChoice::Earlier;
        };
        let zdt = ts.to_zoned_datetime(self.zone.clone());
        match self.zone.to_ambiguous_timestamp(zdt.datetime()).offset() {
            AmbiguousOffset::Fold { after, .. } if zdt.offset() == after => FoldChoice::Later,
            AmbiguousOffset::Unambiguous { .. }
            | AmbiguousOffset::Gap { .. }
            | AmbiguousOffset::Fold { .. } => FoldChoice::Earlier,
        }
    }

    /// Returns `(earlier, later)` UTC offsets when `raw` parses to a repeated local time inside
    /// this logical day.
    #[must_use]
    pub(crate) fn fold_offsets_for_input(
        &self,
        raw: &str,
        role: EndpointRole,
    ) -> Option<(jiff::tz::Offset, jiff::tz::Offset)> {
        let parsed = parse_hm(raw).ok()?;
        if parsed.hour == MAX_HOUR_END_OF_DAY {
            return None;
        }
        let start_zdt = jiff::Timestamp::from_millisecond(self.bounds.start)
            .ok()?
            .to_zoned_datetime(self.zone.clone());
        let end_zdt = jiff::Timestamp::from_millisecond(self.bounds.end)
            .ok()?
            .to_zoned_datetime(self.zone.clone());
        let is_midnight_boundary = end_zdt.time() == jiff::civil::time(0, 0, 0, 0);
        let hour = i8::try_from(parsed.hour).ok()?;
        let minute = i8::try_from(parsed.minute).ok()?;

        let mut dates = vec![start_zdt.date()];
        if end_zdt.date() != start_zdt.date() && !is_midnight_boundary {
            dates.push(end_zdt.date());
        }
        for candidate_date in dates {
            let dt = candidate_date.at(hour, minute, 0, 0);
            if let AmbiguousOffset::Fold { before, after } =
                self.zone.to_ambiguous_timestamp(dt).offset()
            {
                let before_ms = before.to_timestamp(dt).ok()?.as_millisecond();
                let after_ms = after.to_timestamp(dt).ok()?.as_millisecond();
                if self.timestamp_in_day(before_ms, role, is_midnight_boundary)
                    && self.timestamp_in_day(after_ms, role, is_midnight_boundary)
                {
                    return Some((before, after));
                }
            }
        }
        None
    }

    /// Formats a UTC offset as `UTC±HH:MM` for DST disambiguation controls.
    #[must_use]
    #[cfg(windows)]
    pub(crate) fn format_utc_offset(offset: jiff::tz::Offset) -> String {
        format!("UTC{offset}")
    }

    /// Classifies whether `utc_ms` lies inside the shown logical day for `role`, or outside it.
    #[must_use]
    pub(crate) const fn classify_endpoint(
        &self,
        utc_ms: i64,
        role: EndpointRole,
    ) -> EndpointBoundary {
        let in_day = match role {
            EndpointRole::Start => utc_ms >= self.bounds.start && utc_ms < self.bounds.end,
            EndpointRole::End => utc_ms > self.bounds.start && utc_ms <= self.bounds.end,
        };
        if in_day {
            EndpointBoundary::InDay
        } else {
            EndpointBoundary::OutsideDay
        }
    }

    /// Formats a day-relative hint for an endpoint outside the shown logical day bounds.
    #[must_use]
    pub(crate) fn outside_day_hint(&self, utc_ms: i64) -> OutsideDayHint {
        let Ok(ts) = jiff::Timestamp::from_millisecond(utc_ms) else {
            return OutsideDayHint::DateTime {
                text: String::new(),
            };
        };
        let local = ts.to_zoned_datetime(self.zone.clone());
        let hm = format!("{:02}:{:02}", local.hour(), local.minute());
        if utc_ms < self.bounds.start {
            let is_prev_day = jiff::Timestamp::from_millisecond(self.bounds.start)
                .ok()
                .map(|start_ts| start_ts.to_zoned_datetime(self.zone.clone()).date())
                .is_some_and(|start_date| {
                    (local.date() == start_date
                        || start_date.yesterday().ok() == Some(local.date()))
                        && self.bounds.start.saturating_sub(utc_ms) <= MAX_ADJACENT_DAY_MS
                });
            if is_prev_day {
                return OutsideDayHint::PreviousDay { hm };
            }
        } else if utc_ms > self.bounds.end {
            let is_next_day = jiff::Timestamp::from_millisecond(self.bounds.end)
                .ok()
                .map(|end_ts| end_ts.to_zoned_datetime(self.zone.clone()).date())
                .is_some_and(|end_date| {
                    (local.date() == end_date || end_date.tomorrow().ok() == Some(local.date()))
                        && utc_ms.saturating_sub(self.bounds.end) <= MAX_ADJACENT_DAY_MS
                });
            if is_next_day {
                return OutsideDayHint::NextDay { hm };
            }
        }
        OutsideDayHint::DateTime {
            text: format!("{} {hm}", local.date()),
        }
    }

    /// Parses and resolves a single in-day `HH:MM` endpoint against this logical day.
    ///
    /// # Errors
    /// Returns [`ValidateAnnotationTimeError`] if `raw` is malformed, falls in a DST gap,
    /// or lies outside the shown logical day.
    pub(crate) fn parse_endpoint(
        &self,
        raw: &str,
        role: EndpointRole,
        fold: FoldChoice,
    ) -> Result<i64, ValidateAnnotationTimeError> {
        let clock = parse_hm(raw)?;
        let utc_ms = self.resolve_endpoint(clock, role, fold)?;
        let in_bounds = match role {
            EndpointRole::Start => utc_ms >= self.bounds.start && utc_ms < self.bounds.end,
            EndpointRole::End => utc_ms >= self.bounds.start && utc_ms <= self.bounds.end,
        };
        if !in_bounds {
            return Err(ValidateAnnotationTimeError::OutsideDay);
        }
        Ok(utc_ms)
    }

    /// Resolves and validates `start_raw` and `end_raw` (`HH:MM`) into a half-open UTC range
    /// inside this logical day.
    ///
    /// # Errors
    /// Returns [`ValidateAnnotationTimeError`] if either input is malformed, falls in a DST gap,
    /// lies outside the shown logical day, or has `end <= start`.
    #[cfg(test)]
    pub(crate) fn parse_time_range(
        &self,
        start_raw: &str,
        end_raw: &str,
        start_fold: FoldChoice,
        end_fold: FoldChoice,
    ) -> Result<UtcRange, ValidateAnnotationTimeError> {
        let start = self.parse_endpoint(start_raw, EndpointRole::Start, start_fold)?;
        let end = self.parse_endpoint(end_raw, EndpointRole::End, end_fold)?;
        if end <= start {
            return Err(ValidateAnnotationTimeError::EndNotAfterStart);
        }
        Ok(UtcRange { start, end })
    }

    /// Computes a default half-hour UTC range inside this logical day for the "New annotation"
    /// button when no range was preselected.
    #[must_use]
    pub(crate) fn default_create_range(&self) -> UtcRange {
        let duration_ms = DEFAULT_CREATE_DURATION_MINUTES * MILLIS_PER_MINUTE;
        let preferred_start = self
            .date
            .at(DEFAULT_CREATE_START_HOUR, 0, 0, 0)
            .to_zoned_datetime(self.zone.clone())
            .ok()
            .map(|zdt| zdt.timestamp().as_millisecond())
            .filter(|&ms| {
                ms >= self.bounds.start && ms.saturating_add(duration_ms) <= self.bounds.end
            });
        let start = preferred_start.unwrap_or(self.bounds.start);
        let end = start.saturating_add(duration_ms).min(self.bounds.end);
        UtcRange { start, end }
    }

    fn timestamp_in_day(
        &self,
        utc_ms: i64,
        role: EndpointRole,
        is_midnight_boundary: bool,
    ) -> bool {
        if is_midnight_boundary {
            return utc_ms >= self.bounds.start && utc_ms <= self.bounds.end;
        }
        match role {
            EndpointRole::Start => utc_ms >= self.bounds.start && utc_ms < self.bounds.end,
            EndpointRole::End => utc_ms > self.bounds.start && utc_ms <= self.bounds.end,
        }
    }

    fn resolve_endpoint(
        &self,
        clock: ParsedClockTime,
        role: EndpointRole,
        fold: FoldChoice,
    ) -> Result<i64, ValidateAnnotationTimeError> {
        let start_zdt = jiff::Timestamp::from_millisecond(self.bounds.start)
            .map_err(|_| ValidateAnnotationTimeError::OutsideDay)?
            .to_zoned_datetime(self.zone.clone());
        let end_zdt = jiff::Timestamp::from_millisecond(self.bounds.end)
            .map_err(|_| ValidateAnnotationTimeError::OutsideDay)?
            .to_zoned_datetime(self.zone.clone());
        let is_midnight_boundary = end_zdt.time() == jiff::civil::time(0, 0, 0, 0);

        if clock.hour == MAX_HOUR_END_OF_DAY {
            return match role {
                EndpointRole::Start => Err(ValidateAnnotationTimeError::OutsideDay),
                EndpointRole::End if is_midnight_boundary => Ok(self.bounds.end),
                EndpointRole::End => Err(ValidateAnnotationTimeError::OutsideDay),
            };
        }

        let hour =
            i8::try_from(clock.hour).map_err(|_| ValidateAnnotationTimeError::InvalidFormat)?;
        let minute =
            i8::try_from(clock.minute).map_err(|_| ValidateAnnotationTimeError::InvalidFormat)?;

        let mut candidate_dates = vec![start_zdt.date()];
        if end_zdt.date() != start_zdt.date() && !is_midnight_boundary {
            candidate_dates.push(end_zdt.date());
        }

        let mut saw_gap = false;
        for candidate_date in candidate_dates {
            let dt = candidate_date.at(hour, minute, 0, 0);
            let ambiguous = self.zone.to_ambiguous_timestamp(dt);
            match ambiguous.offset() {
                AmbiguousOffset::Gap { before, .. } => {
                    if let Ok(shifted) = before.to_timestamp(dt) {
                        let shifted_ms = shifted.as_millisecond();
                        if shifted_ms >= self.bounds.start && shifted_ms <= self.bounds.end {
                            saw_gap = true;
                        }
                    }
                }
                AmbiguousOffset::Unambiguous { offset } => {
                    let ts = offset
                        .to_timestamp(dt)
                        .map_err(|_| ValidateAnnotationTimeError::OutsideDay)?
                        .as_millisecond();
                    if self.timestamp_in_day(ts, role, is_midnight_boundary) {
                        return Ok(ts);
                    }
                }
                AmbiguousOffset::Fold { before, after } => {
                    let before_ms = before
                        .to_timestamp(dt)
                        .map_err(|_| ValidateAnnotationTimeError::OutsideDay)?
                        .as_millisecond();
                    let after_ms = after
                        .to_timestamp(dt)
                        .map_err(|_| ValidateAnnotationTimeError::OutsideDay)?
                        .as_millisecond();
                    let before_ok = self.timestamp_in_day(before_ms, role, is_midnight_boundary);
                    let after_ok = self.timestamp_in_day(after_ms, role, is_midnight_boundary);
                    match (fold, before_ok, after_ok) {
                        (FoldChoice::Earlier, true, _) => return Ok(before_ms),
                        (FoldChoice::Later, _, true) => return Ok(after_ms),
                        (FoldChoice::Earlier, false, true) => return Ok(after_ms),
                        (FoldChoice::Later, true, false) => return Ok(before_ms),
                        (_, false, false) => {}
                    }
                }
            }
        }

        if saw_gap {
            Err(ValidateAnnotationTimeError::DstGap)
        } else {
            Err(ValidateAnnotationTimeError::OutsideDay)
        }
    }
}

pub(super) fn format_utc_hm(utc_ms: i64) -> String {
    match jiff::Timestamp::from_millisecond(utc_ms) {
        Ok(ts) => {
            let utc = ts.to_zoned_datetime(jiff::tz::TimeZone::UTC);
            format!("{:02}:{:02}", utc.hour(), utc.minute())
        }
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{utc_day_context, zone_day_context};
    use super::*;
    #[test]
    fn time_input_validation_rejects_inverted_outside_day_and_dst_gap() {
        let utc_ctx = utc_day_context("2026-11-21");
        assert_eq!(
            utc_ctx.parse_time_range("14:00", "13:00", FoldChoice::Earlier, FoldChoice::Earlier),
            Err(ValidateAnnotationTimeError::EndNotAfterStart)
        );
        assert_eq!(
            utc_ctx.parse_time_range("14:00", "14:00", FoldChoice::Earlier, FoldChoice::Earlier),
            Err(ValidateAnnotationTimeError::EndNotAfterStart)
        );
        assert_eq!(
            utc_ctx.parse_time_range("24:00", "24:00", FoldChoice::Earlier, FoldChoice::Earlier),
            Err(ValidateAnnotationTimeError::OutsideDay)
        );
        assert_eq!(
            utc_ctx.parse_time_range("09:00", "25:00", FoldChoice::Earlier, FoldChoice::Earlier),
            Err(ValidateAnnotationTimeError::OutsideDay)
        );
        assert_eq!(
            utc_ctx.parse_time_range("09:00", "24:30", FoldChoice::Earlier, FoldChoice::Earlier),
            Err(ValidateAnnotationTimeError::OutsideDay)
        );
        assert_eq!(
            utc_ctx.parse_time_range("09:60", "10:00", FoldChoice::Earlier, FoldChoice::Earlier),
            Err(ValidateAnnotationTimeError::InvalidFormat)
        );
        assert_eq!(
            utc_ctx.parse_time_range("bad", "10:00", FoldChoice::Earlier, FoldChoice::Earlier),
            Err(ValidateAnnotationTimeError::InvalidFormat)
        );
        let valid_end_of_day = utc_ctx
            .parse_time_range("23:00", "24:00", FoldChoice::Earlier, FoldChoice::Earlier)
            .expect("24:00 is valid exclusive end");
        assert_eq!(valid_end_of_day.end, utc_ctx.bounds.end);

        // Partial day bounds reject local times outside [bounds.start, bounds.end].
        let narrow = DayTimeContext {
            date: utc_ctx.date,
            bounds: UtcRange {
                start: utc_ctx.bounds.start + 8 * 60 * MILLIS_PER_MINUTE,
                end: utc_ctx.bounds.start + 20 * 60 * MILLIS_PER_MINUTE,
            },
            zone: jiff::tz::TimeZone::UTC,
        };
        assert_eq!(
            narrow.parse_time_range("07:30", "09:00", FoldChoice::Earlier, FoldChoice::Earlier),
            Err(ValidateAnnotationTimeError::OutsideDay)
        );
        assert_eq!(
            narrow.parse_time_range("19:00", "21:00", FoldChoice::Earlier, FoldChoice::Earlier),
            Err(ValidateAnnotationTimeError::OutsideDay)
        );

        // America/Los_Angeles spring-forward gap on 2026-03-08 skips 02:00..03:00.
        let spring = zone_day_context("2026-03-08", "America/Los_Angeles");
        assert_eq!(
            spring.parse_time_range("02:30", "03:30", FoldChoice::Earlier, FoldChoice::Earlier),
            Err(ValidateAnnotationTimeError::DstGap)
        );
        let across_gap = spring
            .parse_time_range("01:30", "03:30", FoldChoice::Earlier, FoldChoice::Earlier)
            .expect("range spanning DST gap");
        assert_eq!(across_gap.end - across_gap.start, 60 * MILLIS_PER_MINUTE);
    }

    #[test]
    fn dst_fold_disambiguates_earlier_and_later_occurrences() {
        let fall = zone_day_context("2026-11-01", "America/Los_Angeles");
        let offsets = fall
            .fold_offsets_for_input("01:20", EndpointRole::Start)
            .expect("repeated hour has two offsets");
        assert_ne!(offsets.0, offsets.1);

        let span = fall
            .parse_time_range("01:20", "01:45", FoldChoice::Earlier, FoldChoice::Later)
            .expect("earlier -07 to later -08");
        assert_eq!(span.end - span.start, 85 * MILLIS_PER_MINUTE);
        assert_eq!(fall.detect_fold_choice(span.start), FoldChoice::Earlier);
        assert_eq!(fall.detect_fold_choice(span.end), FoldChoice::Later);
        assert_eq!(
            fall.parse_time_range("01:45", "01:20", FoldChoice::Later, FoldChoice::Earlier),
            Err(ValidateAnnotationTimeError::EndNotAfterStart)
        );
    }
}
