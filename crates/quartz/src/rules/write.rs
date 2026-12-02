//! Typed rule mutations executed by the database actor's registry writer.

use super::{
    read::ReadInputs,
    registry::{RegistryShell, RunRegistryCommandError},
};
use crate::{persistence::diagnostics::WriteFailure, store::Store};
use quartz_domain::{
    capture::UtcInstant,
    rules::{
        self as domain,
        registry::{
            BuildRuleSnapshotError, DecideRegistryCommandError, RegistryCommand, RuleSetDeletion,
        },
    },
};
use quartz_protocol::{self as wire, ErrorKind, ProtocolError};

#[derive(Clone, serde::Serialize)]
#[serde(tag = "op", content = "body")]
pub(crate) enum RuleMutation {
    #[serde(rename = "rule_sets.edit")]
    Edit(wire::rules::RuleSetsEditRequest),
    #[serde(rename = "rules_text.import")]
    Import(wire::rules::RuleSetsEditRequest),
    #[serde(rename = "rule_sets.set_enabled")]
    SetEnabled(wire::rules::RuleSetsSetEnabledRequest),
    #[serde(rename = "rule_sets.delete")]
    Delete(wire::rules::RuleSetsDeleteRequest),
}
impl std::fmt::Debug for RuleMutation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let operation = match self {
            Self::Edit(_) => "rule_sets.edit",
            Self::Import(_) => "rules_text.import",
            Self::SetEnabled(_) => "rule_sets.set_enabled",
            Self::Delete(_) => "rule_sets.delete",
        };
        f.debug_struct("RuleMutation")
            .field("operation", &operation)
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
    pub(crate) fn target_key(&self) -> Result<&str, ProtocolError> {
        match self {
            Self::Edit(request) | Self::Import(request) => Ok(&request.key),
            Self::SetEnabled(request) => Ok(&request.key),
            Self::Delete(request) => Ok(&request.key),
        }
    }

    pub(crate) fn execute(
        self,
        registry: &mut RegistryShell,
        store: &mut Store,
        now: UtcInstant,
    ) -> Result<wire::rules::RuleSetsWriteResponse, ProtocolError> {
        let prepared = self.prepare(TargetAccess::Write)?;
        prepared.targets.check_response_budget()?;
        // Read fallible response dependencies before committing.
        let metadata_version = store
            .rule_read_metadata()
            .map_err(|error| WriteFailure::setting(&error).into_protocol_error())?;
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
                let entry = &snapshot.state().sets[key];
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
    pub(crate) fn validate(
        request: wire::rules::RulesTextValidateRequest,
        registry: &RegistryShell,
    ) -> Result<wire::rules::RulesTextValidateResponse, ProtocolError> {
        let builtin = request.key.starts_with("builtin.");
        let mutation = Self::Edit(wire::rules::RuleSetsEditRequest {
            key: request.key,
            base_version: request.base_version,
            text: request.text,
        });
        let result = if builtin {
            let prepared = mutation.prepare(TargetAccess::Validate(registry))?;
            registry
                .validate(prepared.command)
                .map_err(|error| prepared.targets.targets_error(error))
        } else {
            mutation.draft(registry).map(|_| ())
        };
        match result {
            Ok(()) => Ok(wire::rules::RulesTextValidateResponse {
                valid: true,
                diagnostics: Vec::new(),
                truncated: false,
            }),
            Err(ProtocolError {
                kind:
                    ErrorKind::RuleValidationFailed {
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
    ) -> Result<std::sync::Arc<domain::registry::RuleSnapshot>, ProtocolError> {
        let prepared = self.prepare(TargetAccess::Write)?;
        prepared.targets.check_response_budget()?;
        registry
            .draft(prepared.command)
            .map_err(|error| prepared.targets.targets_error(error))
    }
    fn prepare(self, access: TargetAccess<'_>) -> Result<PreparedMutation, ProtocolError> {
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
            return Err(ProtocolError::new(ErrorKind::BadRequest));
        }
        if let Some(key) = keys.iter().find(|key| key.as_str().starts_with("builtin."))
            && !matches!(access, TargetAccess::Validate(registry) if registry.rule_origin(key) == Some(domain::RuleOrigin::Builtin))
        {
            return Err(ProtocolError::new(ErrorKind::RuleSetReadOnly {
                key: key.to_string(),
            }));
        }
        if let RegistryCommand::Apply { text, .. } = &command
            && text.len() > wire::rules::MAX_RULE_TEXT_BYTES
        {
            return Err(ProtocolError::new(ErrorKind::BadRequest));
        }
        Ok(PreparedMutation {
            command,
            targets: MutationTargets { keys },
        })
    }
    fn key(key: String) -> Result<domain::RuleSetKey, ProtocolError> {
        let key: domain::RuleSetKey = key
            .parse()
            .map_err(|_| ProtocolError::new(ErrorKind::BadRequest))?;
        Ok(key)
    }
}
impl MutationTargets {
    fn check_response_budget(&self) -> Result<(), ProtocolError> {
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
            .expect("mutation response contains JSON values")
            .len()
            > crate::rules::MAX_RULE_RESPONSE_BYTES
        {
            return Err(ProtocolError::new(ErrorKind::BadRequest));
        }
        Ok(())
    }
    fn targets_error(&self, error: RunRegistryCommandError) -> ProtocolError {
        let key = self
            .keys
            .first()
            .expect("prepared mutation has targets")
            .to_string();
        let kind = match error {
            RunRegistryCommandError::TextTooLarge => ErrorKind::BadRequest,
            RunRegistryCommandError::Persist { source } => {
                return WriteFailure::rule_persist(&source).into_protocol_error();
            }
            RunRegistryCommandError::Commit { source } => {
                return WriteFailure::rule_commit(&source).into_protocol_error();
            }
            RunRegistryCommandError::Decide { source } => match source {
                DecideRegistryCommandError::Stale {
                    key,
                    current_version,
                    ..
                } => ErrorKind::RuleSetStale {
                    key: key.to_string(),
                    current_version: wire::RuleSetVersion(current_version.unwrap_or(0)),
                },
                DecideRegistryCommandError::ReservedSet { key } => ErrorKind::RuleSetReadOnly {
                    key: key.to_string(),
                },
                DecideRegistryCommandError::HasChildren => ErrorKind::RuleSetHasChildren { key },
                DecideRegistryCommandError::ChangeRuleKind => ErrorKind::RuleSetIdentity {
                    key,
                    field: wire::rules::RuleSetIdentityField::Kind,
                },
                DecideRegistryCommandError::ReparentSet => ErrorKind::RuleSetIdentity {
                    key,
                    field: wire::rules::RuleSetIdentityField::Parent,
                },
                DecideRegistryCommandError::MissingSet
                | DecideRegistryCommandError::MissingRevision => ErrorKind::RuleSetNotFound { key },
                DecideRegistryCommandError::RevisionOverflow
                | DecideRegistryCommandError::EpochOverflow
                | DecideRegistryCommandError::SiblingOrderOverflow { .. } => {
                    ErrorKind::VersionExhausted
                }
                DecideRegistryCommandError::Parse { source } => {
                    return super::diagnostic::Diagnostics::error(source.diagnostics());
                }
                DecideRegistryCommandError::Snapshot {
                    source: BuildRuleSnapshotError::Tree { diagnostics },
                } => return super::diagnostic::Diagnostics::tree(&diagnostics, &self.keys),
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
                    ErrorKind::RuleValidationFailed {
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
                    return WriteFailure::rule_snapshot(&source).into_protocol_error();
                }
                DecideRegistryCommandError::Identity { .. }
                | DecideRegistryCommandError::IdentityMismatch
                | DecideRegistryCommandError::RevisionConflict
                | DecideRegistryCommandError::InvalidBuiltin => ErrorKind::BadRequest,
            },
        };
        ProtocolError::new(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek};
    #[test]
    fn database_diagnostics_have_no_source_coordinates() {
        let diagnostic = domain::Diagnostic {
            code: domain::DiagnosticCode::Target,
            set_key: "user.test".into(),
            path: "override[0].target".into(),
            location: domain::SourceLocation::database(&"user.test".parse().expect("key"), 1),
            message: "private rule text".into(),
        };
        let error = super::super::diagnostic::Diagnostics::error(&[diagnostic]);
        let encoded = serde_json::to_value(error).expect("error");
        assert!(encoded["diagnostics"][0]["location"].is_null());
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
        let encoded = serde_json::to_value(super::super::diagnostic::Diagnostics::error(&[
            diagnostic(domain::UNSUPPORTED_CLASSIFICATION_FIELD),
            diagnostic("unknown or unavailable field"),
        ]))
        .expect("error");
        assert_eq!(
            encoded["diagnostics"][0]["params"]["reason"],
            "unsupported_in_classification"
        );
        assert!(encoded["diagnostics"][1]["params"].get("reason").is_none());
    }
    #[test]
    fn internal_rule_failures_log_only_typed_causes() {
        use crate::store::rules::ExecuteRuleWritesError;
        use domain::registry::CommitRuleDecisionError;
        let targets = MutationTargets {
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
                source: CommitRuleDecisionError::Snapshot {
                    source: BuildRuleSnapshotError::Identity {
                        source: invalid_key(),
                    },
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
            assert_eq!(error.kind, ErrorKind::Internal);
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
    struct ValidationFixture {
        directory: tempfile::TempDir,
        store: Store,
        registry: RegistryShell,
    }
    impl ValidationFixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().expect("isolated validation database");
            let mut store =
                Store::open(&crate::data_directory::DataDirectory::new(directory.path()))
                    .expect("store");
            store.seed_categories().expect("categories");
            let registry = RegistryShell::open(&mut store, UtcInstant::try_from(0).expect("UTC"))
                .expect("registry");
            Self {
                directory,
                store,
                registry,
            }
        }
        fn validate(
            &self,
            key: &str,
            base_version: u32,
            text: &str,
        ) -> Result<wire::rules::RulesTextValidateResponse, ProtocolError> {
            RuleMutation::validate(
                wire::rules::RulesTextValidateRequest {
                    key: key.into(),
                    base_version,
                    text: text.into(),
                },
                &self.registry,
            )
        }
        fn edit(&mut self, key: &str, base_version: u32, text: &str) {
            RuleMutation::Edit(wire::rules::RuleSetsEditRequest {
                key: key.into(),
                base_version,
                text: text.into(),
            })
            .execute(
                &mut self.registry,
                &mut self.store,
                UtcInstant::try_from(0).expect("UTC"),
            )
            .expect("edit");
        }
    }
    #[test]
    fn generic_policy_checks_can_be_created_and_edited_through_the_three_phases() {
        let mut fixture = ValidationFixture::new();
        let text = "format='quartz-rules/1'\n[set]\nkey='user.policy'\nkind='policy_check'\nname='First activity'\n[[rule]]\nid='first'\nlabel='First activity'\npredicate={kind='active_time',edge='first',comparison='before',time='09:00'}\n";
        let before = fixture.registry.snapshots().load();
        fixture.edit("user.policy", 0, text);
        let first = fixture.registry.snapshots().load();
        assert_eq!(
            first.state().sets[&"user.policy".parse().expect("key")]
                .current
                .version,
            1
        );
        fixture.edit("user.policy", 1, &text.replace("09:00", "10:00"));
        let second = fixture.registry.snapshots().load();
        let key: domain::RuleSetKey = "user.policy".parse().expect("key");
        assert_eq!(second.state().sets[&key].current.version, 2);
        assert_eq!(
            second.state().sets[&key].current.set.header.kind,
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
        assert_eq!(stored.sets[&key].current.version, 2);
        assert_eq!(stored.sets[&key].versions.len(), 2);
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
        assert_eq!(before.sets.len(), after.sets.len());
        for (key, entry) in &before.sets {
            assert_eq!(entry.versions, after.sets[key].versions);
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
            ErrorKind::RuleSetStale { .. }
        ));
        assert!(matches!(
            fixture
                .validate("user.draft", 1, &text.replace("classification", "privacy"))
                .expect_err("kind identity")
                .kind,
            ErrorKind::RuleSetIdentity {
                field: wire::rules::RuleSetIdentityField::Kind,
                ..
            }
        ));
        assert!(matches!(
            fixture
                .validate(
                    "user.draft",
                    1,
                    &format!("{text}parent='builtin.classification'\n")
                )
                .expect_err("parent identity")
                .kind,
            ErrorKind::RuleSetIdentity {
                field: wire::rules::RuleSetIdentityField::Parent,
                ..
            }
        ));
        assert_eq!(
            fixture
                .validate("user.other", 0, text)
                .expect_err("key mismatch")
                .kind,
            ErrorKind::BadRequest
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
            ErrorKind::BadRequest
        );
        let reopened =
            crate::store::ReadOnlyStore::open(&fixture.directory.path().join("quartz.db"))
                .expect("read-only state")
                .rule_sets()
                .load()
                .expect("state");
        assert!(
            !reopened
                .sets
                .contains_key(&"user.private".parse().expect("key"))
        );
    }
    #[test]
    fn builtin_exports_validate_against_their_installed_revisions_without_authorizing_edits() {
        let mut fixture = ValidationFixture::new();
        let snapshot = fixture.registry.snapshots().load();
        for entry in snapshot.state().sets.values() {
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
                ErrorKind::RuleSetStale { .. }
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
                    UtcInstant::try_from(0).expect("UTC")
                )
                .expect_err("builtin remains read-only")
                .kind,
                ErrorKind::RuleSetReadOnly { .. }
            ));
        }
        assert!(std::sync::Arc::ptr_eq(
            &snapshot,
            &fixture.registry.snapshots().load()
        ));
    }
    #[test]
    fn validation_uses_live_category_references_and_marks_installed_conflict_locations_as_unavailable()
     {
        use crate::persistence::dispatch::WriteRequest;
        let mut fixture = ValidationFixture::new();
        let source = "format='quartz-rules/1'\n[set]\nkey='user.category'\nkind='classification'\nname='Category'\n[[rule]]\nid='one'\nlabel='Label'\ncategory='builtin:development'\nwhen=[{field='app.exe_name',op='equals',value='code.exe'}]\n";
        assert!(
            fixture
                .validate("user.category", 0, source)
                .expect("known category")
                .valid
        );
        let uuid = quartz_domain::categories::builtin_uuid(
            quartz_domain::categories::BuiltinCategory::Development,
        )
        .0;
        let archive = WriteRequest::decode(
            wire::Op::CategoriesArchive,
            serde_json::json!({"uuid":uuid,"archived":true}),
        )
        .expect("archive request");
        archive
            .execute(
                &mut fixture.store,
                UtcInstant::try_from(0).expect("UTC"),
                None,
                &mut fixture.registry,
            )
            .expect("archive");
        fixture
            .registry
            .refresh_category_references(&mut fixture.store)
            .expect("current references");
        let response = fixture
            .validate("user.category", 0, source)
            .expect("archived reference diagnostic");
        assert!(!response.valid);
        assert!(
            response
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "E-RULE-REF"
                    && diagnostic.path == "rule[0].category")
        );
        let overlay = "format='quartz-rules/1'\n[set]\nkey='user.first'\nkind='classification'\nname='Overlay'\nparent='builtin.classification'\n[[override]]\ntarget='builtin.classification/vscode'\nlabel='Override'\ncategory='builtin:learning'\nwhen=[{field='app.exe_name',op='equals',value='code.exe'}]\n";
        fixture.edit("user.first", 0, overlay);
        let conflict = fixture
            .validate(
                "user.second",
                0,
                &overlay.replace("user.first", "user.second"),
            )
            .expect("tree conflict");
        assert!(!conflict.valid);
        assert!(conflict.diagnostics.iter().any(
            |diagnostic| diagnostic.code == "E-RULE-CONFLICT" && diagnostic.location.is_some()
        ));
        let earlier = fixture
            .validate("user.aaa", 0, &overlay.replace("user.first", "user.aaa"))
            .expect("conflict reported at installed set");
        assert!(earlier.diagnostics.iter().any(
            |diagnostic| diagnostic.code == "E-RULE-CONFLICT" && diagnostic.location.is_none()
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
            assert_eq!(stored.sets.len(), before.state().sets.len());
            for (key, entry) in &before.state().sets {
                assert_eq!(stored.sets[key].versions, entry.versions);
                assert_eq!(stored.sets[key].deletion, entry.deletion);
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
                .draft(&fixture.registry)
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
                .draft(&fixture.registry)
                .expect("draft");
            fixture.assert_unchanged(&before);
            ValidationFixture::draft_mutation(mutation)
                .execute(
                    &mut fixture.registry,
                    &mut fixture.store,
                    UtcInstant::try_from(0).expect("UTC"),
                )
                .expect("same write");
            let committed = fixture.registry.snapshots().load();
            assert_eq!(draft.hashes(), committed.hashes(), "{op}");
            for (key, entry) in &draft.state().sets {
                assert_eq!(
                    entry.current.set.canonical_text(),
                    committed.state().sets[key].current.set.canonical_text(),
                    "{op}"
                );
                assert_eq!(entry.deletion, committed.state().sets[key].deletion, "{op}");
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
            .draft(&registry)
            .expect("identity draft");
        let mut reader = fixture.store.take_query_reader();
        let completed = QueryJob::start(&mut reader, request, draft, || {
            Ok(quartz_protocol::state::Weekday::Monday)
        })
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
        let visible = |documents: &[quartz_protocol::query::DocumentRank]| {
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
                .sets
                .contains_key(&"user.identity".parse().expect("key"))
        );
    }
}
