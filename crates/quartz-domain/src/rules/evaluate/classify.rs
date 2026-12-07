//! Classification candidates and first-match evaluation.

use super::{
    CompiledRules,
    explain::ExplanationId,
    extract::Extraction,
    fields::{FieldSnapshot, ForegroundFields, ReadFields},
    matching::{CompiledCondition, FieldValues},
};
use crate::domain_name::DomainName;
use crate::rules::model::field_is_app;
use crate::rules::{Field, MatchMode, RuleBody};
use std::collections::BTreeSet;

/// Classification conditions remaining after immutable application predicates are evaluated.
#[derive(Debug, Clone)]
pub struct PreparedClassifier {
    rules: Vec<PreparedClassification>,
    fields: BTreeSet<Field>,
}
#[derive(Debug, Clone)]
struct PreparedClassification {
    category: crate::categories::CategoryUuid,
    provenance: ExplanationId,
    remaining: RemainingConditions,
}
#[derive(Debug, Clone)]
enum RemainingConditions {
    Always,
    Read {
        mode: MatchMode,
        conditions: Vec<CompiledCondition>,
    },
}
impl PreparedClassifier {
    /// Fields still needed after application conditions have selected the candidate rules.
    pub fn fields(&self) -> impl Iterator<Item = Field> + '_ {
        self.fields.iter().copied()
    }
    /// Evaluates the retained rules without repeating application predicates.
    #[must_use]
    pub fn classify(&self, snapshot: &FieldSnapshot) -> Option<ClassificationMatch> {
        self.classify_fields(snapshot)
    }
    /// Reads visible foreground fields only when a remaining condition needs them.
    #[must_use]
    pub fn classify_foreground(
        &self,
        row: &crate::facts::Foreground,
        extraction: Option<&Extraction>,
    ) -> Option<ClassificationMatch> {
        self.classify_foreground_with_domain(row, extraction, None)
    }
    /// Reads requested foreground and domain fields for the retained candidate rules.
    #[must_use]
    pub fn classify_foreground_with_domain(
        &self,
        row: &crate::facts::Foreground,
        extraction: Option<&Extraction>,
        domain: Option<&DomainName>,
    ) -> Option<ClassificationMatch> {
        self.classify_foreground_with_web(
            row,
            extraction,
            domain,
            domain.map(|_| crate::rules::WebPageKind::Website),
        )
    }
    /// Reads requested foreground, domain, and browser page-kind fields for retained candidate rules.
    #[must_use]
    pub fn classify_foreground_with_web(
        &self,
        row: &crate::facts::Foreground,
        extraction: Option<&Extraction>,
        domain: Option<&DomainName>,
        web_kind: Option<crate::rules::WebPageKind>,
    ) -> Option<ClassificationMatch> {
        self.classify_fields(&ForegroundFields {
            row,
            extraction,
            domain,
            web_kind,
        })
    }
    fn classify_fields(&self, snapshot: &impl ReadFields) -> Option<ClassificationMatch> {
        let mut values = FieldValues::new(snapshot);
        for rule in &self.rules {
            let matched = match &rule.remaining {
                RemainingConditions::Always => true,
                RemainingConditions::Read { mode, conditions } => match mode {
                    MatchMode::All => conditions
                        .iter()
                        .all(|condition| values.evaluate(condition).matched),
                    MatchMode::Any => conditions
                        .iter()
                        .any(|condition| values.evaluate(condition).matched),
                },
            };
            if matched {
                return Some(ClassificationMatch {
                    category: rule.category.clone(),
                    rule: rule.provenance.clone(),
                });
            }
        }
        None
    }
}
/// First matching classification rule, without allocating an explanation for every rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassificationMatch {
    /// UUID resolved at import time.
    pub category: crate::categories::CategoryUuid,
    /// Exact defining rule revision.
    pub rule: ExplanationId,
}
impl CompiledRules {
    /// Folds application predicates while preserving the original first-match order.
    #[must_use]
    pub fn prepare_classifier(&self, app: &FieldSnapshot) -> PreparedClassifier {
        let mut values = FieldValues::new(app);
        let mut rules = Vec::new();
        let mut fields = BTreeSet::new();
        'rules: for (entry, conditions) in self.effective.rules.iter().zip(&self.conditions) {
            let RuleBody::Classification { category, mode, .. } = &entry.rule.body else {
                continue;
            };
            let mut pending = Vec::new();
            let mut remaining = RemainingConditions::Always;
            for condition in conditions {
                if !field_is_app(condition.condition.field) {
                    pending.push(condition.clone());
                    continue;
                }
                let matched = values.evaluate(condition).matched;
                match mode {
                    MatchMode::All if !matched => continue 'rules,
                    MatchMode::Any if matched => {
                        pending.clear();
                        break;
                    }
                    _ => {}
                }
            }
            if !pending.is_empty() {
                fields.extend(pending.iter().map(|condition| condition.condition.field));
                remaining = RemainingConditions::Read {
                    mode: *mode,
                    conditions: pending,
                };
            } else if *mode == MatchMode::Any
                && !conditions
                    .iter()
                    .any(|condition| values.evaluate(condition).matched)
            {
                continue;
            }
            let terminal = matches!(remaining, RemainingConditions::Always);
            rules.push(PreparedClassification {
                category: category.uuid.clone(),
                provenance: ExplanationId::from_rule(entry),
                remaining,
            });
            if terminal {
                break;
            }
        }
        PreparedClassifier { rules, fields }
    }

    /// Evaluates classification in effective priority, depth, and file order.
    pub fn classify(&self, snapshot: &FieldSnapshot) -> Option<ClassificationMatch> {
        self.classify_fields(snapshot)
    }
    /// Reads and normalizes foreground fields only when an evaluated condition needs them.
    pub fn classify_foreground(
        &self,
        row: &crate::facts::Foreground,
        extraction: Option<&Extraction>,
    ) -> Option<ClassificationMatch> {
        self.classify_foreground_with_domain(row, extraction, None)
    }
    /// Evaluates foreground and retained domain fields in effective rule order.
    #[must_use]
    pub fn classify_foreground_with_domain(
        &self,
        row: &crate::facts::Foreground,
        extraction: Option<&Extraction>,
        domain: Option<&DomainName>,
    ) -> Option<ClassificationMatch> {
        self.classify_foreground_with_web(
            row,
            extraction,
            domain,
            domain.map(|_| crate::rules::WebPageKind::Website),
        )
    }
    /// Evaluates foreground, retained domain, and browser page-kind fields in effective rule order.
    #[must_use]
    pub fn classify_foreground_with_web(
        &self,
        row: &crate::facts::Foreground,
        extraction: Option<&Extraction>,
        domain: Option<&DomainName>,
        web_kind: Option<crate::rules::WebPageKind>,
    ) -> Option<ClassificationMatch> {
        self.classify_fields(&ForegroundFields {
            row,
            extraction,
            domain,
            web_kind,
        })
    }
    fn classify_fields(&self, snapshot: &impl ReadFields) -> Option<ClassificationMatch> {
        let mut fields = FieldValues::new(snapshot);
        for (entry, conditions) in self.effective.rules.iter().zip(&self.conditions) {
            let RuleBody::Classification { category, mode, .. } = &entry.rule.body else {
                continue;
            };
            let matched = match mode {
                MatchMode::All => conditions
                    .iter()
                    .all(|condition| fields.evaluate(condition).matched),
                MatchMode::Any => conditions
                    .iter()
                    .any(|condition| fields.evaluate(condition).matched),
            };
            if matched {
                return Some(ClassificationMatch {
                    category: category.uuid.clone(),
                    rule: ExplanationId::from_rule(entry),
                });
            }
        }
        None
    }
}
