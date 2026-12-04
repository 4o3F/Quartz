use super::*;
use quartz_schema::{
    RuleField, RuleOperator,
    query::QueryVersions,
    rules::{
        AuthoredRuleKind, MutatedRuleSet, RuleCondition, RuleEntryContent, RuleEntryKind,
        RuleEntryState, RuleMatch, RuleProvenance, RuleSetCounts, RuleSetEntry, RuleSetNode,
        RuleSetSource, RuleSetWarning, RuleSetsGetResponse, RuleSetsTreeResponse,
        RuleSetsWriteResponse, RuleWarningCode,
    },
};

fn node(
    key: &str,
    parent: Option<&str>,
    source: RuleSetSource,
    enabled: bool,
    counts: RuleSetCounts,
) -> RuleSetNode {
    RuleSetNode {
        key: key.to_owned(),
        name: format!("Set {key}"),
        parent: parent.map(str::to_owned),
        version: 2,
        enabled,
        sibling_order: 0,
        source,
        counts,
        warnings: Vec::new(),
    }
}

fn tree_response(nodes: Vec<RuleSetNode>) -> RuleSetsTreeResponse {
    RuleSetsTreeResponse {
        kind: AuthoredRuleKind::Classification,
        effective_version: "eff-v1".to_owned(),
        nodes,
        versions: QueryVersions("v1".to_owned()),
        truncated: false,
    }
}

fn get_response(key: &str, label: &str) -> RuleSetsGetResponse {
    RuleSetsGetResponse {
        key: key.to_owned(),
        name: format!("Set {key}"),
        version: 2,
        parent_version: Some(1),
        entries: vec![RuleSetEntry {
            entry_kind: RuleEntryKind::Rule,
            content: RuleEntryContent {
                id: Some("editor".to_owned()),
                target: None,
                reason: None,
                label: Some(label.to_owned()),
                priority: Some(50),
                detector: None,
                languages: None,
                verified: None,
                label_key: None,
                category: None,
                r#match: Some(RuleMatch::All),
                when: Some(vec![RuleCondition {
                    field: RuleField::ExeName,
                    op: RuleOperator::Equals,
                    value: "code.exe".to_owned(),
                    case_sensitive: false,
                    negate: false,
                }]),
                app: None,
                pattern: None,
                window_title: None,
                web: None,
                predicate: None,
                caps: None,
            },
            provenance: vec![RuleProvenance {
                key: key.to_owned(),
                version: 2,
                id: "editor".to_owned(),
            }],
            state: RuleEntryState::Effective,
        }],
        versions: QueryVersions("v1".to_owned()),
        truncated: false,
    }
}

fn loaded_page() -> RulesPage {
    let mut page = RulesPage::new();
    let RulesEffect::LoadTree { generation } = page.open() else {
        panic!("opening the page must load the tree");
    };
    let mut parent = node(
        "builtin.classification",
        None,
        RuleSetSource::Builtin,
        true,
        RuleSetCounts {
            added: 10,
            overridden: 0,
            disabled: 0,
        },
    );
    parent.warnings.push(RuleSetWarning {
        code: RuleWarningCode::Conflict,
        target: "builtin.classification/x".to_owned(),
    });
    let child = node(
        "user.tweaks",
        Some("builtin.classification"),
        RuleSetSource::User,
        true,
        RuleSetCounts {
            added: 2,
            overridden: 1,
            disabled: 0,
        },
    );
    let disabled_branch = node(
        "user.exam",
        Some("builtin.classification"),
        RuleSetSource::User,
        false,
        RuleSetCounts {
            added: 1,
            overridden: 0,
            disabled: 1,
        },
    );
    let disabled_leaf = node(
        "user.exam.leaf",
        Some("user.exam"),
        RuleSetSource::User,
        true,
        RuleSetCounts {
            added: 1,
            overridden: 0,
            disabled: 0,
        },
    );
    let effect = page.apply_tree_loaded(
        generation,
        Ok(vec![tree_response(vec![
            parent,
            child,
            disabled_branch,
            disabled_leaf,
        ])]),
    );
    assert!(matches!(effect, RulesEffect::LoadDetail { .. }));
    page
}

#[test]
fn tree_mapping_marks_builtin_user_disabled_subtree_and_overrides() {
    let page = loaded_page();
    let tree = page.tree().expect("tree loaded");
    assert_eq!(tree.node_count(), 4);
    let rows = page.flat_rows();
    assert_eq!(rows.len(), 4);

    let builtin = rows.first().expect("builtin root");
    assert_eq!(builtin.node.key, "builtin.classification");
    assert_eq!(builtin.node.parent, None);
    assert_eq!(builtin.node.kind, AuthoredRuleKind::Classification);
    assert_eq!(builtin.depth, 0);
    assert_eq!(builtin.node.source, RuleSetSource::Builtin);
    assert_eq!(builtin.node.enablement, NodeEnablement::Enabled);
    assert_eq!(
        builtin.node.override_marker,
        OverrideMarker::OverriddenByChild
    );
    assert_eq!(builtin.node.counts.added, 10);
    assert_eq!(builtin.node.warnings.len(), 1);
    assert!(!tree.truncated);

    let tweaks = rows.get(1).expect("user tweaks");
    assert_eq!(tweaks.node.key, "user.tweaks");
    assert_eq!(
        tweaks.node.parent.as_deref(),
        Some("builtin.classification")
    );
    assert_eq!(tweaks.depth, 1);
    assert_eq!(tweaks.node.source, RuleSetSource::User);
    assert_eq!(tweaks.node.enablement, NodeEnablement::Enabled);
    assert_eq!(
        tweaks.node.override_marker,
        OverrideMarker::OverridesAncestor
    );

    let exam = rows.get(2).expect("disabled parent");
    assert_eq!(exam.node.key, "user.exam");
    assert_eq!(exam.depth, 1);
    assert_eq!(exam.node.enablement, NodeEnablement::Disabled);
    assert!(!exam.node.enablement.is_effective());

    let leaf = rows.get(3).expect("disabled subtree child");
    assert_eq!(leaf.node.key, "user.exam.leaf");
    assert_eq!(leaf.depth, 2);
    assert_eq!(leaf.node.enablement, NodeEnablement::DisabledByParent);
    assert!(!leaf.node.enablement.is_effective());
}

#[test]
fn late_get_response_for_previous_selection_is_ignored() {
    let mut page = loaded_page();
    let RulesEffect::LoadDetail {
        generation: first_gen,
        ..
    } = page.select("builtin.classification".to_owned())
    else {
        panic!("selecting first set requests detail");
    };
    let RulesEffect::LoadDetail {
        generation: second_gen,
        ..
    } = page.select("user.tweaks".to_owned())
    else {
        panic!("selecting second set requests detail");
    };
    assert_ne!(first_gen, second_gen);

    page.apply_detail_loaded(
        first_gen,
        Ok(get_response("builtin.classification", "Stale builtin")),
    );
    assert!(
        matches!(page.detail_state(), LoadState::Loading),
        "late response for old generation must be ignored"
    );

    page.apply_detail_loaded(second_gen, Ok(get_response("user.tweaks", "Fresh user")));
    let LoadState::Ready(detail) = page.detail_state() else {
        panic!("current selection response must populate detail");
    };
    assert_eq!(detail.key, "user.tweaks");
    assert_eq!(detail.version, 2);
    assert_eq!(detail.parent_version, Some(1));
    assert!(!detail.truncated);
    let entry = detail.entries.first().expect("first entry");
    assert_eq!(entry.label, RuleEntryLabel::Text("Fresh user".to_owned()));
    assert_eq!(entry.entry_kind, RuleEntryKind::Rule);
    assert_eq!(entry.state, RuleEntryState::Effective);
    assert_eq!(entry.target, None);
    assert_eq!(entry.priority, Some(50));
    assert_eq!(entry.provenance.len(), 1);
    assert!(matches!(
        entry.summary,
        EntryConditionSummary::Conditions { .. }
    ));
}

#[test]
fn successful_mutation_triggers_tree_reload() {
    let mut page = loaded_page();
    assert_eq!(
        page.toggle_enabled("builtin.classification"),
        RulesEffect::None,
        "builtin sets are read-only"
    );

    let RulesEffect::Mutate {
        mutation,
        generation,
    } = page.toggle_enabled("user.tweaks")
    else {
        panic!("toggling user set emits mutation");
    };
    assert!(matches!(
        mutation,
        RulesMutation::SetEnabled(wire::rules::RuleSetsSetEnabledRequest {
            ref key,
            enabled: false,
            ..
        }) if key == "user.tweaks"
    ));
    assert_eq!(page.mutating(), MutationActivity::Busy);

    let reload = page.apply_mutation_finished(
        generation,
        Ok(RuleSetsWriteResponse {
            sets: vec![MutatedRuleSet {
                key: "user.tweaks".to_owned(),
                version: 3,
                deleted: false,
            }],
            versions: QueryVersions("v2".to_owned()),
        }),
    );
    assert_eq!(page.mutating(), MutationActivity::Idle);
    assert!(
        matches!(reload, RulesEffect::LoadTree { .. }),
        "mutation success must trigger tree reload"
    );
    assert!(matches!(page.tree_state(), LoadState::Loading));
}

#[test]
fn delete_without_inline_confirm_does_nothing_until_confirmed() {
    let mut page = loaded_page();
    assert_eq!(
        page.confirm_delete("user.tweaks"),
        RulesEffect::None,
        "delete without prior confirm request must do nothing"
    );
    assert_eq!(page.delete_confirmation(), &DeleteConfirmation::Idle);

    page.request_delete("user.exam");
    assert_eq!(
        page.delete_confirmation(),
        &DeleteConfirmation::Idle,
        "user set with children cannot enter delete confirmation"
    );

    page.request_delete("user.tweaks");
    assert_eq!(
        page.delete_confirmation(),
        &DeleteConfirmation::Pending {
            key: "user.tweaks".to_owned()
        }
    );
    assert_eq!(
        page.confirm_delete("user.exam.leaf"),
        RulesEffect::None,
        "confirming a different key must do nothing"
    );

    let effect = page.confirm_delete("user.tweaks");
    assert!(matches!(
        effect,
        RulesEffect::Mutate {
            mutation: RulesMutation::Delete(wire::rules::RuleSetsDeleteRequest { ref key, .. }),
            ..
        } if key == "user.tweaks"
    ));
    assert_eq!(page.delete_confirmation(), &DeleteConfirmation::Idle);
}

#[test]
fn keyboard_selection_movement_clamps_at_tree_bounds() {
    let mut page = loaded_page();
    assert_eq!(page.selected_key(), Some("builtin.classification"));

    assert_eq!(
        page.handle_key(RulesKeyAction::Move(TreeDirection::Up)),
        RulesEffect::None,
        "moving up at the top row clamps without reloading"
    );
    assert_eq!(page.selected_key(), Some("builtin.classification"));

    for expected in ["user.tweaks", "user.exam", "user.exam.leaf"] {
        let effect = page.handle_key(RulesKeyAction::Move(TreeDirection::Down));
        assert!(matches!(effect, RulesEffect::LoadDetail { ref key, .. } if key == expected));
        assert_eq!(page.selected_key(), Some(expected));
    }

    assert_eq!(
        page.handle_key(RulesKeyAction::Move(TreeDirection::Down)),
        RulesEffect::None,
        "moving down at the last row clamps without wrapping"
    );
    assert_eq!(page.selected_key(), Some("user.exam.leaf"));

    assert!(matches!(
        page.handle_key(RulesKeyAction::Open),
        RulesEffect::LoadDetail { ref key, .. } if key == "user.exam.leaf"
    ));

    assert!(matches!(
        page.handle_key(RulesKeyAction::ToggleEnabled),
        RulesEffect::Mutate {
            mutation: RulesMutation::SetEnabled(wire::rules::RuleSetsSetEnabledRequest {
                ref key,
                enabled: false,
                ..
            }),
            ..
        } if key == "user.exam.leaf"
    ));
}

#[test]
fn stale_version_and_cancel_delete_update_page_state() {
    let mut page = loaded_page();
    let RulesEffect::LoadDetail { generation, .. } = page.select("user.tweaks".to_owned()) else {
        panic!("detail load");
    };
    let mut stale = get_response("user.tweaks", "Stale");
    stale.versions = QueryVersions("v99".to_owned());
    page.apply_detail_loaded(generation, Ok(stale));
    assert!(matches!(page.detail_state(), LoadState::Stale));

    page.request_delete("user.tweaks");
    assert!(matches!(
        page.delete_confirmation(),
        DeleteConfirmation::Pending { .. }
    ));
    assert_eq!(page.handle_key(RulesKeyAction::Cancel), RulesEffect::None);
    assert_eq!(page.delete_confirmation(), &DeleteConfirmation::Idle);
    assert_eq!(
        page.selected_node().map(|node| node.key.as_str()),
        Some("user.tweaks")
    );
    assert!(page.mutation_notice().is_none());

    let RulesEffect::Mutate { generation, .. } = page.toggle_enabled("user.tweaks") else {
        panic!("toggle mutation");
    };
    assert_eq!(
        page.apply_mutation_finished(generation, Err(LoadDataError::InvalidData)),
        RulesEffect::None
    );
    assert_eq!(
        page.mutation_notice()
            .expect("mutation notice")
            .error
            .code()
            .as_str(),
        "invalid_response"
    );

    let RulesEffect::LoadTree { generation } = page.reload_tree() else {
        panic!("reload tree");
    };
    assert_eq!(
        page.apply_tree_loaded(generation, Err(LoadDataError::InvalidData)),
        RulesEffect::None
    );
    assert!(matches!(page.tree_state(), LoadState::Failed(_)));
}

#[test]
fn rule_set_name_is_mapped_for_tree_nodes_and_detail() {
    let tree = RuleTree::from_responses(&[tree_response(vec![node(
        "user.study",
        None,
        RuleSetSource::User,
        true,
        RuleSetCounts {
            added: 1,
            overridden: 0,
            disabled: 0,
        },
    )])])
    .expect("tree");
    let found = tree.find("user.study").expect("node");
    assert_eq!(found.name, "Set user.study");

    let detail = RuleSetDetail::from_protocol(get_response("user.study", "Study"));
    assert_eq!(detail.name, "Set user.study");
}
