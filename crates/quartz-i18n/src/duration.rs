//! Shared duration rounding and localized display, including precise editable values.

use std::time::Duration;

use crate::{Language, MessageArgument, MessageKey};

const SECONDS_PER_MINUTE: u64 = 60;
const MINUTES_PER_HOUR: u64 = 60;

/// Whole minutes rounded half up, with zero units omitted except for a zero duration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DurationParts {
    /// Less than one rounded hour, including zero minutes.
    Minutes(u64),
    /// Whole hours without remaining minutes.
    Hours(u64),
    /// Both hours and remaining minutes are nonzero.
    HoursMinutes {
        /// Whole hours.
        hours: u64,
        /// Remaining minutes, below sixty.
        minutes: u64,
    },
}

impl DurationParts {
    /// Rounds to the nearest minute; durations below thirty seconds become zero minutes.
    #[must_use]
    pub fn from_duration(duration: Duration) -> Self {
        let seconds = duration.as_secs();
        let total = seconds / SECONDS_PER_MINUTE
            + u64::from(seconds % SECONDS_PER_MINUTE >= SECONDS_PER_MINUTE / 2);
        match (total / MINUTES_PER_HOUR, total % MINUTES_PER_HOUR) {
            (0, minutes) => Self::Minutes(minutes),
            (hours, 0) => Self::Hours(hours),
            (hours, minutes) => Self::HoursMinutes { hours, minutes },
        }
    }

    /// Returns both unit counts for sentences that explicitly include zero units.
    #[must_use]
    pub const fn hours_minutes(self) -> (u64, u64) {
        match self {
            Self::Minutes(minutes) => (0, minutes),
            Self::Hours(hours) => (hours, 0),
            Self::HoursMinutes { hours, minutes } => (hours, minutes),
        }
    }
}

/// Formats durations in an explicit language without changing the global locale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DurationFormatter {
    language: Language,
}

impl DurationFormatter {
    /// Uses the same embedded messages as the core and user interface.
    #[must_use]
    pub const fn new(language: Language) -> Self {
        Self { language }
    }

    fn message(self, key: &str, arguments: &[MessageArgument<'_>]) -> String {
        MessageKey::new(key).format(self.language, arguments)
    }

    fn rounded(self, duration: Duration, keys: [&str; 3]) -> String {
        let parts = DurationParts::from_duration(duration);
        let (hours, minutes) = parts.hours_minutes();
        let key = match parts {
            DurationParts::Minutes(_) => keys[0],
            DurationParts::Hours(_) => keys[1],
            DurationParts::HoursMinutes { .. } => keys[2],
        };
        self.message(
            key,
            &[
                MessageArgument::new("hours", &hours.to_string()),
                MessageArgument::new("minutes", &minutes.to_string()),
            ],
        )
    }

    /// Rounded labels such as `1h 5m` or `1 小时 5 分`.
    #[must_use]
    pub fn short(self, duration: Duration) -> String {
        self.rounded(duration, ["duration.m", "duration.h", "duration.hm"])
    }

    /// Rounded tray labels such as `1h5m`, retaining the compact tray typography.
    #[must_use]
    pub fn compact(self, duration: Duration) -> String {
        self.rounded(
            duration,
            [
                "duration.compact.m",
                "duration.compact.h",
                "duration.compact.hm",
            ],
        )
    }

    /// A minute count without conversion to hours, such as `60m` or `60 分`.
    #[must_use]
    pub fn whole_minutes(self, minutes: u64) -> String {
        self.message(
            "duration.m",
            &[MessageArgument::new("minutes", &minutes.to_string())],
        )
    }

    /// A minute count with the full unit label, such as `60 min` or `60 分钟`.
    #[must_use]
    pub fn minute_count(self, minutes: u64) -> String {
        self.message(
            "duration.minutes",
            &[MessageArgument::new("minutes", &minutes.to_string())],
        )
    }

    /// Detail text retaining seconds and milliseconds, and omitting zero leading units.
    #[must_use]
    pub fn long(self, duration: Duration) -> String {
        let seconds = duration.as_secs();
        let millis = duration.subsec_millis();
        if seconds == 0 && millis > 0 {
            return self.message(
                "duration.long.milliseconds",
                &[MessageArgument::new("value", &millis.to_string())],
            );
        }
        if millis == 0 && seconds.is_multiple_of(SECONDS_PER_MINUTE) {
            return self.short(duration);
        }
        let second_text = seconds_text(Duration::new(
            seconds % SECONDS_PER_MINUTE,
            duration.subsec_nanos(),
        ));
        let hours = seconds / (SECONDS_PER_MINUTE * MINUTES_PER_HOUR);
        let minutes = (seconds / SECONDS_PER_MINUTE) % MINUTES_PER_HOUR;
        let key = if hours > 0 {
            "duration.long.hours_minutes_seconds"
        } else if minutes > 0 {
            "duration.long.minutes_seconds"
        } else {
            "duration.long.seconds"
        };
        self.message(
            key,
            &[
                MessageArgument::new("hours", &hours.to_string()),
                MessageArgument::new("minutes", &minutes.to_string()),
                MessageArgument::new("value", &second_text),
            ],
        )
    }

    /// Notification text in whole seconds, such as `2 min 15 sec`, without hour conversion.
    #[must_use]
    pub fn notification(self, duration: Duration) -> String {
        let seconds = duration.as_secs();
        self.message(
            if seconds < SECONDS_PER_MINUTE {
                "duration.notification.seconds"
            } else {
                "duration.notification.minutes_seconds"
            },
            &[
                MessageArgument::new("minutes", &(seconds / SECONDS_PER_MINUTE).to_string()),
                MessageArgument::new("seconds", &(seconds % SECONDS_PER_MINUTE).to_string()),
            ],
        )
    }

    /// Event evidence with minutes and fractional seconds, such as `0m 1.5s`.
    #[must_use]
    pub fn event(self, duration: Duration) -> String {
        self.message(
            "duration.event.minutes_seconds",
            &[
                MessageArgument::new(
                    "minutes",
                    &(duration.as_secs() / SECONDS_PER_MINUTE).to_string(),
                ),
                MessageArgument::new(
                    "value",
                    &seconds_text(Duration::new(
                        duration.as_secs() % SECONDS_PER_MINUTE,
                        duration.subsec_nanos(),
                    )),
                ),
            ],
        )
    }
}

/// Decimal seconds at millisecond precision, without trailing fractional zeroes.
#[must_use]
pub fn seconds_text(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let millis = duration.subsec_millis();
    if millis == 0 {
        seconds.to_string()
    } else {
        format!("{seconds}.{millis:03}")
            .trim_end_matches('0')
            .to_owned()
    }
}

/// Editable minutes or `minutes:seconds.milliseconds`, retaining millisecond precision.
#[must_use]
pub fn input(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let minutes = seconds / SECONDS_PER_MINUTE;
    let remainder = seconds % SECONDS_PER_MINUTE;
    let millis = duration.subsec_millis();
    if remainder == 0 && millis == 0 {
        minutes.to_string()
    } else if millis == 0 {
        format!("{minutes}:{remainder:02}")
    } else {
        format!("{minutes}:{remainder:02}.{millis:03}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: DurationFormatter = DurationFormatter::new(Language::English);
    const ZH: DurationFormatter = DurationFormatter::new(Language::SimplifiedChinese);

    #[test]
    fn parts_round_half_up_at_minute_and_hour_boundaries() {
        for (millis, expected) in [
            (0, DurationParts::Minutes(0)),
            (29_999, DurationParts::Minutes(0)),
            (30_000, DurationParts::Minutes(1)),
            (89_999, DurationParts::Minutes(1)),
            (90_000, DurationParts::Minutes(2)),
            (3_569_999, DurationParts::Minutes(59)),
            (3_570_000, DurationParts::Hours(1)),
            (3_599_000, DurationParts::Hours(1)),
            (
                3_660_000,
                DurationParts::HoursMinutes {
                    hours: 1,
                    minutes: 1,
                },
            ),
            (7_200_000, DurationParts::Hours(2)),
        ] {
            assert_eq!(
                DurationParts::from_duration(Duration::from_millis(millis)),
                expected,
                "{millis} ms"
            );
        }
        assert_eq!(
            DurationParts::from_duration(Duration::from_nanos(29_999_999_999)),
            DurationParts::Minutes(0)
        );
    }

    #[test]
    fn maximum_duration_rounds_without_overflow() {
        assert_eq!(
            DurationParts::from_duration(Duration::MAX),
            DurationParts::Hours(5_124_095_576_030_431)
        );
    }

    #[test]
    fn short_and_compact_labels_share_rounding_and_preserve_catalog_copy() {
        let _locale = crate::tests::LOCALE_TEST_LOCK.lock().expect("locale lock");
        for (seconds, english, chinese, compact) in [
            (0, "0m", "0 分", "0m"),
            (29, "0m", "0 分", "0m"),
            (30, "1m", "1 分", "1m"),
            (3_599, "1h", "1 小时", "1h"),
            (3_900, "1h 5m", "1 小时 5 分", "1h5m"),
            (12_300, "3h 25m", "3 小时 25 分", "3h25m"),
        ] {
            let duration = Duration::from_secs(seconds);
            assert_eq!(EN.short(duration), english);
            assert_eq!(ZH.short(duration), chinese);
            assert_eq!(EN.compact(duration), compact);
            assert_eq!(ZH.compact(duration), compact);
        }
        assert_eq!(EN.whole_minutes(60), "60m");
        assert_eq!(ZH.whole_minutes(60), "60 分");
        assert_eq!(EN.minute_count(60), "60 min");
        assert_eq!(ZH.minute_count(60), "60 分钟");
    }

    #[test]
    fn long_labels_preserve_seconds_milliseconds_and_zero_units() {
        let _locale = crate::tests::LOCALE_TEST_LOCK.lock().expect("locale lock");
        for (millis, english, chinese) in [
            (0, "0m", "0 分"),
            (75, "75 ms", "75 毫秒"),
            (1_000, "1 s", "1 秒"),
            (1_050, "1.05 s", "1.05 秒"),
            (1_500, "1.5 s", "1.5 秒"),
            (60_000, "1m", "1 分"),
            (65_001, "1 min 5.001 s", "1 分 5.001 秒"),
            (3_600_000, "1h", "1 小时"),
            (3_605_000, "1 h 0 min 5 s", "1 小时 0 分 5 秒"),
            (3_660_010, "1 h 1 min 0.01 s", "1 小时 1 分 0.01 秒"),
        ] {
            let duration = Duration::from_millis(millis);
            assert_eq!(EN.long(duration), english);
            assert_eq!(ZH.long(duration), chinese);
        }
    }

    #[test]
    fn notification_and_event_copy_keep_their_precision_and_units() {
        let _locale = crate::tests::LOCALE_TEST_LOCK.lock().expect("locale lock");
        for (millis, english, chinese) in [
            (0, "0 sec", "0 秒"),
            (59_999, "59 sec", "59 秒"),
            (60_000, "1 min 0 sec", "1 分 0 秒"),
            (135_000, "2 min 15 sec", "2 分 15 秒"),
            (3_600_000, "60 min 0 sec", "60 分 0 秒"),
        ] {
            let duration = Duration::from_millis(millis);
            assert_eq!(EN.notification(duration), english);
            assert_eq!(ZH.notification(duration), chinese);
        }
        assert_eq!(EN.event(Duration::from_millis(1_500)), "0m 1.5s");
        assert_eq!(ZH.event(Duration::from_millis(135_001)), "2 分 15.001 秒");
        assert_eq!(seconds_text(Duration::from_millis(3_600_050)), "3600.05");
    }

    #[test]
    fn editable_values_retain_all_milliseconds_and_zero_padding() {
        for (millis, text) in [
            (0, "0"),
            (75, "0:00.075"),
            (1_500, "0:01.500"),
            (60_000, "1"),
            (65_000, "1:05"),
            (90_001, "1:30.001"),
            (3_600_000, "60"),
            (u64::MAX, "307445734561825:51.615"),
        ] {
            assert_eq!(input(Duration::from_millis(millis)), text, "{millis} ms");
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn pseudo_locale_expands_duration_messages_and_fills_every_argument() {
        let _locale = crate::tests::LOCALE_TEST_LOCK.lock().expect("locale lock");
        let formatter = DurationFormatter::new(Language::PseudoEnglish);
        let duration = Duration::from_millis(3_665_025);
        for text in [
            formatter.short(duration),
            formatter.compact(duration),
            formatter.long(duration),
            formatter.notification(duration),
            formatter.event(duration),
            formatter.whole_minutes(61),
            formatter.minute_count(61),
        ] {
            assert!(text.starts_with('[') && text.ends_with(']'), "{text}");
            assert!(!text.contains("%{"), "{text}");
        }
    }
}
