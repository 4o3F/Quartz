use super::*;
use crate::rules::{
    Action, CaseSensitivity, Condition, Field, FieldSnapshot, MatchMode, Operator, PrivacyAction,
    ReferenceCatalog, RuleBody, RuleKind, WebAction,
};
use crate::text::NfcText;
use quartz_types::ChainId;
use std::sync::Arc;

fn source(key: &str, label: &str, parent: Option<&str>) -> String {
    let parent = parent
        .map(|parent| format!("parent='{parent}'\n"))
        .unwrap_or_default();
    format!(
        "format='quartz-rules/1'\n[set]\nkey='{key}'\nkind='privacy'\nname='Test'\n{parent}[[rule]]\nid='one'\nlabel='{label}'\npreset='title_hidden'\nwhen=[{{field='app.exe_name',op='equals',value='quartz-test.exe'}}]\n"
    )
}
fn builtin(label: &str) -> RuleSet {
    RuleSet::parse(
        "builtin.toml",
        &source("builtin.test", label, None),
        ParseContext {
            origin: RuleOrigin::Builtin,
            references: &ReferenceCatalog::default(),
        },
    )
    .expect("valid builtin")
}
fn apply(key: &str, label: &str, base_version: u32) -> RegistryCommand {
    RegistryCommand::Apply {
        key: key.parse().expect("key"),
        file: "test.toml".into(),
        text: source(key, label, None),
        base_version,
    }
}
fn overlay(key: &str, parent: &str) -> RegistryCommand {
    let text = format!(
        "format='quartz-rules/1'\n[set]\nkey='{key}'\nkind='privacy'\nname='Overlay'\nparent='{parent}'\n[[override]]\ntarget='builtin.test/one'\nlabel='User replacement'\npreset='excluded'\nwhen=[{{field='app.exe_name',op='equals',value='quartz-test.exe'}}]\n"
    );
    RegistryCommand::Apply {
        key: key.parse().expect("key"),
        file: "overlay.toml".into(),
        text,
        base_version: 0,
    }
}
struct Fixture {
    core: RuleRegistry,
}
impl Fixture {
    fn new() -> Self {
        Self {
            core: RuleRegistry::from_state(RegistryState::default()).expect("empty state"),
        }
    }
    fn commit(&mut self, command: RegistryCommand) -> RegistryReply {
        let decision = self.core.decide(command);
        let DecisionParts { reply, outcome, .. } = decision.into_parts();
        if let Some(outcome) = outcome {
            self.core
                .committed(outcome)
                .expect("sequential acknowledgement");
        }
        reply
    }
}

#[test]
fn stale_command_returns_code_and_current_revision_without_writes() {
    let mut fixture = Fixture::new();
    fixture
        .commit(apply("user.test", "Original", 0))
        .expect("first version");
    let before = fixture.core.snapshots().load();
    let decision = fixture.core.decide(apply("user.test", "Old client", 0));
    assert!(decision.writes().is_empty());
    let error = decision.reply().as_ref().expect_err("stale");
    assert_eq!(error.code(), Some(RuleWriteCode::RuleSetStale));
    assert!(matches!(
        error,
        DecideRegistryCommandError::Stale {
            current_version: Some(1),
            base_version: 0,
            ..
        }
    ));
    assert!(Arc::ptr_eq(&before, &fixture.core.snapshots().load()));
    assert_eq!(
        fixture
            .core
            .state()
            .sets()
            .get(&"user.test".parse().expect("key"))
            .expect("retained rule set")
            .current
            .version,
        1
    );
}

#[test]
fn compilation_failure_is_a_pure_rejection_with_no_writes_or_epoch_change() {
    let fixture = Fixture::new();
    let mut set = builtin("Invalid");
    set.content.rule[0].body = RuleBody::Privacy {
        action: PrivacyAction {
            app: Action::Keep,
            window_title: Action::Drop,
            web: WebAction::Full,
        },
        mode: MatchMode::All,
        when: vec![Condition {
            field: Field::ExeName,
            op: Operator::Regex,
            value: "(".into(),
            case: CaseSensitivity::Folded,
            negate: false,
        }],
    };
    let decision = fixture
        .core
        .decide(RegistryCommand::InstallBuiltin { set, revision: 1 });
    assert!(decision.writes().is_empty());
    assert!(matches!(
        decision.reply(),
        Err(DecideRegistryCommandError::Snapshot {
            source: BuildRuleSnapshotError::Compile { .. }
        })
    ));
    assert_eq!(fixture.core.snapshots().load().epoch().get(), 0);
    assert!(fixture.core.state().sets().is_empty());
}

#[test]
fn valid_decision_describes_writes_and_publication_waits_for_commit() {
    let mut fixture = Fixture::new();
    let old = fixture.core.snapshots().load();
    let decision = fixture.core.decide(apply("user.test", "First", 0));
    let [RuleSetWrite::CommitVersion(update)] = decision.writes() else {
        panic!("one user version write")
    };
    assert_eq!(update.key.as_str(), "user.test");
    assert_eq!(update.expected, ExpectedRuleVersion::Absent);
    assert_eq!(update.revision.version, 1);
    assert_eq!(
        update.revision.content_hash(),
        update.set.content.content_hash()
    );
    assert!(fixture.core.state().sets().is_empty());
    assert!(Arc::ptr_eq(&old, &fixture.core.snapshots().load()));
    let DecisionParts { reply, outcome, .. } = decision.into_parts();
    let event = fixture
        .core
        .committed(outcome.expect("pending candidate"))
        .expect("commit");
    assert_eq!(event.epoch.get(), 1);
    assert_eq!(reply.expect("success").epoch, event.epoch);
    let current = fixture.core.snapshots().load();
    let facts = FieldSnapshot {
        text: BTreeMap::from([(Field::ExeName, NfcText::new("quartz-test.exe"))]),
        domain: None,
    };
    assert_eq!(old.epoch().get(), 0);
    assert_eq!(
        old.privacy().evaluate(&facts).privacy.window_title,
        Action::Keep
    );
    assert_eq!(
        current.privacy().evaluate(&facts).privacy.window_title,
        Action::Drop
    );
    assert_ne!(old.hashes(), current.hashes());
    let rebuilt =
        RuleRegistry::from_state(fixture.core.state().clone()).expect("restart from values");
    assert_eq!(rebuilt.snapshots().load().hashes(), current.hashes());
    assert_eq!(rebuilt.snapshots().load().epoch().get(), 0);
}

#[test]
fn toggle_and_delete_have_explicit_atomic_write_descriptions() {
    let mut fixture = Fixture::new();
    fixture.commit(apply("user.a", "A", 0)).expect("A");
    fixture.commit(apply("user.b", "B", 0)).expect("B");
    let toggle = RegistryCommand::Toggle {
        key: "user.a".parse().expect("key"),
        base_version: 1,
        enabled: Enablement::Disabled,
    };
    assert!(
        matches!(fixture.core.decide(toggle).writes(), [RuleSetWrite::Toggle(update)] if update.enabled == Enablement::Disabled && update.revision.version == 2)
    );
    fixture
        .commit(RegistryCommand::Toggle {
            key: "user.a".parse().expect("key"),
            base_version: 1,
            enabled: Enablement::Disabled,
        })
        .expect("toggle");
    fixture.commit(apply("user.b", "Edited", 1)).expect("edit");
    let key = "user.b".parse().expect("key");
    assert!(
        matches!(fixture.core.decide(RegistryCommand::Delete { key, base_version: 2 }).writes(), [RuleSetWrite::MarkDeleted(update)] if update.deletion == RuleSetDeletion::Deleted && update.revision.version == 3)
    );
    fixture
        .commit(RegistryCommand::Delete {
            key: "user.b".parse().expect("key"),
            base_version: 2,
        })
        .expect("delete");
    assert!(
        !fixture
            .core
            .state()
            .installed_sets()
            .iter()
            .any(|entry| entry.set.header.key == "user.b")
    );
    assert!(
        fixture
            .core
            .state()
            .version(&"user.b".parse().expect("key"), 1)
            .is_some()
    );
    fixture
        .commit(apply("user.b", "Recreated", 0))
        .expect("restore key");
    assert!(matches!(
        fixture
            .core
            .decide(apply("user.b", "Old client", 1))
            .reply(),
        Err(DecideRegistryCommandError::Stale {
            current_version: Some(4),
            ..
        })
    ));
    assert_eq!(fixture.core.snapshots().load().epoch().get(), 6);
}

#[test]
fn reparenting_moves_a_set_but_rejects_a_cycle_without_writes() {
    let mut fixture = Fixture::new();
    fixture
        .commit(RegistryCommand::InstallBuiltin {
            set: builtin("Original"),
            revision: 1,
        })
        .expect("builtin");
    fixture
        .commit(overlay("user.parent", "builtin.test"))
        .expect("parent");
    fixture
        .commit(overlay("user.leaf", "user.parent"))
        .expect("leaf");
    let cycle = source("user.parent", "Cycle", Some("user.leaf")).replace("id='one'", "id='cycle'");
    let rejected = fixture.core.decide(RegistryCommand::Apply {
        key: "user.parent".parse().expect("key"),
        file: "cycle.toml".into(),
        text: cycle,
        base_version: 1,
    });
    assert!(rejected.writes().is_empty());
    assert!(matches!(
        rejected.reply(),
        Err(DecideRegistryCommandError::Snapshot { .. })
    ));
    let moved =
        source("user.leaf", "Reparent", Some("builtin.test")).replace("id='one'", "id='new-rule'");
    let versions = fixture
        .commit(RegistryCommand::Apply {
            key: "user.leaf".parse().expect("key"),
            file: "reparent.toml".into(),
            text: moved,
            base_version: 1,
        })
        .expect("reparent")
        .versions;
    assert_eq!(versions.get(&"user.leaf".parse().expect("key")), Some(&2));
    let state = fixture.core.snapshots().load();
    assert_eq!(
        state
            .state()
            .sets()
            .get(&"user.leaf".parse().expect("key"))
            .expect("moved set")
            .current
            .set
            .header
            .parent
            .as_deref(),
        Some("builtin.test")
    );
}

#[test]
fn imports_prepare_user_revisions_and_builtin_revision_reuse_is_checked() {
    let mut fixture = Fixture::new();
    fixture
        .commit(RegistryCommand::InstallBuiltin {
            set: builtin("Original"),
            revision: 1,
        })
        .expect("builtin");
    let same = fixture.core.decide(RegistryCommand::InstallBuiltin {
        set: builtin("Original"),
        revision: 1,
    });
    assert!(same.writes().is_empty());
    assert!(same.reply().is_ok());
    let conflict = fixture.core.decide(RegistryCommand::InstallBuiltin {
        set: builtin("Different"),
        revision: 1,
    });
    assert!(matches!(
        conflict.reply(),
        Err(DecideRegistryCommandError::RevisionConflict)
    ));
    fixture
        .commit(RegistryCommand::Import {
            key: "user.import".parse().expect("key"),
            file: "import.toml".into(),
            text: source("user.import", "Import", None),
            base_version: 0,
        })
        .expect("prepared import");
}

#[test]
fn startup_degrades_only_bad_sets_and_allows_healthy_commands() {
    let mut fixture = Fixture::new();
    fixture
        .commit(apply("user.bad", "Bad", 0))
        .expect("bad fixture");
    fixture
        .commit(apply("user.good", "Good", 0))
        .expect("good fixture");
    let state = fixture.core.state().clone();
    let mut sets = state.sets().clone();
    let entry = sets
        .get_mut(&"user.bad".parse().expect("key"))
        .expect("bad");
    if let RuleBody::Privacy { when, .. } = &mut entry.current.set.content.rule[0].body {
        when[0].op = Operator::Regex;
        when[0].value = "(".into();
    }
    entry.versions.get_mut(&1).expect("version").content = entry.current.set.content.clone();
    let core = RuleRegistry::from_state(RegistryState::new(sets, state.references().clone()))
        .expect("bad set does not abort startup");
    let snapshot = core.snapshots().load();
    assert!(
        matches!(snapshot.warnings(), [RuleWarning::Compilation { key, version: 1, .. }] if key.as_str() == "user.bad")
    );
    let facts = FieldSnapshot {
        text: BTreeMap::from([(Field::ExeName, NfcText::new("quartz-test.exe"))]),
        domain: None,
    };
    let result = snapshot.privacy().evaluate(&facts);
    assert!(
        result
            .rules
            .iter()
            .any(|rule| rule.rule_id.starts_with("user.good/"))
    );
    assert!(
        !result
            .rules
            .iter()
            .any(|rule| rule.rule_id.starts_with("user.bad/"))
    );
    let mut fixture = Fixture { core };
    fixture
        .commit(apply("user.good", "Edited", 1))
        .expect("healthy edits remain possible");
    assert_eq!(fixture.core.snapshots().load().warnings().len(), 1);
}

#[test]
fn delayed_commit_acknowledgements_cannot_replace_a_newer_snapshot() {
    let mut fixture = Fixture::new();
    let DecisionParts { outcome: first, .. } = fixture
        .core
        .decide(apply("user.first", "First", 0))
        .into_parts();
    let DecisionParts {
        outcome: second, ..
    } = fixture
        .core
        .decide(apply("user.second", "Second", 0))
        .into_parts();
    fixture
        .core
        .committed(first.expect("first candidate"))
        .expect("first acknowledgement");
    let before = fixture.core.snapshots().load();
    assert!(matches!(
        fixture.core.committed(second.expect("second candidate")),
        Err(CommitRuleDecisionError::StaleEpoch {
            expected,
            current,
        }) if expected.get() == 0 && current.get() == 1
    ));
    assert!(Arc::ptr_eq(&before, &fixture.core.snapshots().load()));
}

#[test]
fn editing_an_overlay_still_requires_valid_targets_after_an_upstream_deletion() {
    let mut fixture = Fixture::new();
    fixture
        .commit(RegistryCommand::InstallBuiltin {
            set: builtin("Original"),
            revision: 1,
        })
        .expect("builtin");
    fixture
        .commit(overlay("user.overlay", "builtin.test"))
        .expect("overlay");
    let mut removed = builtin("Removed");
    removed.content.rule.clear();
    removed.content.order.clear();
    fixture
        .commit(RegistryCommand::InstallBuiltin {
            set: removed,
            revision: 2,
        })
        .expect("builtin removes target");
    let RegistryCommand::Apply {
        key, file, text, ..
    } = overlay("user.overlay", "builtin.test")
    else {
        panic!("source")
    };
    let decision = fixture.core.decide(RegistryCommand::Apply {
        key,
        file,
        text: text.replace("User replacement", "Edited overlay"),
        base_version: 1,
    });
    assert!(decision.writes().is_empty());
    assert!(
        matches!(decision.reply(), Err(DecideRegistryCommandError::Snapshot { source: BuildRuleSnapshotError::Tree { diagnostics } }) if diagnostics.len() == 1 && diagnostics[0].code == rules::DiagnosticCode::Target && diagnostics[0].set_key == "user.overlay" && diagnostics[0].path == "override[0].target")
    );
}

#[test]
fn finishing_startup_preserves_compiled_rules_and_restarts_publication_at_zero() {
    let mut fixture = Fixture::new();
    fixture
        .commit(RegistryCommand::InstallBuiltin {
            set: builtin("Startup"),
            revision: 1,
        })
        .expect("install builtin");
    let snapshot = fixture.core.snapshots().load();
    let hashes = snapshot.hashes().clone();
    assert_eq!(snapshot.epoch().get(), 1);
    let mut fields = FieldSnapshot::default();
    fields
        .text
        .insert(Field::ExeName, NfcText::new("quartz-test.exe"));
    let privacy = snapshot.privacy().evaluate(&fields).privacy;
    drop(snapshot);
    fixture.core = fixture.core.finish_startup().expect("unpublished snapshot");
    let snapshot = fixture.core.snapshots().load();
    assert_eq!(snapshot.epoch().get(), 0);
    assert_eq!(snapshot.hashes(), &hashes);
    assert_eq!(snapshot.privacy().evaluate(&fields).privacy, privacy);
    assert!(snapshot.warnings().is_empty());
    fixture
        .commit(apply("user.test", "First publication", 0))
        .expect("runtime edit");
    assert_eq!(fixture.core.snapshots().load().epoch().get(), 1);
}

#[test]
fn finishing_startup_rejects_retained_read_handles_and_snapshots() {
    let core = RuleRegistry::from_state(RegistryState::default()).expect("empty registry");
    let handle = core.snapshots();
    assert!(
        core.finish_startup().is_err(),
        "read handle escaped startup"
    );
    assert_eq!(handle.load().epoch().get(), 0);

    let core = RuleRegistry::from_state(RegistryState::default()).expect("empty registry");
    let snapshot = core.snapshots().load();
    assert!(core.finish_startup().is_err(), "snapshot escaped startup");
    assert_eq!(snapshot.epoch().get(), 0);
}

#[test]
fn builtin_revision_cannot_change_family() {
    let mut fixture = Fixture::new();
    fixture
        .commit(RegistryCommand::InstallBuiltin {
            set: builtin("First"),
            revision: 1,
        })
        .expect("first");
    let mut set = builtin("Changed");
    set.header.kind = RuleKind::Extraction;
    set.content = rules::Content::default();
    let decision = fixture
        .core
        .decide(RegistryCommand::InstallBuiltin { set, revision: 2 });
    assert!(matches!(
        decision.reply(),
        Err(DecideRegistryCommandError::ChangeRuleKind)
    ));
    assert!(decision.writes().is_empty());
}

#[test]
fn builtin_metadata_mutations_are_rejected_without_writes_or_publication() {
    let mut fixture = Fixture::new();
    fixture
        .commit(RegistryCommand::InstallBuiltin {
            set: builtin("Builtin"),
            revision: 1,
        })
        .expect("builtin");
    let snapshot = fixture.core.snapshots().load();
    let decision = fixture.core.decide(RegistryCommand::Toggle {
        key: "builtin.test".parse().expect("key"),
        base_version: 1,
        enabled: Enablement::Disabled,
    });
    assert!(
        matches!(decision.reply(),Err(DecideRegistryCommandError::ReservedSet {key}) if key.as_str() == "builtin.test")
    );
    assert!(decision.writes().is_empty());
    assert!(Arc::ptr_eq(&snapshot, &fixture.core.snapshots().load()));
}

#[test]
fn disposable_candidate_matches_a_committed_snapshot_without_publication() {
    let mut fixture = Fixture::new();
    let before = fixture.core.snapshots().load();
    let draft = fixture
        .core
        .decide(apply("user.test", "Draft", 0))
        .into_draft()
        .expect("privacy draft");
    assert!(Arc::ptr_eq(&before, &fixture.core.snapshots().load()));
    assert!(fixture.core.state().sets().is_empty());
    assert_eq!(draft.writes.len(), 1);
    fixture
        .commit(apply("user.test", "Draft", 0))
        .expect("same command");
    let committed = fixture.core.snapshots().load();
    assert_eq!(draft.snapshot.hashes(), committed.hashes());
    assert_eq!(draft.snapshot.epoch(), committed.epoch());
    let key = "user.test".parse().expect("key");
    assert_eq!(
        draft
            .snapshot
            .state()
            .sets()
            .get(&key)
            .expect("retained rule set")
            .versions,
        committed
            .state()
            .sets()
            .get(&key)
            .expect("retained rule set")
            .versions
    );
}

fn machine_set(key: &str, chain: i64, generation: i64, ids: &[&str]) -> RuleSet {
    let entries=ids.iter().map(|id|format!("[[rule]]\nid='{id}'\nlabel='Allow {id}'\nwhen=[{{field='app.exe_name',op='equals',value='{id}.exe'}}]\n")).collect::<String>();
    RuleSet::parse("precedent.toml",&format!("format='quartz-rules/1'\n[set]\nkey='{key}'\nkind='precedent'\nname='Machine precedents'\nprecedent={{chain_id={chain},chain_generation={generation}}}\n{entries}"),ParseContext{origin:RuleOrigin::User,references:&ReferenceCatalog::default()}).expect("machine set")
}
fn commit_precedent(core: &mut RuleRegistry, set: RuleSet, base: u32) {
    let DecisionParts { reply, outcome, .. } = core.decide_precedent_append(set, base).into_parts();
    reply.expect("append decision");
    core.committed(outcome.expect("commit token"))
        .expect("publish append");
}

#[test]
fn generic_edit_commands_reject_precedents_with_a_fixed_code() {
    let mut core = RuleRegistry::from_state(RegistryState::default()).expect("registry");
    let set = machine_set("user.chain", 1, 0, &["one"]);
    for import in [false, true] {
        let key = set.header.key.parse().expect("key");
        let file = "machine.toml".into();
        let text = set.canonical_text();
        let command = if import {
            RegistryCommand::Import {
                key,
                file,
                text,
                base_version: 0,
            }
        } else {
            RegistryCommand::Apply {
                key,
                file,
                text,
                base_version: 0,
            }
        };
        let decision = core.decide(command);
        assert!(decision.writes().is_empty());
        assert_eq!(
            decision
                .reply()
                .as_ref()
                .expect_err("generic creation denied")
                .validation_code(),
            Some(rules::DiagnosticCode::Conflict)
        );
    }
    commit_precedent(&mut core, set.clone(), 0);
    let before = core.snapshots().load();
    for command in [
        RegistryCommand::Apply {
            key: "user.chain".parse().expect("key"),
            file: "edit.toml".into(),
            text: set.canonical_text(),
            base_version: 1,
        },
        RegistryCommand::Toggle {
            key: "user.chain".parse().expect("key"),
            base_version: 1,
            enabled: Enablement::Disabled,
        },
        RegistryCommand::Delete {
            key: "user.chain".parse().expect("key"),
            base_version: 1,
        },
    ] {
        let decision = core.decide(command);
        assert!(decision.writes().is_empty());
        assert_eq!(
            decision
                .reply()
                .as_ref()
                .expect_err("immutable")
                .validation_code(),
            Some(rules::DiagnosticCode::Conflict)
        );
        assert!(Arc::ptr_eq(&before, &core.snapshots().load()));
    }
}

#[test]
fn precedent_successors_only_append_and_reject_stale_or_changed_ownership() {
    let mut core = RuleRegistry::from_state(RegistryState::default()).expect("registry");
    commit_precedent(&mut core, machine_set("user.chain", 1, 0, &["one"]), 0);
    let before = core.snapshots().load();
    for candidate in [
        machine_set("user.chain", 1, 0, &[]),
        machine_set("user.chain", 1, 0, &["other"]),
        machine_set("user.chain", 1, 0, &["two", "one"]),
        machine_set("user.chain", 1, 1, &["one", "two"]),
    ] {
        let decision = core.decide_precedent_append(candidate, 1);
        assert!(decision.writes().is_empty());
        assert_eq!(
            decision
                .reply()
                .as_ref()
                .expect_err("invalid append")
                .validation_code(),
            Some(rules::DiagnosticCode::Conflict)
        );
        assert!(Arc::ptr_eq(&before, &core.snapshots().load()));
    }
    let stale = core.decide_precedent_append(machine_set("user.chain", 1, 0, &["one", "two"]), 0);
    assert_eq!(
        stale.reply().as_ref().expect_err("stale").code(),
        Some(RuleWriteCode::RuleSetStale)
    );
    commit_precedent(
        &mut core,
        machine_set("user.chain", 1, 0, &["one", "two"]),
        1,
    );
    assert_eq!(
        core.state()
            .version(&"user.chain".parse().expect("key"), 1)
            .expect("history")
            .content
            .rule
            .len(),
        1
    );
    assert_eq!(
        core.state()
            .sets()
            .get(&"user.chain".parse().expect("key"))
            .expect("retained rule set")
            .current
            .set
            .content
            .rule
            .len(),
        2
    );
    let duplicate = core.decide_precedent_append(machine_set("user.duplicate", 1, 0, &["one"]), 0);
    assert_eq!(
        duplicate
            .reply()
            .as_ref()
            .expect_err("duplicate owner")
            .validation_code(),
        Some(rules::DiagnosticCode::Ref)
    );
}

#[test]
fn precedent_snapshots_isolate_chains_and_generations_and_preserve_capture_hashes() {
    let mut core = RuleRegistry::from_state(RegistryState::default()).expect("registry");
    let hashes = core.snapshots().load().hashes().clone();
    for (key, chain, generation, id) in [
        ("user.old", 1, 0, "old"),
        ("user.new", 1, 1, "new"),
        ("user.other", 2, 0, "other"),
    ] {
        commit_precedent(&mut core, machine_set(key, chain, generation, &[id]), 0);
    }
    let snapshot = core.snapshots().load();
    let mut fields = FieldSnapshot::default();
    fields.text.insert(Field::ExeName, NfcText::new("old.exe"));
    let old = PrecedentBinding::new(ChainId(1), 0).expect("binding");
    let new = PrecedentBinding::new(ChainId(1), 1).expect("binding");
    assert!(
        snapshot
            .precedents(old)
            .expect("old conditions")
            .evaluate(&fields)
            .selected
            .is_some()
    );
    assert!(
        snapshot
            .precedents(new)
            .expect("new conditions")
            .evaluate(&fields)
            .selected
            .is_none()
    );
    assert!(
        snapshot
            .precedents(PrecedentBinding::new(ChainId(3), 0).expect("binding"))
            .is_none()
    );
    assert_ne!(snapshot.precedent_hash(old), snapshot.precedent_hash(new));
    assert_eq!(snapshot.hashes(), &hashes);
    let reloaded = RuleRegistry::from_state(core.state().clone()).expect("rebuild snapshot");
    assert_eq!(
        reloaded.snapshots().load().precedent_hash(old),
        snapshot.precedent_hash(old)
    );
    let damaged = core.state().clone();
    let mut sets = damaged.sets().clone();
    let entry = sets
        .get_mut(&"user.old".parse().expect("key"))
        .expect("entry");
    entry.deletion = RuleSetDeletion::Deleted;
    assert!(matches!(
        RuleRegistry::from_state(RegistryState::new(sets, damaged.references().clone())),
        Err(CreateRuleRegistryError::Protocol { .. })
    ));
}

#[test]
fn policy_check_commands_publish_deferred_queries_without_changing_capture_hashes() {
    let mut fixture = Fixture::new();
    let hashes = fixture.core.snapshots().load().hashes().clone();
    let text = "format='quartz-rules/1'\n[set]\nkey='user.policy'\nkind='policy_check'\nname='First activity'\n[[rule]]\nid='first'\nlabel='Early activity'\npredicate={kind='active_time',edge='first',comparison='before',time='09:00'}\n";
    fixture
        .commit(RegistryCommand::Apply {
            key: "user.policy".parse().expect("key"),
            file: "policy.toml".into(),
            text: text.into(),
            base_version: 0,
        })
        .expect("policy check save");
    let snapshot = fixture.core.snapshots().load();
    assert_eq!(snapshot.hashes(), &hashes);
    assert!(snapshot.family_hash(RuleKind::PolicyCheck).is_some());
    let result = snapshot.policy_check().evaluate(&FieldSnapshot::default());
    assert!(result.selected.is_none());
    assert_eq!(
        result.rules[0].status,
        rules::RuleStatus::AwaitingPolicyEvaluation
    );
}

#[test]
fn commit_publishes_the_compiled_draft_and_preserves_old_readers() {
    let mut fixture = Fixture::new();
    fixture
        .commit(apply("user.test", "Original", 0))
        .expect("initial revision");
    let old = fixture.core.snapshots().load();
    let decision = fixture.core.decide(apply("user.test", "Draft", 1));
    let candidate = &decision.outcome.as_ref().expect("candidate").snapshot;
    let candidate_address = Arc::as_ptr(candidate);
    let expected_hashes = candidate.hashes().clone();
    let expected_epoch = candidate.epoch();
    let mut fields = FieldSnapshot::default();
    fields
        .text
        .insert(Field::ExeName, NfcText::new("quartz-test.exe"));
    let expected_privacy = candidate.privacy().evaluate(&fields).privacy;
    let DecisionParts {
        writes, outcome, ..
    } = decision.into_parts();
    let mut outcome = outcome.expect("commit token");
    outcome.record_commit_time(&writes, 1234);
    fixture.core.committed(outcome).expect("commit");
    let published = fixture.core.snapshots().load();
    assert_eq!(
        Arc::as_ptr(&published),
        candidate_address,
        "publication must reuse the compiled allocation"
    );
    assert_eq!(published.hashes(), &expected_hashes);
    assert_eq!(published.epoch(), expected_epoch);
    assert_eq!(
        published.privacy().evaluate(&fields).privacy,
        expected_privacy
    );
    let key = "user.test".parse().expect("key");
    assert_eq!(
        published
            .state()
            .version(&key, 2)
            .expect("published revision")
            .created_utc_ms,
        Some(1234)
    );
    assert_eq!(
        fixture
            .core
            .state()
            .version(&key, 2)
            .expect("registry revision")
            .created_utc_ms,
        Some(1234)
    );
    assert!(
        old.state().version(&key, 2).is_none(),
        "retained readers cannot see the new revision"
    );
    assert_eq!(
        old.state()
            .version(&key, 1)
            .expect("old revision")
            .created_utc_ms,
        None
    );
    assert_eq!(old.epoch().get(), 1);
}

#[test]
fn unchanged_builtin_validation_reuses_the_current_snapshot() {
    let mut fixture = Fixture::new();
    fixture
        .commit(RegistryCommand::InstallBuiltin {
            set: builtin("Original"),
            revision: 1,
        })
        .expect("install");
    let current = fixture.core.snapshots().load();
    let draft = fixture
        .core
        .decide(RegistryCommand::InstallBuiltin {
            set: builtin("Original"),
            revision: 1,
        })
        .into_draft()
        .expect("unchanged draft");
    assert!(draft.writes.is_empty());
    assert!(Arc::ptr_eq(&draft.snapshot, &current));
}
