//! Rule read projection and single-frame output over one immutable registry publication.

use crate::query::{JsonBytes, QUERY_MAX_RESPONSE_BYTES, fit_single_list};
use quartz_domain::rules::{
    self as domain,
    registry::{RuleSetDeletion, RuleSnapshot},
};
use quartz_protocol::{
    self as wire, ErrorKind, ProtocolError,
    rules::{
        RuleKind, RuleSetCounts, RuleSetEntry, RuleSetNode, RuleSetSource, RuleSetWarning,
        RuleSetsGetRequest, RuleSetsGetResponse, RuleSetsTreeRequest, RuleSetsTreeResponse,
        RuleView, RuleWarningCode,
    },
};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EntryOrder {
    Effective { index: usize },
    Inactive,
}

/// Captured together by the database actor after pending capture writes commit.
#[derive(Debug)]
pub struct ReadInputs {
    pub snapshot: Arc<RuleSnapshot>,
    pub metadata_version: i64,
}
/// Read work decoded before admission to the database channel.
#[derive(Debug, Clone)]
pub enum ReadRequest {
    Tree(RuleSetsTreeRequest),
    Get(RuleSetsGetRequest),
    Export(wire::rules::RulesTextExportRequest),
}
/// Typed response bodies for rule read operations.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum ReadResponse {
    Tree(RuleSetsTreeResponse),
    Get(RuleSetsGetResponse),
    Export(wire::rules::RulesTextExportResponse),
}
impl ReadRequest {
    pub fn decode(op: wire::Op, body: serde_json::Value) -> Result<Self, serde_json::Error> {
        match op {
            wire::Op::RulesTextExport => serde_json::from_value(body).map(Self::Export),
            wire::Op::RuleSetsTree => serde_json::from_value(body).map(Self::Tree),
            wire::Op::RuleSetsGet => serde_json::from_value(body).map(Self::Get),
            _ => Err(<serde_json::Error as serde::de::Error>::custom(
                "operation has no rule read decoder",
            )),
        }
    }
    pub fn execute(self, inputs: ReadInputs) -> Result<ReadResponse, ProtocolError> {
        let versions = inputs.versions();
        match self {
            Self::Export(request) => inputs.export(request, versions).map(ReadResponse::Export),
            Self::Tree(request) => inputs.tree(request, versions).map(ReadResponse::Tree),
            Self::Get(request) => inputs.contents(request, versions).map(ReadResponse::Get),
        }
    }
}
impl ReadInputs {
    pub fn versions(&self) -> wire::query::QueryVersions {
        let sets: Vec<_> = self.snapshot.state().sets.iter().map(|item| {
            let revisions: Vec<_> = item.1.versions.values().map(|revision| serde_json::json!({
                "version": revision.version, "content": revision.content, "header": revision.header,
                "parent_version": revision.parent_version, "note": revision.note,
                "created_utc_ms": revision.created_utc_ms,
            })).collect();
            serde_json::json!({
                "key": item.0.as_str(), "header": item.1.current.set.header,
                "version": item.1.current.version,
                "enabled": item.1.current.enabled == domain::Enablement::Enabled,
                "deleted": item.1.deletion == RuleSetDeletion::Deleted,
                "sibling_order": item.1.current.sibling_order,
                "builtin_revision": item.1.builtin_revision,
                "source": match item.1.origin { domain::RuleOrigin::Builtin => RuleSetSource::Builtin, domain::RuleOrigin::User => RuleSetSource::User },
                "revisions": revisions,
            })
        }).collect();
        let encoded = serde_json::json!({"semantics": "rule-reads.v1", "metadata": self.metadata_version, "sets": sets});
        wire::query::QueryVersions(domain::ContentHash::of(&encoded.to_string()).to_string())
    }
    fn export(
        &self,
        request: wire::rules::RulesTextExportRequest,
        versions: wire::query::QueryVersions,
    ) -> Result<wire::rules::RulesTextExportResponse, ProtocolError> {
        let key: domain::RuleSetKey = request
            .key
            .parse()
            .map_err(|_| ProtocolError::new(ErrorKind::BadRequest))?;
        let missing = || {
            ProtocolError::new(ErrorKind::RuleSetNotFound {
                key: request.key.clone(),
            })
        };
        let set = self.snapshot.state().sets.get(&key).ok_or_else(missing)?;
        if set.deletion == RuleSetDeletion::Deleted {
            return Err(missing());
        }
        let text = set.current.set.canonical_text();
        if text.len() > wire::rules::MAX_RULE_TEXT_BYTES {
            return Err(ProtocolError::new(ErrorKind::BadRequest));
        }
        let response = wire::rules::RulesTextExportResponse { text, versions };
        if JsonBytes::measure(&response).map_err(|_| Self::internal())? > QUERY_MAX_RESPONSE_BYTES {
            return Err(Self::internal());
        }
        Ok(response)
    }
    fn kind(kind: RuleKind) -> domain::RuleKind {
        match kind {
            RuleKind::Classification => domain::RuleKind::Classification,
            RuleKind::Extraction => domain::RuleKind::Extraction,
            RuleKind::Privacy => domain::RuleKind::Privacy,
            RuleKind::PolicyCheck => domain::RuleKind::PolicyCheck,
        }
    }
    fn tree(
        &self,
        request: RuleSetsTreeRequest,
        versions: wire::query::QueryVersions,
    ) -> Result<RuleSetsTreeResponse, ProtocolError> {
        let resolution = self
            .snapshot
            .resolution(Self::kind(request.kind))
            .ok_or_else(Self::internal)?;
        let truncated = resolution.nodes.len() > wire::rules::RULE_SETS_TREE_MAX_NODES;
        let mut nodes = Vec::with_capacity(
            resolution
                .nodes
                .len()
                .min(wire::rules::RULE_SETS_TREE_MAX_NODES),
        );
        for node in resolution
            .nodes
            .iter()
            .take(wire::rules::RULE_SETS_TREE_MAX_NODES)
        {
            let key = node.key.parse().map_err(|_| Self::internal())?;
            let set = &self.snapshot.state().sets[&key];
            let content = &set.current.set.content;
            let mut warnings: Vec<_> = resolution
                .overlay_warnings
                .iter()
                .filter(|warning| warning.key == node.key)
                .map(|warning| RuleSetWarning {
                    code: if warning.code == domain::DiagnosticCode::Conflict {
                        RuleWarningCode::Conflict
                    } else {
                        RuleWarningCode::TargetDeleted
                    },
                    target: warning.target.clone(),
                })
                .collect();
            warnings.sort_by(|left, right| {
                left.target
                    .cmp(&right.target)
                    .then_with(|| left.code.cmp(&right.code))
            });
            warnings.dedup();
            nodes.push(RuleSetNode {
                key: node.key.clone(),
                name: set.current.set.header.name.clone(),
                parent: set.current.set.header.parent.clone(),
                version: set.current.version,
                enabled: node.enabled == domain::Enablement::Enabled,
                sibling_order: set.current.sibling_order,
                source: match set.origin {
                    domain::RuleOrigin::Builtin => RuleSetSource::Builtin,
                    domain::RuleOrigin::User => RuleSetSource::User,
                },
                counts: RuleSetCounts {
                    added: content.rule.len(),
                    overridden: content.r#override.len(),
                    disabled: content.disable.len(),
                },
                warnings,
            });
        }
        let response = RuleSetsTreeResponse {
            kind: request.kind,
            effective_version: resolution.effective.version_hash.to_string(),
            nodes,
            versions,
            truncated,
        };
        fit_single_list(
            response,
            QUERY_MAX_RESPONSE_BYTES,
            |r| &mut r.nodes,
            |r| r.truncated = true,
        )
        .map_err(|_| Self::internal())
    }
    fn contents(
        &self,
        request: RuleSetsGetRequest,
        versions: wire::query::QueryVersions,
    ) -> Result<RuleSetsGetResponse, ProtocolError> {
        let key: domain::RuleSetKey = request
            .key
            .parse()
            .map_err(|_| ProtocolError::new(ErrorKind::BadRequest))?;
        let missing = || {
            ProtocolError::new(ErrorKind::RuleSetNotFound {
                key: request.key.clone(),
            })
        };
        let set = self.snapshot.state().sets.get(&key).ok_or_else(missing)?;
        if set.deletion == RuleSetDeletion::Deleted {
            return Err(missing());
        }
        let version = set.current.version;
        let revision = set.versions.get(&version).ok_or_else(missing)?;
        let kind = set.current.set.header.kind;
        let resolution = self.snapshot.resolution(kind).ok_or_else(Self::internal)?;
        let root = self.root(&request.key)?;
        let mut entries = Vec::new();
        for entry in &resolution.entries {
            let included = match request.view {
                RuleView::Own => entry.key == request.key,
                RuleView::Effective => self.root(&entry.key)? == root,
            };
            if included {
                entries.push(entry);
            }
        }
        if request.view == RuleView::Effective {
            entries.sort_by_key(|entry| {
                entry
                    .effective_order
                    .map_or(EntryOrder::Inactive, |index| EntryOrder::Effective {
                        index,
                    })
            });
        }
        let truncated = entries.len() > wire::rules::RULE_SETS_GET_MAX_ENTRIES;
        let entries = entries
            .into_iter()
            .take(wire::rules::RULE_SETS_GET_MAX_ENTRIES)
            .map(|entry| self.entry(entry))
            .collect::<Result<Vec<_>, _>>()?;
        let response = RuleSetsGetResponse {
            key: request.key,
            name: set.current.set.header.name.clone(),
            version,
            parent_version: revision.parent_version,
            entries,
            versions,
            truncated,
        };
        fit_single_list(
            response,
            QUERY_MAX_RESPONSE_BYTES,
            |r| &mut r.entries,
            |r| r.truncated = true,
        )
        .map_err(|_| Self::internal())
    }
    fn root(&self, key: &str) -> Result<String, ProtocolError> {
        let mut key: domain::RuleSetKey = key.parse().map_err(|_| Self::internal())?;
        let mut visited = BTreeSet::new();
        loop {
            if !visited.insert(key.clone()) {
                return Err(Self::internal());
            }
            let set = self
                .snapshot
                .state()
                .sets
                .get(&key)
                .ok_or_else(Self::internal)?;
            match &set.current.set.header.parent {
                Some(parent) => key = parent.parse().map_err(|_| Self::internal())?,
                None => return Ok(key.to_string()),
            }
        }
    }
    fn entry(&self, entry: &domain::ResolvedEntry) -> Result<RuleSetEntry, ProtocolError> {
        let key = entry.key.parse().map_err(|_| Self::internal())?;
        let content = &self
            .snapshot
            .state()
            .sets
            .get(&key)
            .ok_or_else(Self::internal)?
            .current
            .set
            .content;
        let mut fields = Self::entry_content(content, entry.position)?;
        if let domain::EntryPosition::Disable(index) = entry.position {
            let target = &content.disable[index].target;
            // Provenance runs from the base definition through ancestor replacements.
            let original = entry
                .provenance
                .iter()
                .rev()
                .filter(|source| source.key != entry.key)
                .find_map(|source| {
                    let key: domain::RuleSetKey = source.key.parse().ok()?;
                    let content = &self.snapshot.state().sets.get(&key)?.current.set.content;
                    let position = content
                        .r#override
                        .iter()
                        .position(|item| &item.target == target)
                        .map(domain::EntryPosition::Override)
                        .or_else(|| {
                            content
                                .rule
                                .iter()
                                .position(|item| item.id == source.id)
                                .map(domain::EntryPosition::Rule)
                        })?;
                    Some(Self::entry_content(content, position))
                });
            if let Some(original) = original {
                let original = original?;
                fields.r#match = original.r#match;
                fields.when = original.when;
                fields.app = original.app;
                fields.pattern = original.pattern;
            }
        }
        let result = RuleSetEntry {
            entry_kind: match entry.position {
                domain::EntryPosition::Rule(_) => wire::rules::RuleEntryKind::Rule,
                domain::EntryPosition::Override(_) => wire::rules::RuleEntryKind::Override,
                domain::EntryPosition::Disable(_) => wire::rules::RuleEntryKind::Disable,
            },
            content: fields,
            provenance: entry
                .provenance
                .iter()
                .map(|source| wire::rules::RuleProvenance {
                    key: source.key.clone(),
                    version: source.version,
                    id: source.id.clone(),
                })
                .collect(),
            state: match entry.state {
                domain::ResolvedEntryState::Effective => wire::rules::RuleEntryState::Effective,
                domain::ResolvedEntryState::Disabled => wire::rules::RuleEntryState::Disabled,
                domain::ResolvedEntryState::Overridden => wire::rules::RuleEntryState::Overridden,
                domain::ResolvedEntryState::TargetMissing => {
                    wire::rules::RuleEntryState::TargetMissing
                }
            },
        };
        if JsonBytes::measure(&result).map_err(|_| Self::internal())? > domain::MAX_ENTRY_BYTES {
            return Err(Self::internal());
        }
        Ok(result)
    }
    fn entry_content(
        content: &domain::Content,
        position: domain::EntryPosition,
    ) -> Result<wire::rules::RuleEntryContent, ProtocolError> {
        let (rule, mut fields) = match position {
            domain::EntryPosition::Rule(index) => (
                &content.rule[index],
                wire::rules::RuleEntryContent {
                    id: Some(content.rule[index].id.clone()),
                    ..Default::default()
                },
            ),
            domain::EntryPosition::Override(index) => (
                &content.r#override[index].rule,
                wire::rules::RuleEntryContent {
                    target: Some(content.r#override[index].target.clone()),
                    ..Default::default()
                },
            ),
            domain::EntryPosition::Disable(index) => {
                let entry = &content.disable[index];
                return Ok(wire::rules::RuleEntryContent {
                    target: Some(entry.target.clone()),
                    reason: entry.reason.clone(),
                    ..Default::default()
                });
            }
        };
        fields.label = rule.label.clone();
        fields.priority = Some(rule.priority);
        if let Some(builtin) = &rule.builtin {
            fields.detector = builtin.detector.clone();
            fields.languages = (!builtin.languages.is_empty()).then(|| builtin.languages.clone());
            fields.verified = builtin.verified;
            fields.label_key = builtin.label_key.clone();
        }
        match &rule.body {
            domain::RuleBody::Precedent { caps, mode, when } => {
                fields.r#match = Some(rule_match(*mode));
                fields.when = (!when.is_empty()).then(|| rule_conditions(when));
                fields.caps =
                    caps.filter(|caps| !caps.is_empty())
                        .map(|caps| wire::selfreg::PrecedentCaps {
                            continuous_ms: caps.continuous_ms,
                            cumulative_ms: caps.cumulative_ms,
                        });
            }
            domain::RuleBody::PolicyCheck {
                predicate,
                mode,
                when,
            } => {
                fields.r#match = Some(rule_match(*mode));
                fields.when = (!when.is_empty()).then(|| rule_conditions(when));
                fields.predicate = Some(policy_predicate(predicate));
            }
            domain::RuleBody::Classification {
                category,
                mode,
                when,
            } => {
                fields.category = Some(category.uuid.0.parse().map_err(|_| Self::internal())?);
                fields.r#match = Some(rule_match(*mode));
                fields.when = Some(rule_conditions(when));
            }
            domain::RuleBody::Extraction { app, pattern } => {
                fields.app = Some(wire::rules::RuleApp::Conditions(rule_conditions(app)));
                fields.pattern = Some(pattern.clone());
            }
            domain::RuleBody::Privacy { action, mode, when } => {
                fields.r#match = Some(rule_match(*mode));
                fields.when = Some(rule_conditions(when));
                fields.app = Some(wire::rules::RuleApp::Action(rule_action(action.app)));
                fields.window_title = Some(rule_action(action.window_title));
                fields.web = Some(match action.web {
                    domain::WebAction::Full => wire::rules::RuleWebAction::Full,
                    domain::WebAction::DomainOnly => wire::rules::RuleWebAction::DomainOnly,
                    domain::WebAction::None => wire::rules::RuleWebAction::None,
                });
            }
        }
        Ok(fields)
    }
    fn internal() -> ProtocolError {
        ProtocolError::new(ErrorKind::Internal)
    }
}

fn rule_match(mode: domain::MatchMode) -> wire::rules::RuleMatch {
    match mode {
        domain::MatchMode::All => wire::rules::RuleMatch::All,
        domain::MatchMode::Any => wire::rules::RuleMatch::Any,
    }
}

fn rule_action(action: domain::Action) -> wire::rules::RuleAction {
    match action {
        domain::Action::Keep => wire::rules::RuleAction::Keep,
        domain::Action::Drop => wire::rules::RuleAction::Drop,
    }
}

fn rule_conditions(conditions: &[domain::Condition]) -> Vec<wire::rules::RuleCondition> {
    conditions
        .iter()
        .map(|condition| wire::rules::RuleCondition {
            field: condition.field,
            op: condition.op,
            value: condition.value.clone(),
            case_sensitive: condition.case == domain::CaseSensitivity::Sensitive,
            negate: condition.negate,
        })
        .collect()
}

fn policy_predicate(predicate: &domain::registry::PolicyPredicate) -> wire::rules::PolicyPredicate {
    use domain::registry::{ActiveEdge, PolicyPredicate, TimeComparison};
    match predicate {
        PolicyPredicate::DurationLimit {
            start,
            end,
            max_duration_ms,
        } => wire::rules::PolicyPredicate::DurationLimit {
            start: start.clone(),
            end: end.clone(),
            max_duration_ms: *max_duration_ms,
        },
        PolicyPredicate::AnchorAbsence {
            anchor,
            within_minutes,
        } => wire::rules::PolicyPredicate::AnchorAbsence {
            anchor: anchor.clone(),
            within_minutes: *within_minutes,
        },
        PolicyPredicate::ActiveTime {
            edge,
            comparison,
            time,
        } => wire::rules::PolicyPredicate::ActiveTime {
            edge: match edge {
                ActiveEdge::First => wire::rules::ActiveEdge::First,
                ActiveEdge::Last => wire::rules::ActiveEdge::Last,
            },
            comparison: match comparison {
                TimeComparison::Before => wire::rules::TimeComparison::Before,
                TimeComparison::After => wire::rules::TimeComparison::After,
            },
            time: time.clone(),
        },
    }
}

#[cfg(test)]
mod tests;
