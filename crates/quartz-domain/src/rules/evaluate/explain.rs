//! Ordered explanations, privacy provenance and revision-qualified identities.

use super::{
    CompiledRules,
    extract::Extraction,
    fields::FieldSnapshot,
    matching::{FieldValues, bounded},
};
use crate::rules::{
    Action, EffectiveRule, Field, MatchMode, PrecedentCaps, PrivacyAction, Rule, RuleBody,
    RuleKind, RuleTarget, WebAction,
};
use crate::text::NfcText;
use snafu::Snafu;

struct PrivacyMatch<'rule> {
    rule: &'rule EffectiveRule,
    action: PrivacyAction,
}
/// One condition's evaluation without copying potentially private input values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionOutcome {
    /// Observation field tested by this condition.
    pub field: Field,
    /// Whether the observation supplied the field before evaluating the comparison.
    pub present: bool,
    /// Final condition result after applying optional negation.
    pub matched: bool,
}
/// The ordering component that selected an earlier matching rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShadowReason {
    /// The selected rule has a larger priority value.
    Priority,
    /// At equal priority, the selected rule comes from a deeper set.
    Depth,
    /// At equal priority and depth, traversal or file order places the selected rule first.
    Order,
}
/// Whether a rule contributed, failed, or was shadowed by an earlier match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleStatus {
    /// The combined conditions or the extraction pattern did not match.
    DidNotMatch,
    /// Conditions are compiled; the daily predicate still requires a policy query.
    AwaitingPolicyEvaluation,
    /// This rule supplies the classification or extraction result.
    Selected,
    /// This privacy rule matched and its actions participated in the field-wise merge.
    Merged,
    /// This rule matched after an earlier classification or extraction match had won.
    Shadowed {
        /// Explanation ID of the selected matching rule.
        by_rule: String,
        /// Ordering component that placed the selected rule first.
        reason: ShadowReason,
    },
}
/// Complete condition and extraction-pattern explanation for one effective rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleOutcome {
    /// Explanation identifier in `<set>/<rule>@<version>` form.
    pub rule_id: String,
    /// Results of every condition in source order, including conditions after a decisive match.
    pub conditions: Vec<ConditionOutcome>,
    /// Extraction regex result, or `None` for rule families without an extraction pattern.
    pub pattern_matched: Option<bool>,
    /// Whether this rule failed, supplied an output, contributed privacy actions, or was shadowed.
    pub status: RuleStatus,
}
/// Explanation IDs supplying the strictest action for each privacy field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrivacySources {
    /// Rule supplying the strictest application retention, or `None` when identity is retained.
    pub app: Option<String>,
    /// Rule supplying title removal, or `None` when the title is retained.
    pub window_title: Option<String>,
    /// Rule supplying the strictest web restriction, or `None` for full web retention.
    pub web: Option<String>,
}
/// Evaluation result and ordered explanations; suppressed overlays remain in EffectiveRules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluation {
    /// First matching classification or extraction explanation ID; absent for fallback and privacy evaluation.
    pub selected: Option<String>,
    /// Category selected by the first matching classification rule, when any.
    pub category_uuid: Option<String>,
    /// Extraction or fallback output when evaluating the extraction family.
    pub extraction: Option<Extraction>,
    /// Merged privacy actions after applying field dependencies.
    pub privacy: PrivacyAction,
    /// Explanation IDs supplying each restricted privacy field, with user rules winning equal actions.
    pub privacy_sources: PrivacySources,
    /// Per-rule explanations in effective evaluation order.
    pub rules: Vec<RuleOutcome>,
}
impl CompiledRules {
    /// Returns matching machine precedents with stable set/rule identities and session caps.
    /// Missing fields do not match, including under negation.
    pub fn matching_precedents(&self, snapshot: &FieldSnapshot) -> Vec<(String, PrecedentCaps)> {
        self.effective
            .rules
            .iter()
            .zip(self.evaluate(snapshot).rules)
            .filter_map(|(entry, outcome)| {
                let RuleBody::Precedent { mode, caps, .. } = &entry.rule.body else {
                    return None;
                };
                let matched = match mode {
                    MatchMode::All => outcome.conditions.iter().all(|c| c.present && c.matched),
                    MatchMode::Any => outcome.conditions.iter().any(|c| c.present && c.matched),
                };
                matched.then(|| (entry.full_id.clone(), caps.unwrap_or_default()))
            })
            .collect()
    }

    /// Borrows effective contents by the revision-qualified explanation identity.
    pub fn rule(&self, explanation_id: &ExplanationId) -> Option<&Rule> {
        self.effective
            .rules
            .iter()
            .find(|entry| entry.explanation_id() == explanation_id.as_str())
            .map(|entry| &entry.rule)
    }

    /// Returns the label snapshot for a revision-qualified privacy explanation.
    pub fn privacy_label(&self, explanation_id: &ExplanationId) -> Option<PrivacyLabelSnapshot> {
        self.effective
            .rules
            .iter()
            .find(|entry| entry.explanation_id() == explanation_id.as_str())
            .map(|entry| PrivacyLabelSnapshot {
                key: entry
                    .rule
                    .builtin
                    .as_ref()
                    .and_then(|metadata| metadata.label_key.clone()),
                text: entry.rule.label.clone(),
            })
    }

    /// Reports whether missing browser context requires withholding foreground titles.
    pub fn requires_web_privacy(&self) -> bool {
        self.effective
            .rules
            .iter()
            .any(|entry| match &entry.rule.body {
                RuleBody::Privacy { action, when, .. } => {
                    (action.app == Action::Drop
                        || action.window_title == Action::Drop
                        || action.web != WebAction::Full)
                        && when.iter().any(|condition| {
                            matches!(
                                condition.field,
                                Field::Domain
                                    | Field::WebKind
                                    | Field::TabTitle
                                    | Field::BrowserProfile
                            )
                        })
                }
                _ => false,
            })
    }

    /// Evaluates every rule for explanation, choosing the first classification or extraction match.
    pub fn evaluate(&self, snapshot: &FieldSnapshot) -> Evaluation {
        let mut result = Evaluation {
            selected: None,
            category_uuid: None,
            extraction: None,
            privacy: PrivacyAction::default(),
            privacy_sources: PrivacySources::default(),
            rules: Vec::new(),
        };
        let mut winner: Option<&EffectiveRule> = None;
        let mut privacy_matches = Vec::new();
        let mut fields = FieldValues::new(snapshot);
        for ((entry, compiled_conditions), pattern) in self
            .effective
            .rules
            .iter()
            .zip(&self.conditions)
            .zip(&self.patterns)
        {
            let conditions: Vec<_> = compiled_conditions
                .iter()
                .map(|condition| fields.evaluate(condition))
                .collect();
            let mode = match entry.rule.body {
                RuleBody::Classification { mode, .. }
                | RuleBody::Privacy { mode, .. }
                | RuleBody::Precedent { mode, .. }
                | RuleBody::PolicyCheck { mode, .. } => mode,
                RuleBody::Extraction { .. } => MatchMode::All,
            };
            let matches = match mode {
                MatchMode::All => conditions.iter().all(|c| c.matched),
                MatchMode::Any => conditions.iter().any(|c| c.matched),
            };
            let captures = pattern.as_ref().and_then(|pattern| {
                snapshot.value(Field::RawTitle).and_then(|title| {
                    let title = NfcText::new(&bounded(title));
                    Extraction::capture(pattern, title.as_str())
                })
            });
            let pattern_matched = pattern.as_ref().map(|_| captures.is_some());
            // Rules without an extraction pattern are decided by their conditions alone.
            let matched = matches && pattern_matched.unwrap_or(true);
            let status = if matches!(entry.rule.body, RuleBody::PolicyCheck { .. }) {
                RuleStatus::AwaitingPolicyEvaluation
            } else if !matched {
                RuleStatus::DidNotMatch
            } else if let RuleBody::Privacy { action, when, .. } = &entry.rule.body {
                let action = action.for_conditions(when);
                privacy_matches.push(PrivacyMatch {
                    rule: entry,
                    action,
                });
                result.privacy = result.privacy.merge(action);
                RuleStatus::Merged
            } else if let Some(winner) = winner {
                let selected = winner;
                let reason = if selected.rule.priority != entry.rule.priority {
                    ShadowReason::Priority
                } else if selected.depth != entry.depth {
                    ShadowReason::Depth
                } else {
                    ShadowReason::Order
                };
                RuleStatus::Shadowed {
                    by_rule: selected.explanation_id(),
                    reason,
                }
            } else {
                winner = Some(entry);
                result.selected = Some(entry.explanation_id());
                result.extraction = captures;
                if let RuleBody::Classification { category, .. } = &entry.rule.body {
                    result.category_uuid = Some(category.uuid.0.clone());
                }
                RuleStatus::Selected
            };
            result.rules.push(RuleOutcome {
                rule_id: entry.explanation_id(),
                conditions,
                pattern_matched,
                status,
            });
        }
        if self.effective.kind == RuleKind::Extraction && result.extraction.is_none() {
            result.extraction = Some(Extraction::fallback(snapshot));
        }
        result.privacy_sources = PrivacySources {
            app: self.privacy_source(&privacy_matches, |action| action.app, Action::Keep),
            window_title: self.privacy_source(
                &privacy_matches,
                |action| action.window_title,
                Action::Keep,
            ),
            web: self.privacy_source(&privacy_matches, |action| action.web, WebAction::Full),
        };
        result
    }
    fn privacy_source<T: Ord + Copy>(
        &self,
        matches: &[PrivacyMatch<'_>],
        field: impl Fn(PrivacyAction) -> T,
        baseline: T,
    ) -> Option<String> {
        matches
            .iter()
            .filter(|matched| field(matched.action) > baseline)
            .max_by_key(|matched| {
                let rule = matched.rule;
                (
                    field(matched.action),
                    rule.rule.builtin.is_none(),
                    std::cmp::Reverse(rule.preorder),
                    std::cmp::Reverse(rule.file_order),
                )
            })
            .map(|matched| matched.rule.explanation_id())
    }
    /// Lists fields read by compiled conditions for deriving cache dependencies.
    pub fn fields(&self) -> impl Iterator<Item = Field> + '_ {
        self.conditions
            .iter()
            .flatten()
            .map(|condition| condition.condition.field)
    }
}
/// Revision-qualified explanation identity used by privacy metadata lookups.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ExplanationId(std::sync::Arc<str>);
impl TryFrom<String> for ExplanationId {
    type Error = ParseExplanationIdError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}
impl From<ExplanationId> for String {
    fn from(value: ExplanationId) -> Self {
        value.as_str().to_owned()
    }
}
impl ExplanationId {
    pub(super) fn from_rule(rule: &EffectiveRule) -> Self {
        Self(rule.explanation_id().into())
    }
    /// Borrows its revision-qualified representation.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
/// Label metadata retained from the exact effective rule revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivacyLabelSnapshot {
    /// Builtin translation key.
    pub key: Option<String>,
    /// Historical user label.
    pub text: Option<String>,
}

/// A revision-qualified explanation has an invalid target or revision.
#[derive(Debug, Snafu)]
#[snafu(module(explanation_id_error))]
pub enum ParseExplanationIdError {
    /// A revision separator is required after the qualified rule target.
    #[snafu(display("rule explanation is missing its revision"))]
    MissingRevision,
    /// The set key or local rule identifier is invalid.
    #[snafu(display("rule explanation has an invalid target"))]
    Target {
        /// Original target validation error.
        source: crate::rules::ParseRuleTargetError,
    },
    /// The revision must be a positive 32-bit integer.
    #[snafu(display("rule explanation has an invalid revision"))]
    Revision {
        /// Original integer validation error.
        source: std::num::ParseIntError,
    },
}
impl std::str::FromStr for ExplanationId {
    type Err = ParseExplanationIdError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (target, revision) = value
            .rsplit_once('@')
            .ok_or(ParseExplanationIdError::MissingRevision)?;
        target
            .parse::<RuleTarget>()
            .map_err(|source| ParseExplanationIdError::Target { source })?;
        revision
            .parse::<std::num::NonZeroU32>()
            .map_err(|source| ParseExplanationIdError::Revision { source })?;
        Ok(Self(value.into()))
    }
}
