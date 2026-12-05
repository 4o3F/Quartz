//! Generic locale-aware text, duration and date formatting.

use super::message::{Arg, ArgValue, Msg};
use jiff::civil::{Date, Weekday};
use quartz_i18n::{Language, LanguageExt as _, duration::DurationFormatter};
use std::time::Duration;

/// Looks up translations and formats values for one interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Formatter {
    language: Language,
}

impl Formatter {
    /// Raw intervals retain seconds and milliseconds instead of rounding short facts to minutes.
    pub(crate) fn detail_duration(self, duration: Duration) -> String {
        DurationFormatter::new(self.language).long(duration)
    }

    pub(crate) fn language(self) -> Language {
        self.language
    }

    /// Formats in `language`.
    #[must_use]
    pub(crate) const fn new(language: Language) -> Self {
        Self { language }
    }

    /// A message without placeholders.
    #[must_use]
    pub(crate) fn text(self, msg: Msg) -> String {
        self.language.translate(msg.key()).into_owned()
    }

    /// A message with its placeholders filled in one pass, so placeholder-like text inside a
    /// value is never substituted again.
    #[must_use]
    pub(crate) fn text_with(self, msg: Msg, values: &[ArgValue<'_>]) -> String {
        debug_assert!(
            values.len() == msg.args().len()
                && values.iter().all(|entry| msg.args().contains(&entry.arg)),
            "{msg:?} takes {:?}",
            msg.args()
        );
        fill_placeholders(&self.text(msg), values)
    }

    /// Short duration such as `3 小时 25 分` or `3h 25m`.
    #[must_use]
    pub(crate) fn duration(self, duration: Duration) -> String {
        DurationFormatter::new(self.language).short(duration)
    }

    /// A count of minutes such as `60 分`, without converting to hours.
    #[must_use]
    pub(crate) fn whole_minutes(self, minutes: u64) -> String {
        DurationFormatter::new(self.language).whole_minutes(minutes)
    }

    /// The hour number on the compact chart axis; the axis omits minutes and the day period.
    pub(crate) fn hour_tick(self, hour: u32) -> String {
        hour.to_string()
    }

    /// Weekday name.
    #[must_use]
    pub(crate) fn weekday(self, weekday: Weekday) -> String {
        self.text(match weekday {
            Weekday::Monday => Msg::WeekdayMonday,
            Weekday::Tuesday => Msg::WeekdayTuesday,
            Weekday::Wednesday => Msg::WeekdayWednesday,
            Weekday::Thursday => Msg::WeekdayThursday,
            Weekday::Friday => Msg::WeekdayFriday,
            Weekday::Saturday => Msg::WeekdaySaturday,
            Weekday::Sunday => Msg::WeekdaySunday,
        })
    }

    /// Month and day without weekday, such as `11月16日` or `Nov 16`.
    #[must_use]
    pub(crate) fn month_day(self, date: Date) -> String {
        let month = Msg::month(date.month()).expect("a civil Date always has a month in 1..=12");
        self.text_with(
            Msg::DateMonthDay,
            &[
                Arg::Month.with(&self.text(month)),
                Arg::Day.with(&date.day().to_string()),
            ],
        )
    }

    /// Inclusive date range of a week, such as `11月16日 – 11月22日` or `Nov 16 – Nov 22`.
    #[must_use]
    pub(crate) fn week_range(self, start: Date, end_inclusive: Date) -> String {
        self.text_with(
            Msg::WeekRange,
            &[
                Arg::Start.with(&self.month_day(start)),
                Arg::End.with(&self.month_day(end_inclusive)),
            ],
        )
    }

    /// Month and day with weekday, such as `11月16日 周一` or `Mon, Nov 16`.
    #[must_use]
    pub(crate) fn date(self, date: Date) -> String {
        let month = Msg::month(date.month()).expect("a civil Date always has a month in 1..=12");
        self.text_with(
            Msg::MonthDayWeekday,
            &[
                Arg::Month.with(&self.text(month)),
                Arg::Day.with(&date.day().to_string()),
                Arg::Weekday.with(&self.weekday(date.weekday())),
            ],
        )
    }
}

/// Replaces every `%{name}` whose name appears in `values`; other text, including placeholders
/// without a value, is copied unchanged.
fn fill_placeholders(template: &str, values: &[ArgValue<'_>]) -> String {
    let mut text = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, inner)) = rest.split_once("%{") {
        text.push_str(before);
        let filled = inner.split_once('}').and_then(|(name, after)| {
            values
                .iter()
                .find(|entry| entry.arg.name() == name)
                .map(|entry| (entry.value, after))
        });
        match filled {
            Some((value, after)) => {
                text.push_str(value);
                rest = after;
            }
            None => {
                text.push_str("%{");
                rest = inner;
            }
        }
    }
    text.push_str(rest);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZH: Formatter = Formatter::new(Language::SimplifiedChinese);
    const EN: Formatter = Formatter::new(Language::English);

    fn minutes(total: u64) -> Duration {
        Duration::from_secs(total * 60)
    }

    #[test]
    fn detail_durations_preserve_subminute_elapsed_time() {
        assert_eq!(ZH.detail_duration(Duration::from_millis(75)), "75 毫秒");
        assert_eq!(EN.detail_duration(Duration::from_millis(75)), "75 ms");
        assert_eq!(ZH.detail_duration(Duration::from_millis(1500)), "1.5 秒");
        assert_eq!(EN.detail_duration(Duration::from_secs(65)), "1 min 5 s");
        assert_eq!(
            ZH.detail_duration(Duration::from_secs(3605)),
            "1 小时 0 分 5 秒"
        );
        assert_eq!(ZH.detail_duration(Duration::from_secs(60)), "1 分");
    }

    #[test]
    fn durations_follow_each_language() {
        assert_eq!(ZH.duration(minutes(205)), "3 小时 25 分");
        assert_eq!(EN.duration(minutes(205)), "3h 25m");
        assert_eq!(ZH.duration(minutes(180)), "3 小时");
        assert_eq!(EN.duration(minutes(15)), "15m");
        assert_eq!(ZH.duration(Duration::from_secs(29)), "0 分");
        assert_eq!(ZH.duration(Duration::from_secs(89)), "1 分");
        assert_eq!(ZH.whole_minutes(60), "60 分");
    }

    #[test]
    fn placeholder_text_inside_a_value_is_not_substituted_again() {
        let label = EN.text_with(
            Msg::LegendItem,
            &[
                Arg::Name.with("%{duration} %{name}"),
                Arg::Duration.with("5m"),
            ],
        );
        assert_eq!(label, "%{duration} %{name} 5m");
    }

    #[test]
    fn unknown_and_unclosed_placeholders_are_copied() {
        assert_eq!(
            fill_placeholders("a %{x} %{y", &[Arg::Name.with("1")]),
            "a %{x} %{y"
        );
        assert_eq!(
            fill_placeholders("%{name}%{name}", &[Arg::Name.with("1")]),
            "11"
        );
    }
}
