//! Bounded condition compilation and cached field comparisons.

use super::{
    compile::{CompileRulesError, DomainSnafu, RegexSnafu},
    explain::ConditionOutcome,
    fields::{FieldText, ReadFields},
};
use crate::rules::model::{MAX_TEXT_UTF16, REGEX_SIZE_LIMIT, normalize_domain_value};
use crate::rules::{CaseSensitivity, Condition, Field, Operator};
use crate::{
    domain_name::DomainName,
    text::{FoldedKey, NfcText},
};
use regex::{Regex, RegexBuilder};
use snafu::ResultExt;
use std::{borrow::Cow, collections::BTreeMap};

pub(super) struct FieldValues<'snapshot, Snapshot> {
    snapshot: &'snapshot Snapshot,
    values: BTreeMap<Field, FieldValue<'snapshot>>,
}
struct FieldValue<'text> {
    nfc: Cow<'text, str>,
    folded: Option<FoldedKey>,
}
impl<'text> FieldValue<'text> {
    fn new(value: FieldText<'text>) -> Self {
        let nfc = match value {
            FieldText::Nfc(value) => Cow::Borrowed(bounded_text(value)),
            FieldText::Raw(value) => {
                let mut nfc = NfcText::new(value).into_string();
                nfc.truncate(bounded_text(&nfc).len());
                Cow::Owned(nfc)
            }
        };
        Self { nfc, folded: None }
    }
    fn folded(&mut self) -> &str {
        self.folded
            .get_or_insert_with(|| FoldedKey::new(&self.nfc))
            .as_str()
    }
}
impl<'snapshot, Snapshot: ReadFields> FieldValues<'snapshot, Snapshot> {
    pub(super) fn new(snapshot: &'snapshot Snapshot) -> Self {
        Self {
            snapshot,
            values: BTreeMap::new(),
        }
    }
    pub(super) fn evaluate(&mut self, condition: &CompiledCondition) -> ConditionOutcome {
        let raw = self.snapshot.text(condition.condition.field);
        let present = raw.is_some();
        let matched = raw.is_some_and(|raw| {
            let value = self
                .values
                .entry(condition.condition.field)
                .or_insert_with(|| FieldValue::new(raw));
            condition.matches_value(value, self.snapshot.domain())
        });
        ConditionOutcome {
            field: condition.condition.field,
            present,
            matched: matched != condition.condition.negate,
        }
    }
}
#[derive(Debug, Clone, Copy)]
enum LiteralOperation {
    Equals,
    Contains,
    StartsWith,
    EndsWith,
}
#[derive(Debug, Clone)]
enum ConditionMatcher {
    Literal {
        operation: LiteralOperation,
        nfc: NfcText,
        folded: FoldedKey,
    },
    Regex(Regex),
    DomainSuffix(DomainName),
}
#[derive(Debug, Clone)]
pub(super) struct CompiledCondition {
    pub(super) condition: Condition,
    matcher: ConditionMatcher,
}
impl CompiledCondition {
    fn matches_value(&self, value: &mut FieldValue<'_>, domain: Option<&DomainName>) -> bool {
        match &self.matcher {
            ConditionMatcher::Regex(regex) => regex.is_match(&value.nfc),
            ConditionMatcher::DomainSuffix(suffix) => {
                domain.is_some_and(|input| input.matches_suffix(suffix))
            }
            ConditionMatcher::Literal {
                operation,
                nfc,
                folded,
            } => {
                let input = match self.condition.case {
                    CaseSensitivity::Sensitive => value.nfc.as_ref(),
                    CaseSensitivity::Folded => value.folded(),
                };
                let pattern = match self.condition.case {
                    CaseSensitivity::Sensitive => nfc.as_str(),
                    CaseSensitivity::Folded => folded.as_str(),
                };
                match operation {
                    LiteralOperation::Equals => input == pattern,
                    LiteralOperation::Contains => input.contains(pattern),
                    LiteralOperation::StartsWith => input.starts_with(pattern),
                    LiteralOperation::EndsWith => input.ends_with(pattern),
                }
            }
        }
    }
    pub(super) fn compile(condition: &Condition) -> Result<Self, CompileRulesError> {
        let mut condition = condition.clone();
        if condition.field == Field::Domain && condition.op != Operator::DomainSuffix {
            condition.value =
                normalize_domain_value(condition.op, &condition.value).context(DomainSnafu)?;
        }
        let literal = |operation| ConditionMatcher::Literal {
            operation,
            nfc: NfcText::new(&condition.value),
            folded: FoldedKey::new(&condition.value),
        };
        let matcher = match condition.op {
            Operator::Equals => literal(LiteralOperation::Equals),
            Operator::Contains => literal(LiteralOperation::Contains),
            Operator::StartsWith => literal(LiteralOperation::StartsWith),
            Operator::EndsWith => literal(LiteralOperation::EndsWith),
            Operator::Regex => ConditionMatcher::Regex(compile_regex(&condition.value)?),
            Operator::DomainSuffix => {
                let domain = DomainName::parse(&condition.value).context(DomainSnafu)?;
                condition.value = domain.as_ascii().to_owned();
                ConditionMatcher::DomainSuffix(domain)
            }
        };
        Ok(Self { condition, matcher })
    }
}
pub(super) fn bounded_text(value: &str) -> &str {
    let mut units = 0;
    for (offset, character) in value.char_indices() {
        units += character.len_utf16();
        if units > MAX_TEXT_UTF16 {
            return value
                .get(..offset)
                .expect("character offset is a UTF-8 boundary");
        }
    }
    value
}
pub(super) fn bounded(value: &str) -> String {
    let mut units = 0;
    value
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= MAX_TEXT_UTF16
        })
        .collect()
}
pub(super) fn compile_regex(pattern: &str) -> Result<Regex, CompileRulesError> {
    RegexBuilder::new(pattern)
        .size_limit(REGEX_SIZE_LIMIT)
        .dfa_size_limit(REGEX_SIZE_LIMIT)
        .build()
        .context(RegexSnafu)
}
