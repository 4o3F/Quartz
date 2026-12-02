//! Formats durations, percentages, dates and model values as text in one interface language.

use std::time::Duration;

use jiff::civil::{Date, Weekday};
use quartz_i18n::Language;

use super::message::{Arg, ArgValue, Msg};
#[cfg(windows)]
use crate::model::RankingKind;
use crate::model::{
    BuiltinCategory, CategoryCatalog, CategoryName, ClassificationSource, ConditionItem,
    ConditionPolarity, Day, DiagnosticCodeKind, EntryConditionSummary, MINUTES_PER_HOUR,
    PrivacyEffectSummary, QueryProgress, RankLabel, ResolvedCategory, RuleCondition,
    RuleEntryLabel, SECONDS_PER_MINUTE, Share, StateKind, Tendency, UnclassifiedEntityLabel,
};

/// Looks up translations and formats values for one interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Formatter {
    language: Language,
}

/// A duration rounded to whole minutes and split for rendering numbers and units in different
/// type sizes; zero parts are left out unless the whole duration is zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum DurationParts {
    Minutes(u64),
    Hours(u64),
    HoursMinutes { hours: u64, minutes: u64 },
}

impl DurationParts {
    /// Splits `duration`, rounded to the nearest minute.
    #[must_use]
    pub(crate) fn from_duration(duration: Duration) -> Self {
        let seconds_per_minute = u64::from(SECONDS_PER_MINUTE);
        let minutes_per_hour = u64::from(MINUTES_PER_HOUR);
        let total = (duration.as_secs() + seconds_per_minute / 2) / seconds_per_minute;
        match (total / minutes_per_hour, total % minutes_per_hour) {
            (0, minutes) => Self::Minutes(minutes),
            (hours, 0) => Self::Hours(hours),
            (hours, minutes) => Self::HoursMinutes { hours, minutes },
        }
    }
}

/// How much a classification description says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SourceText<'a> {
    /// The rule condition alone, such as `规则：code.exe`.
    Short,
    /// The condition and the category it leads to, such as `规则：code.exe → 开发`.
    WithCategory(&'a CategoryName),
}

impl Formatter {
    /// Text for the nonempty hourly categories, retaining their measured durations.
    pub(crate) fn hourly_bar(self, bar: &crate::model::HourlyBar, day: &Day) -> Option<String> {
        let label = bar
            .visible_parts()
            .map(|part| {
                self.hourly_category(bar.hour, &day.category(part.category).name, part.total)
            })
            .collect::<Vec<_>>()
            .join("; ");
        (!label.is_empty()).then_some(label)
    }
    /// An hourly category label retains the complete measured duration.
    pub(crate) fn hourly_category(
        self,
        hour: u32,
        category: &CategoryName,
        duration: Duration,
    ) -> String {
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
    /// Returns the incident sentence when all its facts are available.
    pub(crate) fn focus_event_summary(
        self,
        name: &str,
        summary: &quartz_protocol::FocusEventSummary,
    ) -> Option<String> {
        use quartz_protocol::FocusEventTrigger;
        let minute = summary.task_elapsed_minute?;
        let observed = summary.observed_ms?;
        let grace = summary.grace_ms?;
        if observed <= grace {
            return None;
        }
        let (message, value) = match summary.trigger.as_ref()? {
            FocusEventTrigger::Domain { host } => (Msg::FocusEventDomain, host),
            FocusEventTrigger::Application { name } => (Msg::FocusEventApplication, name),
            FocusEventTrigger::Title { title } => (Msg::FocusEventTitle, title),
            FocusEventTrigger::External { name } => (Msg::FocusEventExternal, name),
        };
        if value.is_empty() {
            return None;
        }
        let seconds = |ms: u64| {
            if ms.is_multiple_of(1000) {
                (ms / 1000).to_string()
            } else {
                format!("{}.{:03}", ms / 1000, ms % 1000)
                    .trim_end_matches('0')
                    .to_owned()
            }
        };
        let duration = self.text_with(
            Msg::FocusEventDuration,
            &[
                Arg::Minutes.with(&(observed / 60_000).to_string()),
                Arg::Value.with(&seconds(observed % 60_000)),
            ],
        );
        Some(self.text_with(
            message,
            &[
                Arg::Name.with(name),
                Arg::Minutes.with(&minute.to_string()),
                Arg::Value.with(value),
                Arg::Duration.with(&duration),
                Arg::Count.with(&seconds(grace)),
            ],
        ))
    }

    /// Raw intervals retain seconds and milliseconds instead of rounding short facts to minutes.
    pub(crate) fn detail_duration(self, duration: Duration) -> String {
        let seconds_per_minute = u64::from(crate::model::SECONDS_PER_MINUTE);
        let seconds = duration.as_secs();
        let millis = duration.subsec_millis();
        if seconds == 0 && millis > 0 {
            return self.text_with(
                Msg::DetailsDurationMillis,
                &[Arg::Value.with(&duration.as_millis().to_string())],
            );
        }
        if millis == 0 && seconds.is_multiple_of(seconds_per_minute) {
            return self.duration(duration);
        }
        let remainder = seconds % seconds_per_minute;
        let second_text = if millis == 0 {
            remainder.to_string()
        } else {
            format!("{remainder}.{millis:03}")
                .trim_end_matches('0')
                .to_owned()
        };
        let hours = seconds / Duration::from_hours(1).as_secs();
        let minutes = (seconds / seconds_per_minute) % u64::from(crate::model::MINUTES_PER_HOUR);
        if hours > 0 {
            self.text_with(
                Msg::DetailsDurationHoursMinutesSeconds,
                &[
                    Arg::Hours.with(&hours.to_string()),
                    Arg::Minutes.with(&minutes.to_string()),
                    Arg::Value.with(&second_text),
                ],
            )
        } else if minutes > 0 {
            self.text_with(
                Msg::DetailsDurationMinutesSeconds,
                &[
                    Arg::Minutes.with(&minutes.to_string()),
                    Arg::Value.with(&second_text),
                ],
            )
        } else {
            self.text_with(
                Msg::DetailsDurationSeconds,
                &[Arg::Value.with(&second_text)],
            )
        }
    }
    pub(crate) fn rule_label(self, label: &crate::model::live_details::RuleLabel) -> String {
        use crate::model::live_details::RuleLabel;
        match label {
            RuleLabel::Text(text) => text.clone(),
            RuleLabel::Key(key) => self
                .language
                .translate(quartz_i18n::MessageKey::new(key))
                .into_owned(),
            RuleLabel::Identity(id) => id.as_str().to_owned(),
        }
    }
    pub(crate) fn detail_source(self, source: &crate::model::live_details::DetailSource) -> String {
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
}
impl Formatter {
    #[cfg(windows)]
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
        match DurationParts::from_duration(duration) {
            DurationParts::HoursMinutes { hours, minutes } => self.text_with(
                Msg::DurationHoursMinutes,
                &[
                    Arg::Hours.with(&hours.to_string()),
                    Arg::Minutes.with(&minutes.to_string()),
                ],
            ),
            DurationParts::Hours(hours) => {
                self.text_with(Msg::DurationHours, &[Arg::Hours.with(&hours.to_string())])
            }
            DurationParts::Minutes(minutes) => self.whole_minutes(minutes),
        }
    }

    /// A count of minutes such as `60 分`, without converting to hours.
    #[must_use]
    pub(crate) fn whole_minutes(self, minutes: u64) -> String {
        self.text_with(
            Msg::DurationMinutes,
            &[Arg::Minutes.with(&minutes.to_string())],
        )
    }

    /// Whole percent such as `64%`.
    #[must_use]
    pub(crate) fn percent(self, share: Share) -> String {
        self.text_with(
            Msg::Percent,
            &[Arg::Value.with(&share.percent().to_string())],
        )
    }

    /// Display name of a category; user names are shown as typed.
    #[must_use]
    pub(crate) fn category_name(self, name: &CategoryName) -> String {
        let msg = match name {
            CategoryName::Custom(text) => return text.clone(),
            CategoryName::Builtin(BuiltinCategory::Development) => Msg::CategoryDevelopment,
            CategoryName::Builtin(BuiltinCategory::Learning) => Msg::CategoryLearning,
            CategoryName::Builtin(BuiltinCategory::Communication) => Msg::CategoryCommunication,
            CategoryName::Builtin(BuiltinCategory::Entertainment) => Msg::CategoryEntertainment,
            CategoryName::Builtin(BuiltinCategory::System) => Msg::CategorySystem,
            CategoryName::Uncategorized => Msg::CategoryUncategorized,
        };
        self.text(msg)
    }

    /// Name of a non-foreground state.
    #[must_use]
    pub(crate) fn state_name(self, kind: StateKind) -> String {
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

    /// Display label of a ranking row, using localized text for hidden documents and browser sentinels.
    #[must_use]
    pub(crate) fn rank_label(self, label: &RankLabel) -> String {
        match label {
            RankLabel::Visible(text) => text.clone(),
            RankLabel::HiddenDocument => self.text(Msg::RankingHiddenDocument),
            RankLabel::BrowserInternal => self.text(Msg::WebsitesInternal),
            RankLabel::LocalFile => self.text(Msg::WebsitesLocalFile),
        }
    }

    /// Label of a ranking tab.
    #[must_use]
    #[cfg(windows)]
    pub(crate) fn ranking_tab(self, kind: RankingKind) -> String {
        self.text(match kind {
            RankingKind::Apps => Msg::RankingApps,
            RankingKind::Domains => Msg::RankingDomains,
            RankingKind::Documents => Msg::RankingDocuments,
            RankingKind::Mixed => Msg::RankingMixed,
        })
    }

    /// Why a segment of `day` has its category.
    #[must_use]
    pub(crate) fn classification(
        self,
        day: &Day,
        source: &ClassificationSource,
        form: SourceText<'_>,
    ) -> String {
        match source {
            ClassificationSource::ProtocolRule(rule) => match form {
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
            ClassificationSource::Rule { rule, .. } => {
                let condition = day.rule(*rule).condition.value.as_str();
                match form {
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

    /// A rule condition as rule text, such as `app.exe_name equals "code.exe"`.
    #[must_use]
    pub(crate) fn rule_condition(self, condition: &RuleCondition) -> String {
        self.text_with(
            Msg::DetailsCondition,
            &[
                Arg::Field.with(condition.field.as_str()),
                Arg::Operator.with(condition.operator.as_str()),
                Arg::Value.with(&format!("{:?}", condition.value)),
            ],
        )
    }

    /// Display label of a rule-set entry in the current interface language.
    #[must_use]
    pub(crate) fn rule_entry_label(self, label: &RuleEntryLabel) -> String {
        match label {
            RuleEntryLabel::Text(text) => text.clone(),
            RuleEntryLabel::Key(key) => self
                .language
                .translate(quartz_i18n::MessageKey::new(key))
                .into_owned(),
            RuleEntryLabel::Identifier(id) => id.clone(),
            RuleEntryLabel::Unnamed => self.text(Msg::RulesEntryUnnamed),
        }
    }

    /// Display label of an unclassified queue entity, using localized text for hidden entities.
    #[must_use]
    pub(crate) fn unclassified_entity_label(self, label: &UnclassifiedEntityLabel) -> String {
        match label {
            UnclassifiedEntityLabel::Visible(text) => text.clone(),
            UnclassifiedEntityLabel::HiddenApp => self.text(Msg::RulesUnclassifiedHiddenApp),
            UnclassifiedEntityLabel::HiddenDocument => {
                self.text(Msg::RulesUnclassifiedHiddenDocument)
            }
        }
    }

    /// Localized label for a category's focus tendency.
    #[must_use]
    pub(crate) fn tendency(self, tendency: Tendency) -> String {
        self.text(match tendency {
            Tendency::Focus => Msg::RulesCategoriesTendencyFocus,
            Tendency::Neutral => Msg::RulesCategoriesTendencyNeutral,
            Tendency::Distraction => Msg::RulesCategoriesTendencyDistraction,
        })
    }

    /// Formats one protocol condition with optional negation, resolving category UUID values
    /// against `categories` when the condition targets `category`.
    #[must_use]
    fn protocol_condition(
        self,
        item: &ConditionItem,
        categories: Option<&CategoryCatalog>,
    ) -> String {
        let formatted_value = if item.field == quartz_protocol::RuleField::Category {
            let resolved = item
                .value
                .parse::<quartz_protocol::Uuid>()
                .ok()
                .and_then(|uuid| categories.map(|catalog| catalog.resolve(&uuid)))
                .unwrap_or(ResolvedCategory::Missing);
            match resolved {
                ResolvedCategory::Active { name, .. } => format!("{:?}", self.category_name(&name)),
                ResolvedCategory::Missing => self.text(Msg::RulesEntryCategoryMissing),
            }
        } else {
            format!("{:?}", item.value)
        };
        let base = self.text_with(
            Msg::DetailsCondition,
            &[
                Arg::Field.with(rule_field_str(item.field)),
                Arg::Operator.with(rule_operator_str(item.op)),
                Arg::Value.with(&formatted_value),
            ],
        );
        match item.polarity {
            ConditionPolarity::Positive => base,
            ConditionPolarity::Negated => {
                self.text_with(Msg::RulesEntryNotCondition, &[Arg::Condition.with(&base)])
            }
        }
    }

    /// Localizes built-in identities while retaining user-supplied names.
    pub(crate) fn rule_set_name(self, key: &str, name: &str) -> String {
        match key {
            "builtin.classification" => self.text(Msg::RulesBuiltinClassification),
            "builtin.extraction" => self.text(Msg::RulesBuiltinExtraction),
            "builtin.privacy" => self.text(Msg::RulesBuiltinPrivacy),
            _ => name.to_owned(),
        }
    }

    /// Names the target of an override; unknown targets retain their exact identity.
    pub(crate) fn rule_target_name(self, target: &str) -> String {
        if target == "builtin.classification/notes-app" {
            self.text_with(Msg::RulesBuiltinTarget, &[Arg::Name.with("Notes apps")])
        } else {
            target.to_owned()
        }
    }

    /// Returns a readable field, its raw identifier, and the operator for a condition row.
    pub(crate) fn readable_rule_condition(self, item: &ConditionItem) -> (String, String, String) {
        use quartz_protocol::{RuleField, RuleOperator};
        let raw = rule_field_str(item.field).to_owned();
        let field = match item.field {
            RuleField::Domain => self.text(Msg::RulesFieldDomain),
            RuleField::ExeName => self.text(Msg::RulesFieldApp),
            _ => raw.clone(),
        };
        let op = self.text(match item.op {
            RuleOperator::Equals => Msg::RulesOpEquals,
            RuleOperator::Contains => Msg::RulesOpContains,
            RuleOperator::StartsWith => Msg::RulesOpStarts,
            RuleOperator::EndsWith => Msg::RulesOpEnds,
            RuleOperator::DomainSuffix => Msg::RulesOpDomainSuffix,
            RuleOperator::Regex => Msg::RulesOpRegex,
        });
        let op = if item.polarity == ConditionPolarity::Negated {
            self.text_with(Msg::RulesEntryNotCondition, &[Arg::Condition.with(&op)])
        } else {
            op
        };
        (field, raw, op)
    }

    /// Summarizes a rule entry's matching conditions and effect for display in the detail list.
    #[must_use]
    pub(crate) fn entry_condition_summary(
        self,
        summary: &EntryConditionSummary,
        categories: Option<&CategoryCatalog>,
    ) -> String {
        match summary {
            EntryConditionSummary::DisableTarget { target, reason } => {
                let base = self.text_with(Msg::RulesEntryDisables, &[Arg::Value.with(target)]);
                match reason {
                    Some(reason) => format!("{base} · {reason}"),
                    None => base,
                }
            }
            EntryConditionSummary::Conditions {
                combinator,
                items,
                privacy,
            } => {
                let mut parts = Vec::new();
                if !items.is_empty() {
                    let joined = items
                        .iter()
                        .map(|item| self.protocol_condition(item, categories))
                        .collect::<Vec<_>>()
                        .join("; ");
                    let msg = match combinator {
                        quartz_protocol::RuleMatch::All => Msg::RulesEntryMatchAll,
                        quartz_protocol::RuleMatch::Any => Msg::RulesEntryMatchAny,
                    };
                    parts.push(self.text_with(msg, &[Arg::Condition.with(&joined)]));
                }
                if let Some(effect) = privacy {
                    parts.push(self.privacy_effect(effect));
                }
                if parts.is_empty() {
                    self.text(Msg::RulesEntryNoConditions)
                } else {
                    parts.join(" · ")
                }
            }
            EntryConditionSummary::Extraction {
                app_conditions,
                pattern,
            } => {
                let mut parts = Vec::new();
                if !app_conditions.is_empty() {
                    let joined = app_conditions
                        .iter()
                        .map(|item| self.protocol_condition(item, categories))
                        .collect::<Vec<_>>()
                        .join("; ");
                    parts.push(
                        self.text_with(Msg::RulesEntryMatchAll, &[Arg::Condition.with(&joined)]),
                    );
                }
                if let Some(pattern) = pattern {
                    parts.push(self.text_with(
                        Msg::RulesEntryExtractionPattern,
                        &[Arg::Value.with(pattern)],
                    ));
                }
                if parts.is_empty() {
                    self.text(Msg::RulesEntryNoConditions)
                } else {
                    parts.join(" · ")
                }
            }
            EntryConditionSummary::Empty => self.text(Msg::RulesEntryNoConditions),
        }
    }

    fn privacy_effect(self, effect: &PrivacyEffectSummary) -> String {
        let mut fields = Vec::new();
        if let Some(app) = effect.app {
            fields.push(format!("app={}", rule_action_str(app)));
        }
        if let Some(title) = effect.window_title {
            fields.push(format!("title={}", rule_action_str(title)));
        }
        if let Some(web) = effect.web {
            fields.push(format!("web={}", rule_web_action_str(web)));
        }
        let joined = fields.join(", ");
        self.text_with(Msg::RulesEntryPrivacyEffect, &[Arg::Value.with(&joined)])
    }

    /// Formats a validation diagnostic by its stable code; unknown codes display the code and any
    /// server-supplied path/params so they are never silently dropped.
    #[must_use]
    pub(crate) fn rule_diagnostic_message(
        self,
        diagnostic: &quartz_protocol::RuleDiagnostic,
    ) -> String {
        if diagnostic.code == "E-RULE-FIELD"
            && diagnostic
                .params
                .get("reason")
                .is_some_and(|reason| reason == "unsupported_in_classification")
        {
            return self.text(Msg::RulesDiagFieldUnsupportedClassification);
        }
        if diagnostic.code == "E-RULE-FIELD"
            && diagnostic
                .params
                .get("field")
                .is_some_and(|field| field == "web.domian")
        {
            return self.text_with(
                Msg::RulesDiagFieldSuggestion,
                &[Arg::Field.with("web.domian")],
            );
        }
        let params_text = format_diagnostic_params(&diagnostic.params);
        let msg = match DiagnosticCodeKind::parse(&diagnostic.code) {
            DiagnosticCodeKind::Format => Msg::RulesDiagFormat,
            DiagnosticCodeKind::Key => Msg::RulesDiagKey,
            DiagnosticCodeKind::Set => Msg::RulesDiagSet,
            DiagnosticCodeKind::Parent => Msg::RulesDiagParent,
            DiagnosticCodeKind::Target => Msg::RulesDiagTarget,
            DiagnosticCodeKind::Conflict => Msg::RulesDiagConflict,
            DiagnosticCodeKind::Field => Msg::RulesDiagField,
            DiagnosticCodeKind::Op => Msg::RulesDiagOp,
            DiagnosticCodeKind::Value => Msg::RulesDiagValue,
            DiagnosticCodeKind::Regex => Msg::RulesDiagRegex,
            DiagnosticCodeKind::Ref => Msg::RulesDiagRef,
            DiagnosticCodeKind::Dup => Msg::RulesDiagDup,
            DiagnosticCodeKind::Unknown => {
                let mut detail_parts = Vec::new();
                if !diagnostic.path.is_empty() {
                    detail_parts.push(diagnostic.path.clone());
                }
                if !params_text.is_empty() {
                    detail_parts.push(params_text);
                }
                let detail = if detail_parts.is_empty() {
                    diagnostic.code.clone()
                } else {
                    detail_parts.join(" · ")
                };
                return self.text_with(
                    Msg::RulesDiagUnknown,
                    &[Arg::Code.with(&diagnostic.code), Arg::Value.with(&detail)],
                );
            }
        };
        let base = self.text(msg);
        if params_text.is_empty() {
            base
        } else {
            format!("{base} ({params_text})")
        }
    }

    /// Formats a protocol category reference from `rules.preview` totals or samples.
    #[must_use]
    pub(crate) fn preview_category_ref(self, category: &quartz_protocol::CategoryRef) -> String {
        match category {
            quartz_protocol::CategoryRef::Unclassified => self.text(Msg::CategoryUncategorized),
            quartz_protocol::CategoryRef::Classified { category } => {
                if let Some(name) = category.name.as_deref().map(str::trim)
                    && !name.is_empty()
                {
                    return name.to_owned();
                }
                match category.builtin_key {
                    Some(quartz_protocol::BuiltinCategory::Development) => {
                        self.text(Msg::CategoryDevelopment)
                    }
                    Some(quartz_protocol::BuiltinCategory::Learning) => {
                        self.text(Msg::CategoryLearning)
                    }
                    Some(quartz_protocol::BuiltinCategory::Communication) => {
                        self.text(Msg::CategoryCommunication)
                    }
                    Some(quartz_protocol::BuiltinCategory::Entertainment) => {
                        self.text(Msg::CategoryEntertainment)
                    }
                    Some(quartz_protocol::BuiltinCategory::System) => {
                        self.text(Msg::CategorySystem)
                    }
                    None => self.text(Msg::CategoryUncategorized),
                }
            }
        }
    }

    /// Formats one side of a `rules.preview` sample while strictly respecting privacy redactions.
    #[must_use]
    pub(crate) fn preview_output(self, output: &quartz_protocol::RulePreviewOutput) -> String {
        match output {
            quartz_protocol::RulePreviewOutput::Classification { category } => {
                self.preview_category_ref(category)
            }
            quartz_protocol::RulePreviewOutput::Extraction { extraction } => {
                let mut parts = Vec::new();
                if let Some(document) = extraction.document.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("doc={document}"));
                }
                if let Some(project) = extraction.project.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("project={project}"));
                }
                if let Some(profile) = extraction.profile.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("profile={profile}"));
                }
                if let Some(title) = extraction
                    .normalized_title
                    .as_deref()
                    .filter(|s| !s.is_empty())
                {
                    parts.push(format!("title={title}"));
                }
                if parts.is_empty() {
                    self.text(Msg::RulesPreviewSampleHiddenOrEmpty)
                } else {
                    parts.join(" · ")
                }
            }
            quartz_protocol::RulePreviewOutput::Privacy {
                app,
                window_title,
                web,
            } => format!(
                "app={}, title={}, web={}",
                rule_action_str(*app),
                rule_action_str(*window_title),
                rule_web_action_str(*web),
            ),
        }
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

    /// Formats per-day query progress, clamping `done` so display never exceeds `total`.
    #[must_use]
    pub(crate) fn query_progress(self, progress: QueryProgress) -> String {
        let done = progress.clamped_done().to_string();
        let total = progress.total.to_string();
        self.text_with(
            Msg::QueryProgressDays,
            &[Arg::Done.with(&done), Arg::Total.with(&total)],
        )
    }

    /// Formats deleted foreground duration as whole hours and minutes.
    #[must_use]
    pub(crate) fn deleted_foreground_summary(self, deleted_ms: i64) -> String {
        let millis = u64::try_from(deleted_ms).unwrap_or(0);
        let millis_per_second = u64::from(crate::model::MILLIS_PER_SECOND);
        let seconds_per_minute = u64::from(SECONDS_PER_MINUTE);
        let minutes_per_hour = u64::from(MINUTES_PER_HOUR);
        let total_seconds = (millis + millis_per_second / 2) / millis_per_second;
        let total_minutes = (total_seconds + seconds_per_minute / 2) / seconds_per_minute;
        let hours = total_minutes / minutes_per_hour;
        let minutes = total_minutes % minutes_per_hour;
        self.text_with(
            Msg::SettingsDataDeleteSuccess,
            &[
                Arg::Hours.with(&hours.to_string()),
                Arg::Minutes.with(&minutes.to_string()),
            ],
        )
    }

    /// Formats a UTC millisecond timestamp as a local date and clock time for backup entries.
    #[must_use]
    pub(crate) fn backup_timestamp(
        self,
        utc_ms: i64,
        zone: &jiff::tz::TimeZone,
        hour_cycle: Option<quartz_protocol::HourCycle>,
    ) -> Option<String> {
        let zoned = jiff::Timestamp::from_millisecond(utc_ms)
            .ok()?
            .to_zoned_datetime(zone.clone());
        let date = zoned.date();
        let time = zoned.time();
        let clock = match hour_cycle {
            Some(quartz_protocol::HourCycle::H12) => {
                let hour = time.hour();
                let hour12 = if hour % 12 == 0 { 12 } else { hour % 12 };
                self.text_with(
                    Msg::ClockTwelve,
                    &[
                        Arg::Hours.with(&hour12.to_string()),
                        Arg::Minutes.with(&format!("{:02}", time.minute())),
                        Arg::Name.with(&self.text(if hour < 12 {
                            Msg::ClockMorning
                        } else {
                            Msg::ClockAfternoon
                        })),
                    ],
                )
            }
            Some(quartz_protocol::HourCycle::H24) | None => {
                format!("{:02}:{:02}", time.hour(), time.minute())
            }
        };
        Some(format!(
            "{:04}-{:02}-{:02} {clock}",
            date.year(),
            date.month(),
            date.day()
        ))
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

const fn rule_field_str(field: quartz_protocol::RuleField) -> &'static str {
    use quartz_protocol::RuleField;
    match field {
        RuleField::ExeName => "app.exe_name",
        RuleField::IdentityKey => "app.identity_key",
        RuleField::DisplayName => "app.display_name",
        RuleField::WindowClass => "window.class",
        RuleField::RawTitle => "title.raw",
        RuleField::NormalizedTitle => "title.normalized",
        RuleField::Document => "doc.document",
        RuleField::Project => "doc.project",
        RuleField::Profile => "doc.profile",
        RuleField::Domain => "web.domain",
        RuleField::TabTitle => "web.tab_title",
        RuleField::BrowserProfile => "browser.profile_label",
        RuleField::Category => "category",
        RuleField::Tendency => "category.tendency",
        RuleField::Activity => "activity",
    }
}

const fn rule_operator_str(op: quartz_protocol::RuleOperator) -> &'static str {
    use quartz_protocol::RuleOperator;
    match op {
        RuleOperator::Equals => "equals",
        RuleOperator::Contains => "contains",
        RuleOperator::StartsWith => "starts_with",
        RuleOperator::EndsWith => "ends_with",
        RuleOperator::Regex => "regex",
        RuleOperator::DomainSuffix => "domain_suffix",
    }
}

const fn rule_action_str(action: quartz_protocol::RuleAction) -> &'static str {
    match action {
        quartz_protocol::RuleAction::Keep => "keep",
        quartz_protocol::RuleAction::Drop => "drop",
    }
}

const fn rule_web_action_str(action: quartz_protocol::RuleWebAction) -> &'static str {
    match action {
        quartz_protocol::RuleWebAction::Full => "full",
        quartz_protocol::RuleWebAction::DomainOnly => "domain_only",
        quartz_protocol::RuleWebAction::None => "none",
    }
}

fn format_diagnostic_params(params: &std::collections::BTreeMap<String, String>) -> String {
    params
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AwayLabel, RuleField, RuleOperator, TimeOfDay};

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
    fn duration_parts_leave_out_zero_parts() {
        assert_eq!(
            DurationParts::from_duration(Duration::ZERO),
            DurationParts::Minutes(0)
        );
        assert_eq!(
            DurationParts::from_duration(minutes(120)),
            DurationParts::Hours(2)
        );
        assert_eq!(
            DurationParts::from_duration(minutes(61)),
            DurationParts::HoursMinutes {
                hours: 1,
                minutes: 1
            }
        );
    }

    #[test]
    fn percent_clock_and_date() {
        let share = Share::of(minutes(64), minutes(100));
        assert_eq!(ZH.percent(share), "64%");
        assert_eq!(TimeOfDay::hm(9, 5).to_string(), "09:05");
        let date = jiff::civil::date(2026, 11, 16);
        assert_eq!(ZH.date(date), "11月16日 周一");
        assert_eq!(EN.date(date), "Mon, Nov 16");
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

    #[test]
    fn rule_conditions_quote_and_escape_the_value() {
        let condition = RuleCondition {
            field: RuleField::AppExeName,
            operator: RuleOperator::Equals,
            value: r#"a "b".exe"#.to_owned(),
        };
        assert_eq!(
            EN.rule_condition(&condition),
            r#"app.exe_name equals "a \"b\".exe""#
        );
    }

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
    fn rule_entry_labels_and_condition_summaries_format_in_each_language() {
        assert_eq!(
            EN.rule_entry_label(&RuleEntryLabel::Key("privacy.label.private_window".into())),
            "Private window"
        );
        assert_eq!(
            ZH.rule_entry_label(&RuleEntryLabel::Key("privacy.label.private_window".into())),
            "无痕窗口"
        );
        assert_eq!(
            EN.rule_entry_label(&RuleEntryLabel::Unnamed),
            "Unnamed rule"
        );

        let cond = EntryConditionSummary::Conditions {
            combinator: quartz_protocol::RuleMatch::All,
            items: vec![ConditionItem {
                field: quartz_protocol::RuleField::ExeName,
                op: quartz_protocol::RuleOperator::Equals,
                value: "code.exe".into(),
                polarity: ConditionPolarity::Negated,
            }],
            privacy: Some(PrivacyEffectSummary {
                app: Some(quartz_protocol::RuleAction::Keep),
                window_title: Some(quartz_protocol::RuleAction::Drop),
                web: Some(quartz_protocol::RuleWebAction::DomainOnly),
            }),
        };
        let rendered = EN.entry_condition_summary(&cond, None);
        assert!(rendered.contains("NOT app.exe_name equals \"code.exe\""));
        assert!(rendered.contains("title=drop"));
        assert!(rendered.contains("web=domain_only"));

        let disable = EntryConditionSummary::DisableTarget {
            target: "builtin.classification/wechat".into(),
            reason: Some("Handled elsewhere".into()),
        };
        assert_eq!(
            EN.entry_condition_summary(&disable, None),
            "Disables builtin.classification/wechat · Handled elsewhere"
        );
        assert_eq!(EN.tendency(Tendency::Focus), "Focus");
        assert_eq!(ZH.tendency(Tendency::Distraction), "分心");

        let unknown_cat_cond = EntryConditionSummary::Conditions {
            combinator: quartz_protocol::RuleMatch::All,
            items: vec![ConditionItem {
                field: quartz_protocol::RuleField::Category,
                op: quartz_protocol::RuleOperator::Equals,
                value: "00000000-0000-4000-8000-000000000999".into(),
                polarity: ConditionPolarity::Positive,
            }],
            privacy: None,
        };
        let rendered_missing = EN.entry_condition_summary(&unknown_cat_cond, None);
        assert!(rendered_missing.contains("Missing category"));
        assert!(!rendered_missing.contains("00000000-0000-4000-8000-000000000999"));

        let catalog = CategoryCatalog::from_protocol(quartz_protocol::CategoriesListResponse {
            entities: vec![quartz_protocol::EditableCategory {
                uuid: "00000000-0000-4000-8000-000000000001"
                    .parse()
                    .expect("UUID"),
                builtin_key: Some(quartz_protocol::BuiltinCategory::Development),
                parent_uuid: None,
                name: None,
                color: "cat.8".parse().expect("valid category color"),
                tendency: quartz_protocol::CategoryTendency::Focus,
                sort_order: 0,
                archived: false,
            }],
            versions: quartz_protocol::QueryVersions("categories.v1:1".into()),
            truncated: false,
        })
        .expect("catalog");
        let active_cat_cond = EntryConditionSummary::Conditions {
            combinator: quartz_protocol::RuleMatch::All,
            items: vec![ConditionItem {
                field: quartz_protocol::RuleField::Category,
                op: quartz_protocol::RuleOperator::Equals,
                value: "00000000-0000-4000-8000-000000000001".into(),
                polarity: ConditionPolarity::Positive,
            }],
            privacy: None,
        };
        let rendered_active = ZH.entry_condition_summary(&active_cat_cond, Some(&catalog));
        assert!(rendered_active.contains("开发"));
        assert!(!rendered_active.contains("00000000-0000-4000-8000-000000000001"));
    }

    #[test]
    fn built_in_rule_set_and_override_names_follow_the_interface_language() {
        for (key, zh, en) in [
            (
                "builtin.classification",
                "内置分类",
                "Built-in classification",
            ),
            ("builtin.extraction", "内置提取", "Built-in extraction"),
            ("builtin.privacy", "内置隐私", "Built-in privacy"),
        ] {
            assert_eq!(ZH.rule_set_name(key, en), zh);
            assert_eq!(EN.rule_set_name(key, en), en);
        }
        assert_eq!(
            ZH.rule_set_name("user.study-sites", "Study sites"),
            "Study sites"
        );
        assert_eq!(
            ZH.rule_target_name("builtin.classification/notes-app"),
            "内置 Notes apps"
        );
        assert_eq!(
            EN.rule_target_name("builtin.classification/notes-app"),
            "Built-in Notes apps"
        );
        assert_eq!(
            ZH.rule_target_name("user.custom/unknown"),
            "user.custom/unknown"
        );
    }

    #[test]
    fn rule_diagnostics_and_preview_outputs_format_known_unknown_and_hidden_cases() {
        let known = quartz_protocol::RuleDiagnostic {
            code: "E-RULE-FIELD".to_owned(),
            path: "rule[0].when[0].field".to_owned(),
            location: None,
            params: Default::default(),
        };
        assert!(!ZH.rule_diagnostic_message(&known).is_empty());
        assert!(!EN.rule_diagnostic_message(&known).is_empty());
        let mut typo = known.clone();
        typo.params.insert("field".into(), "web.domian".into());
        assert_eq!(
            ZH.rule_diagnostic_message(&typo),
            "字段未知：web.domian。是否想写 web.domain？"
        );
        assert!(
            EN.rule_diagnostic_message(&typo)
                .contains("Did you mean web.domain?")
        );
        let condition = ConditionItem {
            field: quartz_protocol::RuleField::Domain,
            op: quartz_protocol::RuleOperator::DomainSuffix,
            value: "docs.example".into(),
            polarity: ConditionPolarity::Positive,
        };
        assert_eq!(
            ZH.readable_rule_condition(&condition),
            (
                "网站域名".into(),
                "web.domain".into(),
                "匹配域名及子域名".into()
            )
        );
        assert_eq!(
            EN.readable_rule_condition(&condition),
            (
                "Website domain".into(),
                "web.domain".into(),
                "matches domain".into()
            )
        );
        let ends_with = ConditionItem {
            op: quartz_protocol::RuleOperator::EndsWith,
            ..condition
        };
        assert_eq!(ZH.readable_rule_condition(&ends_with).2, "以…结尾");
        assert_eq!(EN.readable_rule_condition(&ends_with).2, "ends with");

        let mut params = std::collections::BTreeMap::new();
        params.insert("detail".to_owned(), "custom_server_hint".to_owned());
        let unknown = quartz_protocol::RuleDiagnostic {
            code: "E-RULE-FUTURE".to_owned(),
            path: "rule[0]".to_owned(),
            location: None,
            params,
        };
        let rendered_unknown = EN.rule_diagnostic_message(&unknown);
        assert!(rendered_unknown.contains("E-RULE-FUTURE"));
        assert!(rendered_unknown.contains("custom_server_hint"));

        let hidden_extraction = quartz_protocol::RulePreviewOutput::Extraction {
            extraction: quartz_protocol::TitleExtraction::default(),
        };
        assert_eq!(
            EN.preview_output(&hidden_extraction),
            EN.text(Msg::RulesPreviewSampleHiddenOrEmpty)
        );
        let privacy = quartz_protocol::RulePreviewOutput::Privacy {
            app: quartz_protocol::RuleAction::Keep,
            window_title: quartz_protocol::RuleAction::Drop,
            web: quartz_protocol::RuleWebAction::DomainOnly,
        };
        assert_eq!(
            EN.preview_output(&privacy),
            "app=keep, title=drop, web=domain_only"
        );
    }

    #[test]
    fn unsupported_classification_fields_have_localized_diagnostics() {
        let mut diagnostic = quartz_protocol::RuleDiagnostic {
            code: "E-RULE-FIELD".into(),
            path: "rule[0].when[0].field".into(),
            location: None,
            params: std::collections::BTreeMap::from([(
                "reason".into(),
                "unsupported_in_classification".into(),
            )]),
        };
        assert_eq!(
            ZH.rule_diagnostic_message(&diagnostic),
            "分类规则暂不支持该字段，请改用 web.domain。"
        );
        assert_eq!(
            EN.rule_diagnostic_message(&diagnostic),
            "Classification rules cannot use this field yet; use web.domain instead."
        );
        diagnostic.params.clear();
        assert!(
            EN.rule_diagnostic_message(&diagnostic)
                .starts_with(&EN.text(Msg::RulesDiagField))
        );
    }

    #[test]
    fn unclassified_entity_labels_localize_hidden_entities() {
        assert_eq!(
            EN.unclassified_entity_label(&UnclassifiedEntityLabel::Visible("Editor".to_owned())),
            "Editor"
        );
        assert_eq!(
            ZH.unclassified_entity_label(&UnclassifiedEntityLabel::HiddenApp),
            ZH.text(Msg::RulesUnclassifiedHiddenApp)
        );
        assert_eq!(
            EN.unclassified_entity_label(&UnclassifiedEntityLabel::HiddenDocument),
            EN.text(Msg::RulesUnclassifiedHiddenDocument)
        );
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
    fn deleted_foreground_and_backup_timestamp_format_in_both_languages() {
        assert_eq!(
            ZH.deleted_foreground_summary(5_400_000),
            "已删除 1 小时 30 分钟的前台记录"
        );
        assert_eq!(
            EN.deleted_foreground_summary(5_400_000),
            "Deleted 1 h 30 min of foreground records"
        );
        assert_eq!(
            ZH.deleted_foreground_summary(0),
            "已删除 0 小时 0 分钟的前台记录"
        );
        let utc_ms = jiff::civil::date(2026, 11, 20)
            .at(14, 5, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("valid timestamp")
            .timestamp()
            .as_millisecond();
        assert_eq!(
            ZH.backup_timestamp(
                utc_ms,
                &jiff::tz::TimeZone::UTC,
                Some(quartz_protocol::HourCycle::H24),
            ),
            Some("2026-11-20 14:05".to_owned())
        );
        assert_eq!(
            EN.backup_timestamp(
                utc_ms,
                &jiff::tz::TimeZone::UTC,
                Some(quartz_protocol::HourCycle::H12),
            ),
            Some("2026-11-20 2:05 PM".to_owned())
        );
    }
    #[test]
    fn live_focus_event_matches_the_design_in_both_languages() {
        let summary = quartz_protocol::FocusEventSummary {
            task_elapsed_minute: Some(31),
            trigger: Some(quartz_protocol::FocusEventTrigger::Domain {
                host: "bilibili.com".into(),
            }),
            observed_ms: Some(135_000),
            grace_ms: Some(15_000),
        };
        assert_eq!(
            ZH.focus_event_summary("深度工作", &summary).as_deref(),
            Some(
                "“深度工作”进行到第 31 分钟时，打开了 bilibili.com，持续 2 分 15 秒，超过 15 秒宽限期。"
            )
        );
        assert_eq!(
            EN.focus_event_summary("Deep work", &summary).as_deref(),
            Some(
                "At minute 31 of “Deep work”, bilibili.com was open for 2m 15s — past the 15-second grace period."
            )
        );
        for missing in 0..4 {
            let mut partial = summary.clone();
            match missing {
                0 => partial.task_elapsed_minute = None,
                1 => partial.trigger = None,
                2 => partial.observed_ms = None,
                _ => partial.grace_ms = None,
            }
            assert!(ZH.focus_event_summary("深度工作", &partial).is_none());
            assert!(EN.focus_event_summary("Deep work", &partial).is_none());
        }
        let mut within_grace = summary.clone();
        within_grace.observed_ms = Some(10_000);
        assert!(ZH.focus_event_summary("深度工作", &within_grace).is_none());
        for trigger in [
            quartz_protocol::FocusEventTrigger::Application {
                name: "Editor".into(),
            },
            quartz_protocol::FocusEventTrigger::Title {
                title: "Research".into(),
            },
            quartz_protocol::FocusEventTrigger::External {
                name: "Timer".into(),
            },
        ] {
            let summary = quartz_protocol::FocusEventSummary {
                trigger: Some(trigger),
                ..summary.clone()
            };
            for formatter in [ZH, EN] {
                let text = formatter
                    .focus_event_summary("Work", &summary)
                    .expect("complete facts");
                assert!(!text.contains("%{"));
            }
        }
    }
}
