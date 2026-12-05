//! Today, ranking and classification display text.

use quartz_i18n::LanguageExt as _;

use super::categories::CategoryFormat;
use super::{Arg, Formatter, Msg};
#[cfg(windows)]
use crate::model::RankingKind;
use crate::model::{
    CategoryName, ClassificationSource, Day, QueryProgress, RankLabel, Share, StateKind,
};
use std::time::Duration;

/// How much a classification description says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SourceText<'a> {
    /// The rule condition alone, such as `规则：code.exe`.
    #[cfg(any(test, feature = "preview"))]
    Short,
    /// The condition and the category it leads to, such as `规则：code.exe → 开发`.
    WithCategory(&'a CategoryName),
}

/// Localized labels for day data and query progress.
pub(crate) trait TodayFormat {
    /// Text for the nonempty hourly categories, retaining their measured durations.
    fn hourly_bar(&self, bar: &crate::model::HourlyBar, day: &Day) -> Option<String>;

    /// An hourly category label retains the complete measured duration.
    fn hourly_category(&self, hour: u32, category: &CategoryName, duration: Duration) -> String;

    fn rule_label(&self, label: &crate::model::live_details::RuleLabel) -> String;

    fn detail_source(&self, source: &crate::model::live_details::DetailSource) -> String;

    /// Whole percent such as `64%`.
    #[must_use]
    fn percent(&self, share: Share) -> String;

    /// Name of a non-foreground state.
    #[must_use]
    fn state_name(&self, kind: StateKind) -> String;

    /// Display label of a ranking row, using localized text for hidden documents and browser sentinels.
    #[must_use]
    fn rank_label(&self, label: &RankLabel) -> String;

    /// Label of a ranking tab.
    #[must_use]
    #[cfg(windows)]
    fn ranking_tab(&self, kind: RankingKind) -> String;

    /// Why a segment of `day` has its category.
    #[must_use]
    fn classification(
        &self,
        _day: &Day,
        source: &ClassificationSource,
        form: SourceText<'_>,
    ) -> String;

    /// Formats per-day query progress, clamping `done` so display never exceeds `total`.
    #[must_use]
    fn query_progress(&self, progress: QueryProgress) -> String;
}

impl TodayFormat for Formatter {
    fn hourly_bar(&self, bar: &crate::model::HourlyBar, day: &Day) -> Option<String> {
        let label = bar
            .visible_parts()
            .map(|part| {
                self.hourly_category(bar.hour, &day.category(part.category).name, part.total)
            })
            .collect::<Vec<_>>()
            .join("; ");
        (!label.is_empty()).then_some(label)
    }

    fn hourly_category(&self, hour: u32, category: &CategoryName, duration: Duration) -> String {
        format!(
            "{} · {}",
            self.hour_tick(hour),
            self.text_with(
                Msg::LegendItem,
                &[
                    Arg::Name.with(&self.category_name(category)),
                    Arg::Duration.with(&self.detail_duration(duration)),
                ]
            )
        )
    }

    fn rule_label(&self, label: &crate::model::live_details::RuleLabel) -> String {
        use crate::model::live_details::RuleLabel;
        match label {
            RuleLabel::Text(text) => text.clone(),
            RuleLabel::Key(key) => self
                .language()
                .translate(quartz_i18n::MessageKey::new(key))
                .into_owned(),
            RuleLabel::Identity(id) => id.as_str().to_owned(),
        }
    }

    fn detail_source(&self, source: &crate::model::live_details::DetailSource) -> String {
        use crate::model::live_details::DetailSource;
        match source {
            DetailSource::Rule(label) => self.text_with(
                Msg::DetailsRuleLine,
                &[Arg::Condition.with(&self.rule_label(label))],
            ),
            DetailSource::Manual => self.text(Msg::TooltipManual),
            DetailSource::Unclassified => self.text(Msg::DetailsUnclassified),
            DetailSource::Mixed => self.text(Msg::TooltipMixed),
        }
    }

    fn percent(&self, share: Share) -> String {
        self.text_with(
            Msg::Percent,
            &[Arg::Value.with(&share.percent().to_string())],
        )
    }

    fn state_name(&self, kind: StateKind) -> String {
        self.text(match kind {
            StateKind::Idle { .. } => Msg::StateIdle,
            StateKind::Locked => Msg::StateLocked,
            StateKind::Sleep => Msg::StateSleep,
            StateKind::CoreStopped => Msg::StateCoreStopped,
            StateKind::NoForeground => Msg::StateNoForeground,
            StateKind::Excluded => Msg::StateExcluded,
            StateKind::CollectionGap => Msg::StateGap,
        })
    }

    fn rank_label(&self, label: &RankLabel) -> String {
        match label {
            RankLabel::Visible(text) => text.clone(),
            RankLabel::HiddenDocument => self.text(Msg::RankingHiddenDocument),
            RankLabel::BrowserInternal => self.text(Msg::WebsitesInternal),
            RankLabel::LocalFile => self.text(Msg::WebsitesLocalFile),
        }
    }

    #[cfg(windows)]
    fn ranking_tab(&self, kind: RankingKind) -> String {
        self.text(match kind {
            RankingKind::Apps => Msg::RankingApps,
            RankingKind::Domains => Msg::RankingDomains,
            RankingKind::Documents => Msg::RankingDocuments,
            #[cfg(any(test, feature = "preview"))]
            RankingKind::Mixed => crate::format::preview::Msg::RankingMixed.into(),
        })
    }

    fn classification(
        &self,
        _day: &Day,
        source: &ClassificationSource,
        form: SourceText<'_>,
    ) -> String {
        match source {
            ClassificationSource::ProtocolRule(rule) => match form {
                #[cfg(any(test, feature = "preview"))]
                SourceText::Short => {
                    self.text_with(Msg::DetailsRuleLine, &[Arg::Condition.with(rule.as_str())])
                }
                SourceText::WithCategory(category) => self.text_with(
                    Msg::TooltipRule,
                    &[
                        Arg::Condition.with(rule.as_str()),
                        Arg::Category.with(&self.category_name(category)),
                    ],
                ),
            },
            ClassificationSource::Mixed => self.text(Msg::TooltipMixed),
            #[cfg(any(test, feature = "preview"))]
            ClassificationSource::Rule { rule, .. } => {
                let condition = _day.rule(*rule).condition.value.as_str();
                match form {
                    #[cfg(any(test, feature = "preview"))]
                    SourceText::Short => {
                        self.text_with(Msg::DetailsRuleLine, &[Arg::Condition.with(condition)])
                    }
                    SourceText::WithCategory(category) => self.text_with(
                        Msg::TooltipRule,
                        &[
                            Arg::Condition.with(condition),
                            Arg::Category.with(&self.category_name(category)),
                        ],
                    ),
                }
            }
            ClassificationSource::Manual => self.text(Msg::TooltipManual),
            ClassificationSource::Unmatched => self.text(Msg::TooltipUnmatched),
        }
    }

    fn query_progress(&self, progress: QueryProgress) -> String {
        let done = progress.clamped_done().to_string();
        let total = progress.total.to_string();
        self.text_with(
            Msg::QueryProgressDays,
            &[Arg::Done.with(&done), Arg::Total.with(&total)],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AwayLabel, BuiltinCategory, TimeOfDay};
    use quartz_i18n::Language;

    const ZH: Formatter = Formatter::new(Language::SimplifiedChinese);
    const EN: Formatter = Formatter::new(Language::English);

    #[test]
    fn protocol_rule_tooltip_includes_the_category_in_each_language() {
        let day = crate::model::fixture::day(vec![], vec![]);
        let rule = ClassificationSource::ProtocolRule("builtin/editor@1".parse().expect("rule"));
        let work = CategoryName::Builtin(BuiltinCategory::Development);
        for formatter in [ZH, EN, Formatter::new(Language::PseudoEnglish)] {
            let tooltip = formatter.classification(&day, &rule, SourceText::WithCategory(&work));
            assert_eq!(
                tooltip,
                formatter.text_with(
                    Msg::TooltipRule,
                    &[
                        Arg::Condition.with("builtin/editor@1"),
                        Arg::Category.with(&formatter.category_name(&work)),
                    ]
                )
            );
        }
    }

    #[test]
    fn classification_text_names_the_rule_value_or_the_source() {
        use crate::model::{
            CategoryName,
            fixture::{EDITOR_RULE, day},
        };
        let day = day(vec![], vec![]);
        let rule = ClassificationSource::Rule {
            rule: EDITOR_RULE,
            actual: "editor.exe".to_owned(),
        };
        let work = CategoryName::Builtin(BuiltinCategory::Development);
        assert_eq!(
            EN.classification(&day, &rule, SourceText::Short),
            "Rule: editor.exe"
        );
        assert_eq!(
            EN.classification(&day, &rule, SourceText::WithCategory(&work)),
            "Rule: editor.exe → Development"
        );
        assert_eq!(
            EN.classification(&day, &ClassificationSource::Manual, SourceText::Short),
            "Manual label"
        );
        assert_eq!(
            EN.classification(&day, &ClassificationSource::Unmatched, SourceText::Short),
            "No rule matched"
        );
    }

    #[test]
    fn every_state_has_a_name() {
        let kinds = [
            StateKind::Idle {
                preceding: None,
                away: AwayLabel::Settled,
            },
            StateKind::Locked,
            StateKind::Sleep,
            StateKind::CoreStopped,
            StateKind::NoForeground,
            StateKind::Excluded,
            StateKind::CollectionGap,
        ];
        let names: std::collections::BTreeSet<String> =
            kinds.into_iter().map(|kind| EN.state_name(kind)).collect();
        assert_eq!(names.len(), kinds.len());
    }

    #[test]
    fn query_progress_formats_both_languages_and_clamps_done_to_total() {
        assert_eq!(
            ZH.query_progress(QueryProgress {
                done: 120,
                total: 365,
            }),
            "正在计算 120/365 天"
        );
        assert_eq!(
            EN.query_progress(QueryProgress {
                done: 120,
                total: 365,
            }),
            "Calculating day 120 of 365"
        );
        assert_eq!(
            ZH.query_progress(QueryProgress {
                done: 400,
                total: 365,
            }),
            "正在计算 365/365 天"
        );
        assert_eq!(
            EN.query_progress(QueryProgress {
                done: 400,
                total: 365,
            }),
            "Calculating day 365 of 365"
        );
    }

    #[test]
    fn percent_clock_and_date() {
        let share = Share::of(Duration::from_secs(64 * 60), Duration::from_secs(100 * 60));
        assert_eq!(ZH.percent(share), "64%");
        assert_eq!(TimeOfDay::hm(9, 5).to_string(), "09:05");
        let date = jiff::civil::date(2026, 11, 16);
        assert_eq!(ZH.date(date), "11月16日 周一");
        assert_eq!(EN.date(date), "Mon, Nov 16");
    }
}
