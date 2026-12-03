//! Cached tray aggregates and localized presentation without database access.

use std::time::Duration;

use crate::tray_tooltip::TOOLTIP_TEXT_UNITS;
pub use quartz_domain::time::MINUTE_MS;
use quartz_i18n::{Language, MessageArgument, MessageKey, duration::DurationFormatter};
use quartz_protocol::{
    BuiltinCategory,
    query::{ApplicationRank, CategoryDuration, CategoryRef, DayMetrics, QueryDayResponse},
    state::ForegroundState,
};

/// 07 §1.3 keeps the four leading categories in the compact menu.
const TOP_CATEGORY_COUNT: usize = 4;
const PERCENT: f64 = 100.0;

#[derive(Debug, Clone, PartialEq)]
pub struct TraySummary {
    pub metrics: DayMetrics,
    pub categories: Vec<CategoryDuration>,
    pub recent: Option<ApplicationRank>,
}
impl TraySummary {
    pub(crate) fn from_day(day: QueryDayResponse) -> Self {
        let mut categories: Vec<CategoryDuration> = Vec::new();
        for hour in day.hours {
            for entry in hour.categories {
                if let Some(existing) = categories
                    .iter_mut()
                    .find(|row| row.category == entry.category)
                {
                    existing.duration_ms += entry.duration_ms;
                } else {
                    categories.push(entry);
                }
            }
        }
        categories.retain(|row| row.duration_ms > 0);
        // Stable ordering preserves the query's category ordering when durations tie.
        categories.sort_by_key(|row| std::cmp::Reverse(row.duration_ms));
        Self {
            metrics: day.metrics,
            categories,
            recent: None,
        }
    }
    pub fn today_text(&self, language: Language) -> String {
        self.summary_text("tray.today", language)
    }
    pub fn summary_text(&self, key: &str, language: Language) -> String {
        MessageKey::new(key).format(
            language,
            &[
                MessageArgument::new(
                    "duration",
                    &DurationFormatter::new(language).compact(Duration::from_millis(
                        u64::try_from(self.metrics.active_ms).unwrap_or(0),
                    )),
                ),
                MessageArgument::new(
                    "focus",
                    &format!("{:.0}", self.metrics.focus_ratio * PERCENT),
                ),
                MessageArgument::new(
                    "distraction",
                    &format!("{:.0}", self.metrics.distract_ratio * PERCENT),
                ),
            ],
        )
    }
    pub fn categories_text(&self, language: Language) -> String {
        if self.categories.is_empty() {
            return MessageKey::new("tray.no_activity")
                .in_language(language)
                .into_owned();
        }
        self.categories
            .iter()
            .take(TOP_CATEGORY_COUNT)
            .map(|row| {
                MessageKey::new("today.legend_item").format(
                    language,
                    &[
                        MessageArgument::new("name", &TrayText::category(&row.category, language)),
                        MessageArgument::new(
                            "duration",
                            &DurationFormatter::new(language).compact(Duration::from_millis(
                                u64::try_from(row.duration_ms).unwrap_or(0),
                            )),
                        ),
                    ],
                )
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }
    pub fn status_tooltip(
        &self,
        state: crate::tray_tooltip::TrayTooltip,
        selfreg: Option<&str>,
        language: Language,
    ) -> Option<String> {
        use crate::tray_tooltip::TrayTooltip;
        if matches!(state, TrayTooltip::Paused { .. }) {
            return Some(TrayText::truncate(&format!(
                "Quartz · {}\n{}",
                state.hover_text(language),
                self.summary_text("tray.today_duration", language)
            )));
        }
        selfreg.filter(|_| state == TrayTooltip::Ready).map(|line| {
            TrayText::truncate(&format!(
                "{}\n{line}",
                self.summary_text("tray.summary_focus", language)
            ))
        })
    }
    pub fn tooltip(
        &self,
        foreground: Option<&ForegroundState>,
        now_ms: i64,
        language: Language,
    ) -> String {
        let mut text = self.summary_text("tray.summary", language);
        if let Some(view) = foreground
            && let Some(app) = &view.app
        {
            let identity = match app {
                quartz_protocol::state::AppIdentity::Exe(value) => {
                    let name = value
                        .rsplit(['\\', '/'])
                        .next()
                        .expect("path has a final component");
                    name.strip_suffix(".exe").unwrap_or(name)
                }
                quartz_protocol::state::AppIdentity::Aumid(value)
                | quartz_protocol::state::AppIdentity::Unresolved(value) => value,
            };
            let current = match &view.title {
                Some(title) => {
                    format!("{} · {}", TrayText::plain(identity), TrayText::plain(title))
                }
                None => TrayText::plain(identity),
            };
            let line = MessageKey::new("tray.current").format(
                language,
                &[
                    MessageArgument::new("current", &current),
                    MessageArgument::new(
                        "minutes",
                        &(now_ms.saturating_sub(view.interval_start_utc_ms).max(0) / MINUTE_MS)
                            .to_string(),
                    ),
                ],
            );
            text.push('\n');
            text.push_str(&line);
        }
        TrayText::truncate(&text)
    }
}

#[derive(Debug)]
pub struct TrayText;
impl TrayText {
    fn category(category: &CategoryRef, language: Language) -> String {
        let key = match category {
            CategoryRef::Unclassified => "category.builtin.uncategorized",
            CategoryRef::Classified { category } => {
                if let Some(name) = &category.name {
                    return Self::menu_value(name);
                }
                match category.builtin_key {
                    Some(BuiltinCategory::Development) => "category.builtin.development",
                    Some(BuiltinCategory::Learning) => "category.builtin.learning",
                    Some(BuiltinCategory::Communication) => "category.builtin.communication",
                    Some(BuiltinCategory::Entertainment) => "category.builtin.entertainment",
                    Some(BuiltinCategory::System) => "category.builtin.system",
                    None => "category.builtin.uncategorized",
                }
            }
        };
        MessageKey::new(key).in_language(language).into_owned()
    }
    fn plain(value: &str) -> String {
        value
            .chars()
            .filter(|character| !character.is_control())
            .collect()
    }
    fn menu_value(value: &str) -> String {
        Self::plain(value).replace('&', "&&")
    }
    pub fn truncate(value: &str) -> String {
        if value.encode_utf16().count() <= TOOLTIP_TEXT_UNITS {
            return value.to_owned();
        }
        let mut text = String::new();
        let mut units = 0;
        for character in value.chars() {
            if units + character.len_utf16() >= TOOLTIP_TEXT_UNITS {
                break;
            }
            units += character.len_utf16();
            text.push(character);
        }
        text.push('…');
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn summary() -> TraySummary {
        TraySummary {
            metrics: DayMetrics {
                active_ms: (5 * 60 + 12) * MINUTE_MS,
                focus_ratio: 0.62,
                distract_ratio: 0.18,
                unclassified_ms: 0,
                longest_focus_ms: 0,
                switches_per_hour: 0.0,
            },
            categories: Vec::new(),
            recent: None,
        }
    }
    #[test]
    fn active_and_paused_tooltips_use_two_lines_with_today_summary() {
        use crate::tray_tooltip::{TrayTooltip, TrayTooltipText};
        for language in [Language::English, Language::SimplifiedChinese] {
            let summary = summary();
            let active = summary
                .status_tooltip(
                    TrayTooltip::Ready,
                    Some("深度工作 #12 专注中 · 剩 23 分钟"),
                    language,
                )
                .expect("active tooltip");
            assert_eq!(active.matches('\n').count(), 1);
            assert!(active.starts_with("Quartz · "));
            assert!(active.contains("5h12m") && active.contains("62%"));
            assert!(!active.contains("18%"));
            assert!(active.ends_with("深度工作 #12 专注中 · 剩 23 分钟"));
            TrayTooltipText::try_from(active.as_str()).expect("active tooltip fits");
            let paused = summary
                .status_tooltip(
                    TrayTooltip::Paused {
                        until_utc_ms: 0,
                        hour_cycle: Some(quartz_protocol::state::HourCycle::H24),
                    },
                    Some("must not replace resume time"),
                    language,
                )
                .expect("paused tooltip");
            assert_eq!(paused.matches('\n').count(), 1);
            assert!(paused.ends_with(&summary.summary_text("tray.today_duration", language)));
            assert!(!paused.contains("must not replace"));
            TrayTooltipText::try_from(paused.as_str()).expect("paused tooltip fits");
        }
    }
    #[test]
    fn placeholder_like_user_text_is_preserved_in_tooltips_and_menus() {
        let mut summary = summary();
        let foreground = ForegroundState {
            app: Some(quartz_protocol::state::AppIdentity::Unresolved(
                "Editor".into(),
            )),
            title: Some("literal %{minutes}".into()),
            interval_start_utc_ms: 0,
        };
        summary.categories.push(CategoryDuration {
            category: CategoryRef::Classified {
                category: quartz_protocol::query::Category {
                    id: quartz_protocol::query::CategoryId(1),
                    uuid: quartz_protocol::query::CategoryUuid(
                        "00000000-0000-0000-0000-000000000001".into(),
                    ),
                    builtin_key: None,
                    name: Some("literal %{duration}".into()),
                    color: "neutral".parse().expect("valid category color"),
                    tendency: quartz_protocol::CategoryTendency::Neutral,
                }
                .into(),
            },
            duration_ms: MINUTE_MS,
        });
        for language in [Language::English, Language::SimplifiedChinese] {
            assert!(
                summary
                    .tooltip(Some(&foreground), MINUTE_MS, language)
                    .contains("literal %{minutes}")
            );
            assert!(
                summary
                    .categories_text(language)
                    .contains("literal %{duration}")
            );
        }
    }
    #[test]
    fn tooltip_localizes_summary_foreground_elapsed_and_hidden_fields() {
        let summary = summary();
        let mut foreground = ForegroundState {
            app: Some(quartz_protocol::state::AppIdentity::Exe(
                "C:\\Code.exe".into(),
            )),
            title: Some("quartz".into()),
            interval_start_utc_ms: 0,
        };
        for language in [Language::English, Language::SimplifiedChinese] {
            let text = summary.tooltip(Some(&foreground), 23 * MINUTE_MS, language);
            let expected = match language {
                Language::English => {
                    "Quartz · Today 5h12m · Focus 62% · Distraction 18%\nCurrent: Code · quartz · 23 min"
                }
                Language::SimplifiedChinese => {
                    "Quartz · 今天 5h12m · 专注 62% · 分心 18%\n当前：Code · quartz · 已 23 分钟"
                }
                #[cfg(debug_assertions)]
                Language::PseudoEnglish => unreachable!("production catalogs"),
            };
            assert_eq!(text, expected);
            crate::tray_tooltip::TrayTooltipText::try_from(text.as_str())
                .expect("fits shell buffer");
        }
        foreground.title = None;
        let hidden = summary.tooltip(Some(&foreground), MINUTE_MS, Language::English);
        assert!(hidden.contains("Code"));
        assert!(!hidden.contains("quartz"));
        foreground.app = None;
        foreground.title = Some("must remain hidden".into());
        assert_eq!(
            summary.tooltip(Some(&foreground), MINUTE_MS, Language::English),
            summary.tooltip(None, MINUTE_MS, Language::English)
        );
    }
    #[test]
    fn long_tooltips_truncate_at_complete_utf16_characters_in_both_languages() {
        let foreground = ForegroundState {
            app: Some(quartz_protocol::state::AppIdentity::Unresolved(
                "Editor".into(),
            )),
            title: Some(format!("\0\n{}", "😀中文".repeat(100))),
            interval_start_utc_ms: 0,
        };
        for language in [Language::English, Language::SimplifiedChinese] {
            let text = summary().tooltip(Some(&foreground), 0, language);
            assert!(text.ends_with('…'));
            assert!(text.encode_utf16().count() <= TOOLTIP_TEXT_UNITS);
            assert_eq!(text.matches('\n').count(), 1);
            assert!(!text.contains('\0'));
            crate::tray_tooltip::TrayTooltipText::try_from(text.as_str())
                .expect("truncated tooltip fits");
        }
        assert_eq!(
            TrayText::truncate(&"a".repeat(TOOLTIP_TEXT_UNITS)),
            "a".repeat(TOOLTIP_TEXT_UNITS)
        );
        assert_eq!(
            TrayText::truncate(&"a".repeat(TOOLTIP_TEXT_UNITS + 1)),
            format!("{}…", "a".repeat(TOOLTIP_TEXT_UNITS - 1))
        );
    }
    #[test]
    fn tray_durations_round_half_up_for_summaries_and_categories() {
        for language in [Language::English, Language::SimplifiedChinese] {
            for (milliseconds, expected) in [
                (-1, "0m"),
                (29_999, "0m"),
                (30_000, "1m"),
                (59 * MINUTE_MS + 29_999, "59m"),
                (59 * MINUTE_MS + 30_000, "1h"),
                (59 * MINUTE_MS + 59_000, "1h"),
                (65 * MINUTE_MS, "1h5m"),
            ] {
                let mut summary = summary();
                summary.metrics.active_ms = milliseconds;
                summary.categories = vec![CategoryDuration {
                    category: CategoryRef::Unclassified,
                    duration_ms: milliseconds,
                }];
                assert_eq!(
                    summary.summary_text("tray.today_duration", language),
                    MessageKey::new("tray.today_duration")
                        .format(language, &[MessageArgument::new("duration", expected)]),
                    "{milliseconds} ms in {language}"
                );
                assert!(summary.categories_text(language).ends_with(expected));
                crate::tray_tooltip::TrayTooltipText::try_from(
                    summary.tooltip(None, 0, language).as_str(),
                )
                .expect("rounded tooltip fits shell buffer");
            }
        }
    }

    #[test]
    fn maximum_formatted_tooltips_fit_shell_buffer_in_every_language() {
        use quartz_domain::capture::limits;
        let mut maximum = summary();
        maximum.metrics.active_ms = i64::MAX;
        maximum.metrics.focus_ratio = 1.0;
        maximum.metrics.distract_ratio = 1.0;
        let maximum_minutes = i64::MAX / MINUTE_MS;
        for &language in Language::ALL {
            let duration = DurationFormatter::new(language).compact(Duration::from_millis(
                u64::try_from(i64::MAX).expect("positive duration"),
            ));
            assert!(duration.contains(&(maximum_minutes / 60).to_string()));
            let summary = maximum.tooltip(None, i64::MAX, language);
            assert!(summary.contains(&duration));
            assert_eq!(summary.matches("100%").count(), 2);
            crate::tray_tooltip::TrayTooltipText::try_from(summary.as_str())
                .expect("maximum summary fits");
            let short = ForegroundState {
                app: Some(quartz_protocol::state::AppIdentity::Unresolved(
                    "App".into(),
                )),
                title: None,
                interval_start_utc_ms: i64::MIN,
            };
            let elapsed = maximum.tooltip(Some(&short), i64::MAX, language);
            let current = MessageKey::new("tray.current")
                .in_language(language)
                .replace("%{current}", "App")
                .replace("%{minutes}", &maximum_minutes.to_string());
            assert!(
                current.contains(&maximum_minutes.to_string()),
                "maximum elapsed minutes for {language}"
            );
            let unbounded = format!("{summary}\n{current}");
            if unbounded.encode_utf16().count() <= TOOLTIP_TEXT_UNITS {
                assert_eq!(elapsed, unbounded);
            } else {
                assert!(elapsed.ends_with('…'));
                assert!(unbounded.starts_with(elapsed.trim_end_matches('…')));
            }
            crate::tray_tooltip::TrayTooltipText::try_from(elapsed.as_str())
                .expect("maximum elapsed time fits");
            for character in ['界', '😀'] {
                let content = character
                    .to_string()
                    .repeat(limits::TITLE_UTF16_UNITS / character.len_utf16());
                assert_eq!(content.encode_utf16().count(), limits::TITLE_UTF16_UNITS);
                let foreground = ForegroundState {
                    app: Some(quartz_protocol::state::AppIdentity::Unresolved(
                        content.clone(),
                    )),
                    title: Some(content),
                    interval_start_utc_ms: i64::MIN,
                };
                let text = maximum.tooltip(Some(&foreground), i64::MAX, language);
                assert!(text.ends_with('…'), "long formatted content for {language}");
                let units = text.encode_utf16().count();
                assert!(
                    (TOOLTIP_TEXT_UNITS - char::MAX.len_utf16()..=TOOLTIP_TEXT_UNITS)
                        .contains(&units)
                );
                crate::tray_tooltip::TrayTooltipText::try_from(text.as_str())
                    .expect("formatted tooltip fits");
            }
        }
    }
}
