//! Rule-family validation and bounded expression compilation.

use super::{
    CompiledRules,
    matching::{CompiledCondition, compile_regex},
};
use crate::domain_name::NormalizeDomainError;
use crate::rules::model::{MAX_TEXT_UTF16, PolicyPredicate, field_allows};
use crate::rules::parse::MAX_CONDITIONS;
use crate::rules::{EffectiveRules, Field, Operator, Rule, RuleBody, RuleKind, RuleSet};
use regex::Regex;
use snafu::Snafu;

/// Compilation rejects mismatched families and retains expression validation causes.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub(super)))]
pub enum CompileRulesError {
    /// A local definition or override belongs to a different rule family.
    #[snafu(display("rule body does not match its rule-set kind"))]
    KindMismatch,

    /// A pattern is invalid or exceeds its bounded compilation resources.
    #[snafu(display("could not compile rule expression"))]
    Regex {
        /// Original regex parser or compilation failure.
        source: regex::Error,
    },
    /// A domain condition contains a value that fails IDNA validation.
    #[snafu(display("could not normalize rule domain"))]
    Domain {
        /// Original domain normalization failure.
        source: NormalizeDomainError,
    },
}
struct CompiledExpressions {
    conditions: Vec<CompiledCondition>,
    pattern: Option<Regex>,
}
impl EffectiveRules {
    /// Compiles patterns with one MiB NFA and DFA limits and caches normalized values.
    ///
    /// # Errors
    /// Returns the original compilation cause if constructed contents bypassed validation.
    pub fn compile(&self) -> Result<CompiledRules, CompileRulesError> {
        let mut conditions = Vec::new();
        let mut patterns = Vec::new();
        for entry in &self.rules {
            let compiled = entry.rule.compile_expressions(self.kind)?;
            conditions.push(compiled.conditions);
            patterns.push(compiled.pattern);
        }
        Ok(CompiledRules {
            effective: self.clone(),
            conditions,
            patterns,
        })
    }
}
impl Rule {
    fn compile_expressions(
        &self,
        kind: RuleKind,
    ) -> Result<CompiledExpressions, CompileRulesError> {
        if self.body.kind() != kind {
            return Err(CompileRulesError::KindMismatch);
        }
        if let RuleBody::PolicyCheck { predicate, .. } = &self.body {
            predicate
                .validate()
                .map_err(|_| CompileRulesError::KindMismatch)?;
        }
        if let RuleBody::Precedent {
            caps: Some(caps), ..
        } = &self.body
            && (!caps.is_valid() || caps.is_empty())
        {
            return Err(CompileRulesError::KindMismatch);
        }
        let when = match &self.body {
            RuleBody::Classification { when, .. }
            | RuleBody::Privacy { when, .. }
            | RuleBody::Precedent { when, .. }
            | RuleBody::PolicyCheck { when, .. } => when,
            RuleBody::Extraction { app, .. } => app,
        };
        if matches!(kind, RuleKind::Precedent | RuleKind::PolicyCheck) {
            let empty_allowed = matches!(
                self.body,
                RuleBody::PolicyCheck {
                    predicate: PolicyPredicate::ActiveTime { .. }
                        | PolicyPredicate::ContinuousLimit { .. },
                    ..
                }
            );
            if (when.is_empty() && !empty_allowed)
                || when.len() > MAX_CONDITIONS
                || when.iter().any(|condition| {
                    !field_allows(condition.field, kind)
                        || condition.value.is_empty()
                        || condition.value.encode_utf16().count() > MAX_TEXT_UTF16
                        || (condition.op == Operator::DomainSuffix
                            && condition.field != Field::Domain)
                        || (matches!(
                            condition.field,
                            Field::WebKind | Field::Category | Field::Tendency | Field::Activity
                        ) && condition.op != Operator::Equals)
                        || (condition.field == Field::WebKind
                            && crate::rules::WebPageKind::parse(&condition.value).is_none())
                })
            {
                return Err(CompileRulesError::KindMismatch);
            }
        }
        let pattern = match &self.body {
            RuleBody::Extraction { pattern, .. } => Some(compile_regex(pattern)?),
            RuleBody::Classification { .. }
            | RuleBody::Privacy { .. }
            | RuleBody::Precedent { .. }
            | RuleBody::PolicyCheck { .. } => None,
        };
        Ok(CompiledExpressions {
            conditions: when
                .iter()
                .map(CompiledCondition::compile)
                .collect::<Result<_, _>>()?,
            pattern,
        })
    }
}
impl RuleSet {
    /// Compiles every local definition and override, including currently disabled or shadowed entries.
    ///
    /// # Errors
    /// Rejects header/body family disagreement and returns expression compilation failures.
    pub fn validate_compilation(&self) -> Result<(), CompileRulesError> {
        if self.header.kind == RuleKind::Precedent {
            self.validate_precedent_append(None)
                .map_err(|_| CompileRulesError::KindMismatch)?;
        } else if self.header.precedent.is_some() {
            return Err(CompileRulesError::KindMismatch);
        }
        for rule in self
            .content
            .rule
            .iter()
            .chain(self.content.r#override.iter().map(|entry| &entry.rule))
        {
            rule.compile_expressions(self.header.kind)?;
        }
        Ok(())
    }
}
