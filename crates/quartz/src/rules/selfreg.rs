//! Machine precedent preparation for a caller-owned adjudication transaction.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "reserved for P adjudication integration")
)]

use super::registry::{ExecutedRules, PreparedRules, RegistryShell, RunRegistryCommandError};
use crate::store::rules::{ExecutePrecedentWritesError, RuleSetTransaction};
use quartz_domain::{
    capture::UtcInstant,
    rules::{
        self, Content, EntryPosition, ParseContext, Rule, RuleBody, RuleKind, RuleOrigin, RuleSet,
        SetHeader, SourceLocation, registry::PrecedentBinding,
    },
};
use snafu::{ResultExt, Snafu};
use std::collections::BTreeMap;

#[derive(Debug, Snafu)]
#[snafu(module)]
pub(crate) enum PreparePrecedentError {
    #[snafu(display("invalid precedent chain binding"))]
    Binding {
        source: rules::registry::ProtocolRuleError,
    },
    #[snafu(display("only precedent rules can use the dedicated append entry"))]
    RuleKind,
    #[snafu(display("invalid precedent rule identifier"))]
    RuleId { source: rules::ParseRuleIdError },
    #[snafu(display("invalid precedent rule-set key"))]
    SetKey { source: rules::ParseRuleSetKeyError },
    #[snafu(display("precedent rule failed validation"))]
    Parse { source: rules::ParseRuleSetError },
    #[snafu(display("could not prepare precedent append"))]
    Prepare { source: RunRegistryCommandError },
    #[snafu(display("prepared precedent revision is missing"))]
    MissingRevision,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrecedentRuleRef {
    pub target: rules::RuleTarget,
    pub version: rules::RuleVersion,
}

#[derive(Debug)]
#[must_use]
pub(crate) struct PreparedPrecedent<'registry> {
    prepared: PreparedRules<'registry>,
    reference: PrecedentRuleRef,
}
impl<'registry> PreparedPrecedent<'registry> {
    pub(crate) fn reference(&self) -> &PrecedentRuleRef {
        &self.reference
    }
    pub(crate) fn execute(
        self,
        transaction: &mut RuleSetTransaction<'_>,
        at: UtcInstant,
    ) -> Result<ExecutedRules<'registry>, ExecutePrecedentWritesError> {
        self.prepared.execute_precedent(transaction, at)
    }
}

impl RegistryShell {
    pub(crate) fn append_precedent_rule(
        &mut self,
        chain_id: i64,
        chain_generation: i64,
        rule: Rule,
    ) -> Result<PreparedPrecedent<'_>, PreparePrecedentError> {
        let binding = PrecedentBinding::new(chain_id, chain_generation)
            .context(prepare_precedent_error::BindingSnafu)?;
        if !matches!(rule.body, RuleBody::Precedent { .. }) {
            return Err(PreparePrecedentError::RuleKind);
        }
        let id = rule
            .id
            .parse::<rules::RuleId>()
            .context(prepare_precedent_error::RuleIdSnafu)?;
        let snapshot = self.snapshots().load();
        let existing = snapshot
            .state()
            .sets
            .values()
            .find(|entry| entry.current.set.header.precedent == Some(binding));
        let (mut set, base_version) = match existing {
            Some(entry) => (entry.current.set.clone(), entry.current.version),
            None => {
                let key = format!("user.precedent.{chain_id}.{chain_generation}");
                let key = key
                    .parse::<rules::RuleSetKey>()
                    .context(prepare_precedent_error::SetKeySnafu)?;
                (
                    RuleSet {
                        header: SetHeader {
                            key: key.to_string(),
                            kind: RuleKind::Precedent,
                            name: format!("Precedents {chain_id}/{chain_generation}"),
                            parent: None,
                            description: None,
                            precedent: Some(binding),
                        },
                        content: Content::default(),
                        locations: BTreeMap::from([(
                            String::new(),
                            SourceLocation::database(&key, 1),
                        )]),
                    },
                    0,
                )
            }
        };
        set.content
            .order
            .push(EntryPosition::Rule(set.content.rule.len()));
        set.content.rule.push(rule);
        let set = RuleSet::parse(
            "precedent-rule.toml",
            &set.canonical_text(),
            ParseContext {
                origin: RuleOrigin::User,
                references: &snapshot.state().references,
            },
        )
        .context(prepare_precedent_error::ParseSnafu)?;
        let key = set
            .header
            .key
            .parse()
            .context(prepare_precedent_error::SetKeySnafu)?;
        let prepared = self
            .prepare_precedent(set, base_version)
            .context(prepare_precedent_error::PrepareSnafu)?;
        let version = prepared
            .planned_version(&key)
            .ok_or(PreparePrecedentError::MissingRevision)?;
        Ok(PreparedPrecedent {
            prepared,
            reference: PrecedentRuleRef {
                target: rules::RuleTarget::new(key, id),
                version,
            },
        })
    }
}

#[cfg(test)]
mod tests;
