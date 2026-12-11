//! Typed rule mutations executed by the database actor's registry writer.

use super::{
    read::ReadInputs,
    registry::{RegistryShell, RunRegistryCommandError},
};
use crate::error::{DataError, DataErrorKind};
use crate::{store::Store, store::diagnostics::WriteFailure};
use quartz_domain::{
    capture::UtcInstant,
    rules::{
        self as domain,
        registry::{
            BuildRuleSnapshotError, DecideRegistryCommandError, RegistryCommand, RuleSetDeletion,
        },
    },
};
use quartz_schema as wire;
use quartz_types::BUILTIN_RULE_SET_KEY_PREFIX;

#[derive(Clone)]
pub enum RuleMutation {
    Edit(wire::rules::RuleSetsEditRequest),
    Import(wire::rules::RuleSetsEditRequest),
    CreateMcp(wire::rules::RuleSetsEditRequest),
    SetEnabled(wire::rules::RuleSetsSetEnabledRequest),
    Delete(wire::rules::RuleSetsDeleteRequest),
}
impl std::fmt::Debug for RuleMutation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self {
            Self::Edit(_) => "Edit",
            Self::Import(_) => "Import",
            Self::CreateMcp(_) => "CreateMcp",
            Self::SetEnabled(_) => "SetEnabled",
            Self::Delete(_) => "Delete",
        };
        f.debug_struct("RuleMutation")
            .field("kind", &kind)
            .finish_non_exhaustive()
    }
}
enum TargetAccess<'registry> {
    Write,
    Validate(&'registry RegistryShell),
}
struct PreparedMutation {
    command: RegistryCommand,
    targets: MutationTargets,
}
struct MutationTargets {
    max_response_bytes: usize,
    keys: Vec<domain::RuleSetKey>,
}
impl From<wire::rules::RulePreviewMutation> for RuleMutation {
    fn from(mutation: wire::rules::RulePreviewMutation) -> Self {
        match mutation {
            wire::rules::RulePreviewMutation::Edit(request) => Self::Edit(request),
            wire::rules::RulePreviewMutation::Import(request) => Self::Import(request),
            wire::rules::RulePreviewMutation::SetEnabled(request) => Self::SetEnabled(request),
            wire::rules::RulePreviewMutation::Delete(request) => Self::Delete(request),
        }
    }
}
impl RuleMutation {
    pub(crate) fn target_key(&self) -> Result<&str, DataError> {
        match self {
            Self::Edit(request) | Self::Import(request) | Self::CreateMcp(request) => {
                Ok(&request.key)
            }
            Self::SetEnabled(request) => Ok(&request.key),
            Self::Delete(request) => Ok(&request.key),
        }
    }

    pub fn execute(
        self,
        registry: &mut RegistryShell,
        store: &mut Store,
        now: UtcInstant,
        max_response_bytes: usize,
    ) -> Result<wire::rules::RuleSetsWriteResponse, DataError> {
        let prepared = self.prepare(TargetAccess::Write, max_response_bytes)?;
        prepared.targets.check_response_budget()?;
        // Read fallible response dependencies before committing.
        let metadata_version = store
            .rule_read_metadata()
            .map_err(|error| WriteFailure::setting(&error).into_data_error())?;
        let plan = registry
            .prepare_ipc(prepared.command)
            .map_err(|error| prepared.targets.targets_error(error))?;
        let executed = store
            .rule_transaction(|transaction| plan.execute(transaction, now))
            .map_err(|source| {
                prepared
                    .targets
                    .targets_error(RunRegistryCommandError::Persist { source })
            })?;
        let result = executed
            .publish()
            .map_err(|error| prepared.targets.targets_error(error))?;
        let snapshot = registry.snapshots().load();
        debug_assert_eq!(result.reply.epoch, snapshot.epoch());
        let sets = prepared
            .targets
            .keys
            .iter()
            .map(|key| {
                let entry = snapshot.state().sets().get(key).expect("retained rule set");
                wire::rules::MutatedRuleSet {
                    key: key.to_string(),
                    version: entry.current.version,
                    deleted: entry.deletion == RuleSetDeletion::Deleted,
                }
            })
            .collect();
        let versions = ReadInputs {
            snapshot,
            metadata_version,
        }
        .versions();
        Ok(wire::rules::RuleSetsWriteResponse { sets, versions })
    }
    pub fn validate(
        request: wire::rules::RulesTextValidateRequest,
        registry: &RegistryShell,
        max_response_bytes: usize,
    ) -> Result<wire::rules::RulesTextValidateResponse, DataError> {
        let builtin = request.key.starts_with(BUILTIN_RULE_SET_KEY_PREFIX);
        let mutation = Self::Edit(wire::rules::RuleSetsEditRequest {
            key: request.key,
            base_version: request.base_version,
            text: request.text,
        });
        let result = if builtin {
            let prepared =
                mutation.prepare(TargetAccess::Validate(registry), max_response_bytes)?;
            registry
                .validate(prepared.command)
                .map_err(|error| prepared.targets.targets_error(error))
        } else {
            mutation.draft(registry, max_response_bytes).map(|_| ())
        };
        match result {
            Ok(()) => Ok(wire::rules::RulesTextValidateResponse {
                valid: true,
                diagnostics: Vec::new(),
                truncated: false,
            }),
            Err(DataError {
                kind:
                    DataErrorKind::RuleValidationFailed {
                        diagnostics,
                        truncated,
                    },
                ..
            }) => Ok(wire::rules::RulesTextValidateResponse {
                valid: false,
                diagnostics,
                truncated,
            }),
            Err(error) => Err(error),
        }
    }
    pub(crate) fn draft(
        self,
        registry: &RegistryShell,
        max_response_bytes: usize,
    ) -> Result<std::sync::Arc<domain::registry::RuleSnapshot>, DataError> {
        let prepared = self.prepare(TargetAccess::Write, max_response_bytes)?;
        prepared.targets.check_response_budget()?;
        registry
            .draft(prepared.command)
            .map_err(|error| prepared.targets.targets_error(error))
    }
    fn prepare(
        self,
        access: TargetAccess<'_>,
        max_response_bytes: usize,
    ) -> Result<PreparedMutation, DataError> {
        let mut keys = Vec::new();
        let command = match self {
            Self::Edit(request) | Self::Import(request) => {
                let key = Self::key(request.key)?;
                keys.push(key.clone());
                RegistryCommand::Apply {
                    key,
                    file: "ipc-rule-set.toml".into(),
                    text: request.text,
                    base_version: request.base_version,
                }
            }
            Self::CreateMcp(request) => {
                if request.base_version != 0 {
                    return Err(DataError::new(DataErrorKind::Forbidden));
                }
                let key = Self::key(request.key)?;
                keys.push(key.clone());
                RegistryCommand::CreateMcpDraft {
                    key,
                    file: "ipc-rule-set.toml".into(),
                    text: request.text,
                }
            }
            Self::SetEnabled(request) => {
                let key = Self::key(request.key)?;
                keys.push(key.clone());
                RegistryCommand::Toggle {
                    key,
                    base_version: request.base_version.get(),
                    enabled: if request.enabled {
                        domain::Enablement::Enabled
                    } else {
                        domain::Enablement::Disabled
                    },
                }
            }
            Self::Delete(request) => {
                let key = Self::key(request.key)?;
                keys.push(key.clone());
                RegistryCommand::Delete {
                    key,
                    base_version: request.base_version.get(),
                }
            }
        };
        keys.sort();
        if keys.is_empty() {
            return Err(DataError::new(DataErrorKind::BadRequest));
        }
        if let Some(key) = keys
            .iter()
            .find(|key| key.as_str().starts_with(BUILTIN_RULE_SET_KEY_PREFIX))
            && !matches!(access, TargetAccess::Validate(registry) if registry.rule_origin(key) == Some(domain::RuleOrigin::Builtin))
        {
            return Err(DataError::new(DataErrorKind::RuleSetReadOnly {
                key: key.to_string(),
            }));
        }
        if let RegistryCommand::Apply { text, .. } = &command
            && text.len() > wire::rules::MAX_RULE_TEXT_BYTES
        {
            return Err(DataError::new(DataErrorKind::BadRequest));
        }
        Ok(PreparedMutation {
            command,
            targets: MutationTargets {
                keys,
                max_response_bytes,
            },
        })
    }
    fn key(key: String) -> Result<domain::RuleSetKey, DataError> {
        let key: domain::RuleSetKey = key
            .parse()
            .map_err(|_| DataError::new(DataErrorKind::BadRequest))?;
        Ok(key)
    }
}
impl MutationTargets {
    fn check_response_budget(&self) -> Result<(), DataError> {
        // Reserve the largest u32 revisions and the longer deletion flag before any write.
        let response = wire::rules::RuleSetsWriteResponse {
            sets: self
                .keys
                .iter()
                .map(|key| wire::rules::MutatedRuleSet {
                    key: key.to_string(),
                    version: u32::MAX,
                    deleted: false,
                })
                .collect(),
            versions: wire::query::QueryVersions(domain::ContentHash::of("").to_string()),
        };
        if serde_json::to_vec(&response)
            .map_err(|_| DataError::new(DataErrorKind::Internal))?
            .len()
            > self.max_response_bytes
        {
            return Err(DataError::new(DataErrorKind::BadRequest));
        }
        Ok(())
    }
    fn targets_error(&self, error: RunRegistryCommandError) -> DataError {
        let key = self
            .keys
            .first()
            .expect("prepared mutation has targets")
            .to_string();
        let kind = match error {
            RunRegistryCommandError::TextTooLarge => DataErrorKind::BadRequest,
            RunRegistryCommandError::Persist { source } => {
                return WriteFailure::rule_persist(&source).into_data_error();
            }
            RunRegistryCommandError::Commit { source } => {
                return WriteFailure::rule_commit(&source).into_data_error();
            }
            RunRegistryCommandError::Decide { source } => match source {
                DecideRegistryCommandError::Stale {
                    key,
                    current_version,
                    ..
                } => DataErrorKind::RuleSetStale {
                    key: key.to_string(),
                    current_version: wire::RuleSetVersion(current_version.unwrap_or(0)),
                },
                DecideRegistryCommandError::ReservedSet { key } => DataErrorKind::RuleSetReadOnly {
                    key: key.to_string(),
                },
                DecideRegistryCommandError::HasChildren => {
                    DataErrorKind::RuleSetHasChildren { key }
                }
                DecideRegistryCommandError::ChangeRuleKind => DataErrorKind::RuleSetIdentity {
                    key,
                    field: wire::rules::RuleSetIdentityField::Kind,
                },
                DecideRegistryCommandError::MissingSet
                | DecideRegistryCommandError::MissingRevision => {
                    DataErrorKind::RuleSetNotFound { key }
                }
                DecideRegistryCommandError::RevisionOverflow
                | DecideRegistryCommandError::EpochOverflow
                | DecideRegistryCommandError::SiblingOrderOverflow { .. } => {
                    DataErrorKind::VersionExhausted
                }
                DecideRegistryCommandError::Parse { source } => {
                    return super::diagnostic::Diagnostics::error(
                        source.diagnostics(),
                        self.max_response_bytes,
                    );
                }
                DecideRegistryCommandError::Snapshot {
                    source: BuildRuleSnapshotError::Tree { diagnostics },
                } => {
                    return super::diagnostic::Diagnostics::tree(
                        &diagnostics,
                        &self.keys,
                        self.max_response_bytes,
                    );
                }
                DecideRegistryCommandError::Snapshot {
                    source:
                        BuildRuleSnapshotError::Compile { source, .. }
                        | BuildRuleSnapshotError::Effective { source },
                } => {
                    let code = match source {
                        domain::CompileRulesError::Regex { .. } => domain::DiagnosticCode::Regex,
                        domain::CompileRulesError::Domain { .. } => domain::DiagnosticCode::Value,
                        domain::CompileRulesError::KindMismatch => domain::DiagnosticCode::Set,
                    };
                    DataErrorKind::RuleValidationFailed {
                        diagnostics: vec![wire::rules::RuleDiagnostic {
                            code: code.as_str().into(),
                            path: String::new(),
                            location: None,
                            params: Default::default(),
                        }],
                        truncated: false,
                    }
                }
                DecideRegistryCommandError::Snapshot { source } => {
                    return WriteFailure::rule_snapshot(&source).into_data_error();
                }
                // The key names the edited set; a different header key would silently fork it.
                DecideRegistryCommandError::IdentityMismatch => {
                    DataErrorKind::RuleValidationFailed {
                        diagnostics: vec![wire::rules::RuleDiagnostic {
                            code: domain::DiagnosticCode::Set.as_str().into(),
                            path: "set.key".into(),
                            location: None,
                            params: [
                                ("reason".to_owned(), "key_changed".to_owned()),
                                ("key".to_owned(), key),
                            ]
                            .into(),
                        }],
                        truncated: false,
                    }
                }
                DecideRegistryCommandError::DisallowedRuleKind => DataErrorKind::Forbidden,
                DecideRegistryCommandError::Identity { .. }
                | DecideRegistryCommandError::RevisionConflict
                | DecideRegistryCommandError::InvalidBuiltin => DataErrorKind::BadRequest,
            },
        };
        DataError::new(kind)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek};
    #[test]
    fn caller_budget_rejects_mutations_before_persistence_or_publication() {
        let mut fixture = ValidationFixture::new();
        let before = fixture.registry.snapshots().load();
        let mutation = RuleMutation::Edit(wire::rules::RuleSetsEditRequest {
            key: "user.budget".into(),
            base_version: 0,
            text: "format='quartz-rules/1'\n[set]\nkey='user.budget'\nkind='classification'\nname='Budget'\n".into(),
        });
        assert_eq!(
            mutation
                .clone()
                .draft(&fixture.registry, 0)
                .expect_err("draft budget")
                .kind,
            DataErrorKind::BadRequest
        );
        assert_eq!(
            mutation
                .execute(
                    &mut fixture.registry,
                    &mut fixture.store,
                    UtcInstant::try_from(0).expect("UTC"),
                    0
                )
                .expect_err("write budget")
                .kind,
            DataErrorKind::BadRequest
        );
        fixture.assert_unchanged(&before);
    }
    #[test]
    fn caller_budget_truncates_diagnostics_at_the_encoded_byte_boundary() {
        let diagnostic = |path: &str| domain::Diagnostic {
            code: domain::DiagnosticCode::Target,
            set_key: "user.budget".into(),
            path: path.into(),
            location: domain::SourceLocation::database(&"user.budget".parse().expect("key"), 1),
            message: "private rule text".into(),
        };
        let diagnostics = [diagnostic("rule[0].目标\""), diagnostic("rule[1].target")];
        let full = super::super::diagnostic::Diagnostics::error(
            &diagnostics,
            crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
        );
        let DataErrorKind::RuleValidationFailed {
            diagnostics: full,
            truncated: false,
        } = full.kind
        else {
            panic!("full diagnostics");
        };
        let first = full.first().expect("first diagnostic");
        let budget = crate::budget::JsonBytes::measure(&serde_json::json!({"code":"rule_validation_failed", "diagnostics":[first], "truncated":false})).expect("error JSON");
        let bounded = super::super::diagnostic::Diagnostics::error(&diagnostics, budget);
        let DataErrorKind::RuleValidationFailed {
            diagnostics: bounded,
            truncated,
        } = bounded.kind
        else {
            panic!("bounded diagnostics");
        };
        assert!(truncated);
        assert_eq!(bounded, vec![first.clone()]);
        let shorter = super::super::diagnostic::Diagnostics::error(&diagnostics, budget - 1);
        let DataErrorKind::RuleValidationFailed {
            diagnostics: shorter,
            truncated,
        } = shorter.kind
        else {
            panic!("shorter diagnostics");
        };
        assert!(truncated);
        assert!(shorter.is_empty());
    }
    #[test]
    fn database_diagnostics_have_no_source_coordinates() {
        let diagnostic = domain::Diagnostic {
            code: domain::DiagnosticCode::Target,
            set_key: "user.test".into(),
            path: "override[0].target".into(),
            location: domain::SourceLocation::database(&"user.test".parse().expect("key"), 1),
            message: "private rule text".into(),
        };
        let error = super::super::diagnostic::Diagnostics::error(
            &[diagnostic],
            crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
        );
        let DataErrorKind::RuleValidationFailed { diagnostics, .. } = error.kind else {
            panic!("validation error");
        };
        assert!(diagnostics.first().expect("diagnostic").location.is_none());
    }
    #[test]
    fn unsupported_classification_fields_carry_a_localizable_reason() {
        let diagnostic = |message: &str| domain::Diagnostic {
            code: domain::DiagnosticCode::Field,
            set_key: "user.test".into(),
            path: "rule[0].when[0].field".into(),
            location: domain::SourceLocation::database(&"user.test".parse().expect("key"), 1),
            message: message.into(),
        };
        let error = super::super::diagnostic::Diagnostics::error(
            &[
                diagnostic(domain::UNSUPPORTED_CLASSIFICATION_FIELD),
                diagnostic("unknown or unavailable field"),
            ],
            crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
        );
        let DataErrorKind::RuleValidationFailed { diagnostics, .. } = error.kind else {
            panic!("validation error");
        };
        assert_eq!(
            diagnostics
                .first()
                .expect("first diagnostic")
                .params
                .get("reason")
                .map(String::as_str),
            Some("unsupported_in_classification")
        );
        assert!(
            diagnostics
                .get(1)
                .expect("second diagnostic")
                .params
                .is_empty()
        );
    }
    #[test]
    fn internal_rule_failures_log_only_typed_causes() {
        use crate::store::rules::ExecuteRuleWritesError;
        use domain::registry::CommitRuleDecisionError;
        let targets = MutationTargets {
            max_response_bytes: crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
            keys: vec!["user.private-marker".parse().expect("key")],
        };
        let invalid_key = || "INVALID!".parse::<domain::RuleSetKey>().expect_err("key");
        let failures = [
            RunRegistryCommandError::Persist {
                source: ExecuteRuleWritesError::Database {
                    source: diesel::result::Error::DatabaseError(
                        diesel::result::DatabaseErrorKind::Unknown,
                        Box::new(String::from("private-marker raw database message")),
                    ),
                },
            },
            RunRegistryCommandError::Persist {
                source: ExecuteRuleWritesError::PreconditionMismatch {
                    key: "user.private-marker".parse().expect("key"),
                },
            },
            RunRegistryCommandError::Commit {
                source: CommitRuleDecisionError::StaleEpoch {
                    expected: domain::registry::SnapshotEpoch::initial(),
                    current: domain::registry::SnapshotEpoch::initial()
                        .next()
                        .expect("next epoch"),
                },
            },
            RunRegistryCommandError::Decide {
                source: DecideRegistryCommandError::Snapshot {
                    source: BuildRuleSnapshotError::Identity {
                        source: invalid_key(),
                    },
                },
            },
        ];
        let mut log = tempfile::tempfile().expect("safe log");
        let subscriber = tracing::Dispatch::new(
            tracing_subscriber::fmt()
                .without_time()
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(log.try_clone().expect("log writer")))
                .finish(),
        );
        for failure in failures {
            let error =
                tracing::dispatcher::with_default(&subscriber, || targets.targets_error(failure));
            assert_eq!(error.kind, DataErrorKind::Internal);
        }
        log.rewind().expect("rewind");
        let mut text = String::new();
        log.read_to_string(&mut text).expect("log");
        assert_eq!(
            text.lines().count(),
            4,
            "one typed diagnostic per failure: {text}"
        );
        assert!(text.contains("Database"));
        assert!(!text.contains("private-marker"));
    }
    use super::test_support::ValidationFixture;
    #[test]
    fn generic_policy_checks_can_be_created_and_edited_through_the_three_phases() {
        let mut fixture = ValidationFixture::new();
        let text = "format='quartz-rules/1'\n[set]\nkey='user.policy'\nkind='policy_check'\nname='First activity'\n[[rule]]\nid='first'\nlabel='First activity'\npredicate={kind='active_time',edge='first',comparison='before',time='09:00'}\n";
        let before = fixture.registry.snapshots().load();
        fixture.edit("user.policy", 0, text);
        let first = fixture.registry.snapshots().load();
        assert_eq!(
            first
                .state()
                .sets()
                .get(&"user.policy".parse().expect("key"))
                .expect("retained rule set")
                .current
                .version,
            1
        );
        fixture.edit("user.policy", 1, &text.replace("09:00", "10:00"));
        let second = fixture.registry.snapshots().load();
        let key: domain::RuleSetKey = "user.policy".parse().expect("key");
        assert_eq!(
            second
                .state()
                .sets()
                .get(&key)
                .expect("retained rule set")
                .current
                .version,
            2
        );
        assert_eq!(
            second
                .state()
                .sets()
                .get(&key)
                .expect("retained rule set")
                .current
                .set
                .header
                .kind,
            domain::RuleKind::PolicyCheck
        );
        assert_ne!(
            first.family_hash(domain::RuleKind::PolicyCheck),
            second.family_hash(domain::RuleKind::PolicyCheck)
        );
        assert_eq!(second.hashes(), before.hashes());
        let stored = fixture
            .store
            .rule_sets()
            .load()
            .expect("stored policy checks");
        assert_eq!(
            stored
                .sets()
                .get(&key)
                .expect("retained rule set")
                .current
                .version,
            2
        );
        assert_eq!(
            stored
                .sets()
                .get(&key)
                .expect("retained rule set")
                .versions
                .len(),
            2
        );
    }

    #[test]
    fn validation_keeps_edit_preconditions_and_never_changes_persisted_or_published_state() {
        let mut fixture = ValidationFixture::new();
        let text = "format='quartz-rules/1'\n[set]\nkey='user.draft'\nkind='classification'\nname='Draft'\n";
        let before = fixture.store.rule_sets().load().expect("stored state");
        let snapshot = fixture.registry.snapshots().load();
        assert!(
            fixture
                .validate("user.draft", 0, text)
                .expect("valid draft")
                .valid
        );
        assert!(std::sync::Arc::ptr_eq(
            &snapshot,
            &fixture.registry.snapshots().load()
        ));
        let after = fixture
            .store
            .rule_sets()
            .load()
            .expect("unchanged database");
        assert_eq!(before.sets().len(), after.sets().len());
        for (key, entry) in before.sets() {
            assert_eq!(
                entry.versions,
                after.sets().get(key).expect("retained rule set").versions
            );
        }
        assert!(
            fixture
                .validate(
                    "user.private",
                    0,
                    &text
                        .replace("user.draft", "user.private")
                        .replace("classification", "privacy")
                )
                .expect("privacy dry run")
                .valid
        );
        fixture.edit("user.draft", 0, text);
        assert!(
            fixture
                .validate("user.draft", 1, text)
                .expect("same edit")
                .valid
        );
        assert!(matches!(
            fixture
                .validate("user.draft", 0, "invalid text")
                .expect_err("stale precedes parsing")
                .kind,
            DataErrorKind::RuleSetStale { .. }
        ));
        assert!(matches!(
            fixture
                .validate("user.draft", 1, &text.replace("classification", "privacy"))
                .expect_err("kind identity")
                .kind,
            DataErrorKind::RuleSetIdentity {
                field: wire::rules::RuleSetIdentityField::Kind,
                ..
            }
        ));
        assert!(
            fixture
                .validate(
                    "user.draft",
                    1,
                    &format!("{text}parent='builtin.classification'\n")
                )
                .expect("reparent")
                .valid
        );
        let mismatch = fixture
            .validate("user.other", 0, text)
            .expect("key mismatch is a diagnostic");
        assert!(!mismatch.valid);
        assert_eq!(mismatch.diagnostics.len(), 1);
        assert_eq!(mismatch.diagnostics[0].code, "E-RULE-SET");
        assert_eq!(mismatch.diagnostics[0].path, "set.key");
        assert_eq!(
            mismatch.diagnostics[0]
                .params
                .get("reason")
                .map(String::as_str),
            Some("key_changed")
        );
        assert_eq!(
            mismatch.diagnostics[0]
                .params
                .get("key")
                .map(String::as_str),
            Some("user.other")
        );
        assert_eq!(
            fixture
                .validate(
                    "user.large",
                    0,
                    &"x".repeat(wire::rules::MAX_RULE_TEXT_BYTES + 1)
                )
                .expect_err("oversize")
                .kind,
            DataErrorKind::BadRequest
        );
        let reopened =
            crate::store::ReadOnlyStore::open(&fixture.directory.path().join("quartz.db"))
                .expect("read-only state")
                .rule_sets()
                .load()
                .expect("state");
        assert!(
            !reopened
                .sets()
                .contains_key(&"user.private".parse().expect("key"))
        );
    }
    #[test]
    fn builtin_exports_validate_against_their_installed_revisions_without_authorizing_edits() {
        let mut fixture = ValidationFixture::new();
        let snapshot = fixture.registry.snapshots().load();
        for entry in snapshot.state().sets().values() {
            let key = &entry.current.set.header.key;
            let text = entry.current.set.canonical_text();
            assert!(
                fixture
                    .validate(key, entry.current.version, &text)
                    .expect("builtin validation")
                    .valid
            );
            assert!(matches!(
                fixture
                    .validate(key, 0, &text)
                    .expect_err("stale builtin")
                    .kind,
                DataErrorKind::RuleSetStale { .. }
            ));
            assert!(matches!(
                RuleMutation::Edit(wire::rules::RuleSetsEditRequest {
                    key: key.clone(),
                    base_version: entry.current.version,
                    text,
                })
                .execute(
                    &mut fixture.registry,
                    &mut fixture.store,
                    UtcInstant::try_from(0).expect("UTC"),
                    crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
                )
                .expect_err("builtin remains read-only")
                .kind,
                DataErrorKind::RuleSetReadOnly { .. }
            ));
        }
        assert!(std::sync::Arc::ptr_eq(
            &snapshot,
            &fixture.registry.snapshots().load()
        ));
    }
    impl ValidationFixture {
        fn draft_mutation(body: serde_json::Value) -> RuleMutation {
            let mutation: wire::rules::RulePreviewMutation =
                serde_json::from_value(body).expect("typed draft mutation");
            mutation.into()
        }
        fn assert_unchanged(&mut self, before: &std::sync::Arc<domain::registry::RuleSnapshot>) {
            assert!(std::sync::Arc::ptr_eq(
                before,
                &self.registry.snapshots().load()
            ));
            let stored = self.store.rule_sets().load().expect("persisted state");
            assert_eq!(stored.sets().len(), before.state().sets().len());
            for (key, entry) in before.state().sets() {
                assert_eq!(
                    stored.sets().get(key).expect("retained rule set").versions,
                    entry.versions
                );
                assert_eq!(
                    stored.sets().get(key).expect("retained rule set").deletion,
                    entry.deletion
                );
            }
        }
    }
    #[test]
    fn draft_compiles_every_rule_family_without_persistence_or_publication() {
        let mut fixture = ValidationFixture::new();
        let before = fixture.registry.snapshots().load();
        for kind in ["classification", "extraction", "privacy"] {
            let body = match kind {
                "classification" => {
                    "category='builtin:learning'\nwhen=[{field='app.exe_name',op='equals',value='draft.exe'}]\n"
                }
                "extraction" => {
                    "app=[{field='app.exe_name',op='equals',value='draft.exe'}]\npattern='(?P<document>.+)'\n"
                }
                "privacy" => {
                    "preset='title_hidden'\nwhen=[{field='app.exe_name',op='equals',value='draft.exe'}]\n"
                }
                _ => unreachable!("fixture families"),
            };
            let text = format!(
                "format='quartz-rules/1'\n[set]\nkey='user.draft'\nkind='{kind}'\nname='Draft'\n[[rule]]\nid='one'\nlabel='Draft'\n{body}"
            );
            let mutation = serde_json::json!({"op":"rule_sets.edit","body":{"key":"user.draft","base_version":0,"text":text}});
            let draft = ValidationFixture::draft_mutation(mutation)
                .draft(
                    &fixture.registry,
                    crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
                )
                .expect("compiled draft");
            let mut fields = domain::FieldSnapshot::default();
            fields.text.insert(
                domain::Field::ExeName,
                quartz_domain::text::NfcText::new("draft.exe"),
            );
            fields.text.insert(
                domain::Field::RawTitle,
                quartz_domain::text::NfcText::new("draft document"),
            );
            match kind {
                "classification" => assert_eq!(
                    draft
                        .classification()
                        .classify(&fields)
                        .expect("draft classification")
                        .rule
                        .as_str(),
                    "user.draft/one@1"
                ),
                "extraction" => assert_eq!(
                    draft
                        .extraction()
                        .evaluate(&fields)
                        .extraction
                        .expect("draft extraction")
                        .document
                        .as_deref(),
                    Some("draft document")
                ),
                "privacy" => assert_eq!(
                    draft.privacy().evaluate(&fields).privacy.window_title,
                    domain::Action::Drop
                ),
                _ => unreachable!("fixture families"),
            }
            fixture.assert_unchanged(&before);
        }
    }
    #[test]
    fn every_rule_set_draft_matches_the_corresponding_committed_snapshot() {
        let text = "format='quartz-rules/1'\n[set]\nkey='user.draft'\nkind='classification'\nname='Draft'\n";
        for op in [
            "rule_sets.edit",
            "rule_sets.set_enabled",
            "rule_sets.delete",
        ] {
            let mut fixture = ValidationFixture::new();
            fixture.edit("user.draft", 0, text);
            let body = match op {
                "rule_sets.edit" => {
                    serde_json::json!({"key":"user.draft","base_version":1,"text":text.replace("name='Draft'", "name='Changed'")})
                }
                "rule_sets.set_enabled" => {
                    serde_json::json!({"key":"user.draft","base_version":1,"enabled":false})
                }
                "rule_sets.delete" => serde_json::json!({"key":"user.draft","base_version":1}),
                _ => unreachable!("fixture operations"),
            };
            let mutation = serde_json::json!({"op":op,"body":body});
            let before = fixture.registry.snapshots().load();
            let draft = ValidationFixture::draft_mutation(mutation.clone())
                .draft(
                    &fixture.registry,
                    crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
                )
                .expect("draft");
            fixture.assert_unchanged(&before);
            ValidationFixture::draft_mutation(mutation)
                .execute(
                    &mut fixture.registry,
                    &mut fixture.store,
                    UtcInstant::try_from(0).expect("UTC"),
                    crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
                )
                .expect("same write");
            let committed = fixture.registry.snapshots().load();
            assert_eq!(draft.hashes(), committed.hashes(), "{op}");
            for (key, entry) in draft.state().sets() {
                assert_eq!(
                    entry.current.set.canonical_text(),
                    committed
                        .state()
                        .sets()
                        .get(key)
                        .expect("retained rule set")
                        .current
                        .set
                        .canonical_text(),
                    "{op}"
                );
                assert_eq!(
                    entry.deletion,
                    committed
                        .state()
                        .sets()
                        .get(key)
                        .expect("retained rule set")
                        .deletion,
                    "{op}"
                );
            }
        }
    }
    #[test]
    fn identity_draft_matches_query_day_totals_with_inactive_facts() {
        use crate::query::{QueryJob, QueryResponse};
        let mut fixture = crate::store::query::test_support::QueryFixture::new(4);
        fixture.mask_idle(1000, 2000);
        let request = fixture.request_day();
        let before = fixture.run(request.clone()).expect("production day");
        let registry =
            RegistryShell::open(&mut fixture.store, UtcInstant::try_from(0).expect("UTC"))
                .expect("registry");
        let mutation = serde_json::json!({"op":"rule_sets.edit","body":{"key":"user.identity","base_version":0,"text":"format='quartz-rules/1'\n[set]\nkey='user.identity'\nkind='classification'\nname='Identity'\n"}});
        let draft = ValidationFixture::draft_mutation(mutation)
            .draft(
                &registry,
                crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
            )
            .expect("identity draft");
        let mut reader = fixture.store.take_query_reader();
        let completed = QueryJob::start(
            crate::store::test_support::QUERY_LIMITS,
            &mut reader,
            request,
            draft,
            || Ok(quartz_schema::state::Weekday::Monday),
        )
        .expect("draft day")
        .run_measured()
        .expect("draft query pipeline");
        fixture.store.return_query_reader(completed.reader);
        let QueryResponse::Day(before) = before else {
            panic!("production day response")
        };
        let QueryResponse::Day(after) = completed.response else {
            panic!("draft day response")
        };
        assert_eq!(before.metrics, after.metrics);
        assert_eq!(before.hours, after.hours);
        assert_eq!(before.applications, after.applications);
        // Document references bind the rule versions, so only the visible ranking must match.
        let visible = |documents: &[quartz_schema::query::DocumentRank]| {
            documents
                .iter()
                .map(|rank| (rank.app, rank.document.clone(), rank.active_ms))
                .collect::<Vec<_>>()
        };
        assert!(!before.documents.is_empty());
        assert_eq!(visible(&before.documents), visible(&after.documents));
        assert_eq!(after.metrics.active_ms, 3000);
        assert!(
            !registry
                .snapshots()
                .load()
                .state()
                .sets()
                .contains_key(&"user.identity".parse().expect("key"))
        );
    }

    #[test]
    fn a_deleted_set_can_be_recreated_under_a_new_parent_and_kind() {
        let mut fixture = ValidationFixture::new();
        let text = "format='quartz-rules/1'\n[set]\nkey='user.draft'\nkind='classification'\nname='Draft'\n";
        fixture.edit("user.draft", 0, text);
        RuleMutation::Delete(wire::rules::RuleSetsDeleteRequest {
            key: "user.draft".into(),
            base_version: std::num::NonZeroU32::new(1).expect("nonzero"),
        })
        .execute(
            &mut fixture.registry,
            &mut fixture.store,
            UtcInstant::try_from(0).expect("UTC"),
            crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
        )
        .expect("delete");
        fixture.edit(
            "user.draft",
            0,
            &format!("{text}parent='builtin.classification'\n"),
        );
        let key = "user.draft".parse().expect("key");
        let stored = fixture.store.rule_sets().load().expect("stored state");
        let entry = stored.sets().get(&key).expect("recreated rule set");
        assert_eq!(entry.deletion, RuleSetDeletion::Active);
        assert_eq!(entry.current.version, 3);
        assert_eq!(
            entry.current.set.header.parent.as_deref(),
            Some("builtin.classification")
        );
        fixture.edit(
            "user.draft",
            3,
            &format!("{text}parent='builtin.classification'\n")
                .replace("name='Draft'", "name='Again'"),
        );
        RuleMutation::Delete(wire::rules::RuleSetsDeleteRequest {
            key: "user.draft".into(),
            base_version: std::num::NonZeroU32::new(4).expect("nonzero"),
        })
        .execute(
            &mut fixture.registry,
            &mut fixture.store,
            UtcInstant::try_from(0).expect("UTC"),
            crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
        )
        .expect("second delete");
        fixture.edit("user.draft", 0, &text.replace("classification", "privacy"));
        let stored = fixture.store.rule_sets().load().expect("stored state");
        let entry = stored.sets().get(&key).expect("recreated rule set");
        assert_eq!(entry.current.set.header.kind, domain::RuleKind::Privacy);
        assert_eq!(entry.current.set.header.parent, None);
    }

    #[test]
    fn an_active_set_can_move_under_another_parent() {
        let mut fixture = ValidationFixture::new();
        let text = "format='quartz-rules/1'\n[set]\nkey='user.draft'\nkind='classification'\nname='Draft'\n";
        fixture.edit("user.draft", 0, text);
        fixture.edit(
            "user.draft",
            1,
            &format!("{text}parent='builtin.classification'\n"),
        );
        let stored = fixture.store.rule_sets().load().expect("stored state");
        let entry = stored
            .sets()
            .get(&"user.draft".parse().expect("key"))
            .expect("moved set");
        assert_eq!(entry.current.version, 2);
        assert_eq!(
            entry.current.set.header.parent.as_deref(),
            Some("builtin.classification")
        );
        fixture.edit("user.draft", 2, text);
        let stored = fixture.store.rule_sets().load().expect("stored state");
        let entry = stored
            .sets()
            .get(&"user.draft".parse().expect("key"))
            .expect("moved set");
        assert_eq!(entry.current.set.header.parent, None);
    }

    #[test]
    fn mcp_create_enforces_base_zero_allowed_kinds_and_initial_enablement() {
        let mut fixture = ValidationFixture::new();
        let limit = crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes;
        let now = UtcInstant::try_from(0).expect("UTC");

        // Classification set (including overlay child) is created disabled.
        let cls_text = "format='quartz-rules/1'\n[set]\nkey='user.mcp_cls'\nkind='classification'\nname='MCP Classification'\nparent='builtin.classification'\n[[rule]]\nid='r1'\nlabel='Test'\ncategory='builtin:development'\nwhen=[{field='app.exe_name',op='equals',value='code.exe'}]\n";
        let created = RuleMutation::CreateMcp(wire::rules::RuleSetsEditRequest {
            key: "user.mcp_cls".into(),
            base_version: 0,
            text: cls_text.into(),
        })
        .execute(&mut fixture.registry, &mut fixture.store, now, limit)
        .expect("create classification draft");
        assert_eq!(created.sets[0].version, 1);
        let stored = fixture.store.rule_sets().load().expect("stored");
        let cls_entry = stored
            .sets()
            .get(&"user.mcp_cls".parse().expect("key"))
            .expect("cls entry");
        assert_eq!(cls_entry.current.enabled, domain::Enablement::Disabled);

        // PolicyCheck set is created enabled so policies can reference it immediately.
        let pc_text = "format='quartz-rules/1'\n[set]\nkey='user.mcp_pc'\nkind='policy_check'\nname='MCP Policy Check'\n[[rule]]\nid='p1'\nlabel='Morning'\npredicate={kind='active_time',edge='first',comparison='before',time='09:00'}\n";
        RuleMutation::CreateMcp(wire::rules::RuleSetsEditRequest {
            key: "user.mcp_pc".into(),
            base_version: 0,
            text: pc_text.into(),
        })
        .execute(&mut fixture.registry, &mut fixture.store, now, limit)
        .expect("create policy_check draft");
        let stored = fixture.store.rule_sets().load().expect("stored");
        let pc_entry = stored
            .sets()
            .get(&"user.mcp_pc".parse().expect("key"))
            .expect("pc entry");
        assert_eq!(pc_entry.current.enabled, domain::Enablement::Enabled);

        // Overwriting existing key with base_version > 0 is forbidden.
        let err = RuleMutation::CreateMcp(wire::rules::RuleSetsEditRequest {
            key: "user.mcp_cls".into(),
            base_version: 1,
            text: cls_text.into(),
        })
        .execute(&mut fixture.registry, &mut fixture.store, now, limit)
        .expect_err("non-zero base_version forbidden");
        assert_eq!(err.kind, DataErrorKind::Forbidden);

        // Existing active key with base_version == 0 conflicts.
        let err = RuleMutation::CreateMcp(wire::rules::RuleSetsEditRequest {
            key: "user.mcp_cls".into(),
            base_version: 0,
            text: cls_text.into(),
        })
        .execute(&mut fixture.registry, &mut fixture.store, now, limit)
        .expect_err("duplicate key conflicts");
        assert!(matches!(err.kind, DataErrorKind::RuleSetStale { .. }));

        // Privacy and extraction rule sets are forbidden.
        for (key, kind) in [("user.mcp_priv", "privacy"), ("user.mcp_ext", "extraction")] {
            let text = format!(
                "format='quartz-rules/1'\n[set]\nkey='{key}'\nkind='{kind}'\nname='Disallowed'\n"
            );
            let err = RuleMutation::CreateMcp(wire::rules::RuleSetsEditRequest {
                key: key.into(),
                base_version: 0,
                text,
            })
            .execute(&mut fixture.registry, &mut fixture.store, now, limit)
            .expect_err("disallowed kind forbidden");
            assert_eq!(err.kind, DataErrorKind::Forbidden);
        }
    }
}
