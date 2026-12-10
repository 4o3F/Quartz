use super::*;

#[test]
fn policy_history_uses_the_latest_result_for_each_day() {
    let object: wire::selfreg::ProtocolObjectId = "00000000-0000-4000-8000-000000000001"
        .parse()
        .expect("policy id");
    let date: wire::topic::LocalDate = "2026-11-16".parse().expect("day");
    let event = |id, kind, result| {
        serde_json::from_value::<wire::selfreg::SelfregEventRecord>(serde_json::json!({
            "id": id, "object": object, "kind": kind, "at": id,
            "logical_day":{"date":"2026-11-16","start_utc_ms":0,"end_utc_ms":86400000},
            "configuration_version":1,"generation":1,"source":{"kind":"user"},"evidence":{"kind":"none"},
            "payload":{"version":1,"data":{"protocol":"rsip","event":{"kind":kind,"result":result}}}
        })).expect("policy event")
    };
    let mut page = PoliciesPage {
        data: PolicyData {
            history: Some(wire::selfreg::SelfregHistoryResponse {
                events: vec![
                    event(1, "policy_lit", "pending"),
                    event(2, "policy_settled", "satisfied"),
                    event(3, "policy_settled", "unsatisfied"),
                ],
                next: None,
                version: wire::selfreg::SelfregVersion(3),
                history_complete: true,
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        page.latest_activation(&object).expect("activation").id,
        wire::selfreg::SelfregEventId(1)
    );
    assert_eq!(
        page.result_on(&object, date),
        Some(wire::selfreg::PolicyCheckResult::Unsatisfied)
    );
    let results = page.recent_results(&object, date);
    assert_eq!(results.len(), 14);
    assert_eq!(results.last(), Some(&1));
    assert!(results.iter().take(13).all(|state| *state == 3));
    if let Some(history) = &mut page.data.history {
        history.history_complete = false;
    }
    assert!(
        page.recent_results(&object, date)
            .iter()
            .take(13)
            .all(|state| *state == 2)
    );
}
#[test]
fn policies_history_reads_activation_and_results_from_wire_fixture() {
    use wire::selfreg::{PolicyCheckResult, ProtocolEventKind};
    let history: wire::selfreg::SelfregHistoryResponse = serde_json::from_str(include_str!(
        "../../../../../quartz-protocol/tests/fixtures/selfreg-history.json"
    ))
    .expect("history fixture");
    for event in history.events {
        let kind = event.payload.kind();
        let expected_result = match kind {
            Some(ProtocolEventKind::PolicyStrengthReset)
            | Some(ProtocolEventKind::PolicyGroupMemberFailed) => {
                Some(PolicyCheckResult::Unsatisfied)
            }
            Some(ProtocolEventKind::PolicySettled) => Some(event.payload.policy_result()),
            Some(ProtocolEventKind::SettlementDeferred) => Some(PolicyCheckResult::Unknown),
            _ => None,
        };
        let activation = matches!(
            kind,
            Some(ProtocolEventKind::PolicyLit)
                | Some(ProtocolEventKind::PolicyGroupCreated)
                | Some(ProtocolEventKind::PolicyGroupMemberRelit)
        );
        let object = event.object.clone();
        let date = event.logical_day.date;
        let id = event.id;
        let page = PoliciesPage {
            data: PolicyData {
                history: Some(wire::selfreg::SelfregHistoryResponse {
                    events: vec![event],
                    next: None,
                    version: wire::selfreg::SelfregVersion(1),
                    history_complete: true,
                }),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            page.latest_activation(&object).map(|event| event.id),
            activation.then_some(id),
            "{kind:?}"
        );
        assert_eq!(page.result_on(&object, date), expected_result, "{kind:?}");
    }
}
#[test]
fn extinguish_preview_expires_at_five_minutes_and_rejects_clock_rollback() {
    let policy = "00000000-0000-4000-8000-000000000001"
        .parse()
        .expect("policy id");
    let uuid: wire::selfreg::SelfregRequestUuid = "00000000-0000-4000-8000-000000000002"
        .parse()
        .expect("request id");
    let mut page = PoliciesPage::default();
    assert!(page.accept_preview(
        policy,
        wire::selfreg::PolicyPreviewExtinguishResponse {
            token: wire::selfreg::SelfregPreviewToken("ticket".into()),
            policies: vec!["00000000-0000-4000-8000-000000000001".parse().expect("policy id")],
            version: wire::selfreg::SelfregVersion(0)
        },
        100
    ));
    let policy = page
        .preview_policies()
        .expect("affected policies")
        .first()
        .expect("root policy");
    assert!(!page.can_extinguish(policy, 99));
    assert!(page.can_extinguish(policy, 300_099));
    assert!(
        page.extinguish_request(uuid.clone(), policy, 300_099)
            .is_some()
    );
    assert!(!page.can_extinguish(policy, 300_100));
    assert!(page.extinguish_request(uuid, policy, 300_100).is_none());
}
#[test]
fn daily_limit_and_versioned_preview() {
    let mut page = PoliciesPage {
        data: PolicyData {
            lit_today: true,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(!page.can_light());
    page.data.lit_today = false;
    assert!(page.can_light());
    let policy: wire::selfreg::ProtocolObjectId =
        "00000000-0000-4000-8000-000000000001".parse().expect("id");
    let response = wire::selfreg::PolicyPreviewExtinguishResponse {
        token: wire::selfreg::SelfregPreviewToken("ticket".into()),
        policies: vec![policy.clone()],
        version: wire::selfreg::SelfregVersion(0),
    };
    assert!(page.accept_preview(policy.clone(), response, 100));
    let uuid: wire::selfreg::SelfregRequestUuid =
        "00000000-0000-4000-8000-000000000002".parse().expect("id");
    assert!(page.extinguish_request(uuid, &policy, 101).is_some());
    let uuid: wire::selfreg::SelfregRequestUuid =
        "00000000-0000-4000-8000-000000000002".parse().expect("id");
    assert!(page.extinguish_request(uuid, &policy, 600_100).is_none());
}
#[test]
fn tree_retains_depth_and_internalization_and_suggestions_do_not_settle() {
    let tree: wire::selfreg::PolicyTreeResponse = serde_json::from_value(serde_json::json!({
        "nodes": [
            {
                "policy": {
                    "definition": {
                        "version": 1,
                        "id": "00000000-0000-4000-8000-000000000001",
                        "name": "Walk",
                        "description": "Daily walk",
                        "kind": "active",
                        "evaluation": {
                            "kind": "manual"
                        }
                    },
                    "configuration_version": 1,
                    "generation": 1,
                    "parent": null,
                    "lit": true,
                    "archived": false,
                    "internalized_days": 12
                },
                "depth": 7
            }
        ],
        "lit_today": true,
        "logical_day": {
            "date": "2026-11-29",
            "start_utc_ms": 0,
            "end_utc_ms": 86400000
        },
        "version": 3
    }))
    .expect("tree");
    let mut page = PoliciesPage::default();
    page.apply_tree(tree);
    assert!(!page.can_light());
    assert_eq!(page.data.rows.first().expect("row").depth, 7);
    let before = page.data.rows.clone();
    page.apply_suggestions(wire::selfreg::PolicyEvaluateResponse {
        suggestions: vec![],
        next: None,
        version: wire::selfreg::SelfregVersion(3),
    });
    assert_eq!(page.data.rows, before);
    assert_eq!(
        page.data
            .rows
            .first()
            .expect("row")
            .policy
            .internalized_days,
        12
    );
    let policy = page
        .data
        .rows
        .first()
        .expect("row")
        .policy
        .definition
        .id
        .clone();
    assert!(!page.accept_preview(
        policy.clone(),
        wire::selfreg::PolicyPreviewExtinguishResponse {
            token: wire::selfreg::SelfregPreviewToken("ticket".into()),
            policies: vec![policy],
            version: wire::selfreg::SelfregVersion(2)
        },
        0
    ));
}

#[test]
fn settlement_requires_every_choice_and_skips_completed_writes_on_retry() {
    let first = "00000000-0000-4000-8000-000000000001"
        .parse::<wire::selfreg::ProtocolObjectId>()
        .expect("first id");
    let second = "00000000-0000-4000-8000-000000000002"
        .parse::<wire::selfreg::ProtocolObjectId>()
        .expect("second id");
    let mut choices = std::collections::BTreeMap::new();
    let mut completed = std::collections::BTreeSet::new();
    choices.insert(first.clone(), wire::selfreg::PolicyCheckResult::Satisfied);
    assert!(selected_policy_results([&first, &second], &choices, &completed).is_none());
    choices.insert(second.clone(), wire::selfreg::PolicyCheckResult::Unknown);
    assert_eq!(
        selected_policy_results([&first, &second], &choices, &completed),
        Some(vec![
            (first.clone(), wire::selfreg::PolicyCheckResult::Satisfied),
            (second.clone(), wire::selfreg::PolicyCheckResult::Unknown)
        ])
    );
    completed.insert(first.clone());
    assert_eq!(
        selected_policy_results([&first, &second], &choices, &completed),
        Some(vec![(second, wire::selfreg::PolicyCheckResult::Unknown)])
    );
}

fn id(number: u8) -> wire::selfreg::ProtocolObjectId {
    format!("00000000-0000-4000-8000-{number:012}")
        .parse()
        .expect("object id")
}
fn uuid() -> wire::selfreg::SelfregRequestUuid {
    wire::selfreg::SelfregRequestUuid(id(9).0)
}
fn enabled_page() -> SelfRegPage {
    let mut page = SelfRegPage::default();
    page.data.snapshot = Some(serde_json::from_value(serde_json::json!({"instance_id":"test","version":1,"enabled":true,"focus":[],"policies":[],"pending_count":0,"logical_day":{"date":"2026-11-29","start_utc_ms":0,"end_utc_ms":86400000}})).expect("snapshot"))
    ;
    page.session.instance = Some(wire::InstanceId("test".into()));
    page.set_loaded_version(Some(wire::selfreg::SelfregVersion(1)));
    page
}
#[test]
fn policy_definitions_validate_rule_references() {
    let mut policy = PolicyForm::new(id(3));
    policy.name = "Walk".into();
    policy.description = "Daily walk".into();
    policy.evaluation = Evaluation::Automatic;
    assert_eq!(
        policy.definition().expect_err("reference"),
        Msg::SelfregFormRuleError
    );
    policy.rule_name = "user.checks/walk".into();
    assert!(policy.definition().is_ok());
}

#[test]
fn accepted_page_updates_policy_sections_and_appends_policy_history() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../quartz-protocol/tests/fixtures/selfreg-page.json"
    ))
    .expect("page fixture");
    let response: wire::selfreg::SelfregPageResponse =
        serde_json::from_value(fixture.get("response").expect("response").clone())
            .expect("page response");
    let mut screen = SelfRegPage::default();
    assert!(matches!(
        screen.apply_page(response.clone(), None, None, 100),
        super::super::chains::Effect::RefreshReviewTarget
    ));
    assert_eq!(screen.policies.data.rows, response.tree.nodes);
    assert_eq!(screen.policies.data.library, response.library.policies);
    assert_eq!(screen.policies.data.lit_today, response.tree.lit_today);
    assert_eq!(
        screen.policies.settlement.day.as_ref(),
        Some(&response.review.logical_day)
    );
    let mut update = response.clone();
    update.version.0 += 1;
    for version in [
        &mut update.chains.version,
        &mut update.history.version,
        &mut update.tree.version,
        &mut update.library.version,
        &mut update.review.version,
        &mut update.policy_history.version,
    ] {
        *version = update.version;
    }
    update
        .policy_history
        .events
        .first_mut()
        .expect("policy event")
        .id = wire::selfreg::SelfregEventId(44);
    update.policy_history.history_complete = false;
    let mut history = response.policy_history;
    history.events.extend(update.policy_history.events.clone());
    history.version = update.version;
    history.history_complete = false;
    assert!(matches!(
        screen.apply_page(
            update,
            Some(wire::selfreg::SelfregEventId(1)),
            Some(wire::selfreg::SelfregEventId(2)),
            200,
        ),
        super::super::chains::Effect::RefreshReviewTarget
    ));
    assert_eq!(screen.policies.data.history.as_ref(), Some(&history));
}
#[test]
fn daily_limit_and_extinguish_confirmation_use_the_preview_ticket() {
    let mut page = enabled_page();
    page.policies.data.lit_today = true;
    assert!(page.light_write(id(3), uuid()).is_none());
    page.policies.data.version = wire::selfreg::SelfregVersion(1);
    assert!(page.policies.accept_preview(
        id(3),
        wire::selfreg::PolicyPreviewExtinguishResponse {
            token: wire::selfreg::SelfregPreviewToken("preview".into()),
            policies: vec![id(3), id(4)],
            version: wire::selfreg::SelfregVersion(1)
        },
        100
    ));
    page.policies.dialog.panel = Some(PolicyPanel::Extinguish(id(3)));
    let Some(PolicyWrite::Extinguish(request)) = page.extinguish_write(uuid(), 101) else {
        panic!("extinguish")
    };
    assert_eq!(request.preview_token.0, "preview");
    assert_eq!(
        request.confirmation,
        wire::selfreg::UserConfirmation::Confirmed
    );
    assert!(page.extinguish_write(uuid(), 600100).is_none());
}
#[test]
fn stale_preview_version_cannot_extinguish_a_new_snapshot() {
    let mut page = enabled_page();
    page.policies.data.version = wire::selfreg::SelfregVersion(1);
    assert!(page.policies.accept_preview(
        id(3),
        wire::selfreg::PolicyPreviewExtinguishResponse {
            token: wire::selfreg::SelfregPreviewToken("ticket".into()),
            policies: vec![id(3)],
            version: wire::selfreg::SelfregVersion(1)
        },
        100
    ));
    page.policies.dialog.panel = Some(PolicyPanel::Extinguish(id(3)));
    page.data.snapshot.as_mut().expect("snapshot").version = wire::selfreg::SelfregVersion(2);
    assert!(page.extinguish_write(uuid(), 101).is_none());
}

fn policy(number: u8) -> wire::selfreg::PolicyState {
    serde_json::from_value(serde_json::json!({
        "definition": {"version":1,"id":id(number),"name":"Walk","description":"Daily walk","kind":"active","evaluation":{"kind":"manual"}},
        "configuration_version":1,"generation":1,"parent":null,"lit":true,"archived":false,"internalized_days":12
    })).expect("policy state")
}
fn settlement_page() -> SelfRegPage {
    let mut page = enabled_page();
    page.policies.settlement.day = page.data.snapshot.as_ref().map(|s| s.logical_day.clone());
    page.policies.dialog.panel = Some(PolicyPanel::Settle(id(1)));
    page.policies.data.rows = vec![wire::selfreg::PolicyTreeRow {
        policy: policy(1),
        depth: 0,
    }];
    page
}

#[test]
fn create_and_update_preserve_definition_and_use_their_existing_version_rules() {
    let mut page = enabled_page();
    let mut form = PolicyForm::new(id(3));
    assert!(matches!(page.save_policy(&form, uuid()), Effect::None));
    assert_eq!(page.draft.validation, Some(Msg::SelfregFormNameError));
    form.name = " Walk ".into();
    assert!(matches!(page.save_policy(&form, uuid()), Effect::None));
    assert_eq!(
        page.draft.validation,
        Some(Msg::SelfregFormDescriptionError)
    );
    form.description = "Daily walk".into();
    let definition = form.definition().expect("valid definition");
    let Effect::SendWrite(PolicyWrite::PolicyCreate(request)) = page.save_policy(&form, uuid())
    else {
        panic!("create request");
    };
    assert_eq!(request.definition, definition);
    assert_eq!(
        request.expected_version,
        wire::selfreg::SELFREG_CREATE_VERSION
    );
    let form = PolicyForm::edit(definition.clone());
    let Effect::SendWrite(PolicyWrite::PolicyUpdate(request)) = page.save_policy(&form, uuid())
    else {
        panic!("update request");
    };
    assert_eq!(request.definition, definition);
    assert_eq!(request.expected_version, wire::selfreg::SelfregVersion(1));
}

#[test]
fn automatic_strengthenable_form_round_trips_and_validates_description() {
    let mut form = PolicyForm::new(id(3));
    form.name = "Walk".into();
    form.description = "Daily walk".into();
    form.evaluation = Evaluation::Suggestion;
    form.rule_name = "user.checks/walk".into();
    form.rule_version = "4".into();
    form.strengthenable = true;
    assert_eq!(
        form.definition().expect_err("missing strength description"),
        Msg::PolicyStrengthenDescriptionRequired
    );
    form.strength_description = "Earlier each level".into();
    let definition = form.definition().expect("definition");
    assert_eq!(
        PolicyForm::edit(definition.clone())
            .definition()
            .expect("round trip"),
        definition
    );
    form.strength_description = "文".repeat(201);
    assert_eq!(
        form.definition().expect_err("description over limit"),
        Msg::PolicyStrengthenDescriptionRequired
    );
    form.rule_version = "0".into();
    assert_eq!(
        form.definition().expect_err("zero version"),
        Msg::SelfregFormRuleError
    );
}

#[test]
fn lighting_uses_selected_parent_and_rejects_stale_archived_or_lit_entries() {
    let mut page = enabled_page();
    page.policies.data.version = wire::selfreg::SelfregVersion(1);
    page.policies.tree.parent = Some(id(2));
    let mut entry = policy(3);
    entry.lit = false;
    page.policies.data.library.push(entry);
    let Some(PolicyWrite::Light(request)) = page.light_write(id(3), uuid()) else {
        panic!("light request");
    };
    assert_eq!(request.parent, Some(id(2)));
    assert_eq!(request.expected_version, wire::selfreg::SelfregVersion(1));
    assert!(request.explanation.is_none());
    page.policies
        .data
        .library
        .first_mut()
        .expect("library entry")
        .archived = true;
    assert!(page.light_write(id(3), uuid()).is_none());
    page.policies
        .data
        .library
        .first_mut()
        .expect("library entry")
        .archived = false;
    page.policies
        .data
        .library
        .first_mut()
        .expect("library entry")
        .lit = true;
    assert!(page.light_write(id(3), uuid()).is_none());
    page.policies
        .data
        .library
        .first_mut()
        .expect("library entry")
        .lit = false;
    page.policies.data.version = wire::selfreg::SelfregVersion(0);
    assert!(page.light_write(id(3), uuid()).is_none());
}

#[test]
fn group_selection_clamps_tolerance_and_builds_sorted_members() {
    let mut page = enabled_page();
    page.policies.open_group();
    page.policies.group.name = " Evening ".into();
    page.policies.toggle_group_member(&id(3));
    assert!(!page.policies.group_valid());
    page.policies.toggle_group_member(&id(1));
    assert!(page.policies.group_valid());
    assert!(page.policies.tolerance_available(true));
    page.policies.change_tolerance(true);
    assert!(!page.policies.tolerance_available(true));
    let Effect::SendWrite(PolicyWrite::GroupCreate(request)) =
        page.apply_group_create(id(4), uuid())
    else {
        panic!("group request");
    };
    assert_eq!(request.name, "Evening");
    assert_eq!(request.members, vec![id(1), id(3)]);
    assert_eq!(request.tolerance, 1);
    page.policies.toggle_group_member(&id(3));
    assert_eq!(page.policies.group.tolerance, 0);
}

#[test]
fn freeze_validation_and_requests_preserve_dates_reason_and_version() {
    let mut page = enabled_page();
    page.open_freeze(id(1));
    assert_eq!(page.policies.freeze.until, "2026-11-29");
    assert!(!page.freeze_valid());
    page.policies.freeze.reason = " Travel ".into();
    page.policies.freeze.until = "2026-11-28".into();
    assert!(!page.freeze_valid());
    page.policies.freeze.until = "2026-12-01".into();
    assert!(page.freeze_valid());
    let Effect::SendWrite(PolicyWrite::Freeze(request)) = page.apply_freeze(id(1), uuid()) else {
        panic!("freeze request");
    };
    assert_eq!(request.from.to_string(), "2026-11-29");
    assert_eq!(request.until.to_string(), "2026-12-01");
    assert_eq!(request.reason, "Travel");
    assert_eq!(request.expected_version, wire::selfreg::SelfregVersion(1));
    let mut entry = policy(1);
    entry.latest_satisfied = false;
    assert_eq!(
        page.policy_strength_disabled_reason(&entry),
        Some(Msg::PolicyStrengthenRequiresSatisfied)
    );
    entry.latest_satisfied = true;
    entry.last_strengthened = Some("2026-11-29".into());
    assert_eq!(
        page.policy_strength_disabled_reason(&entry),
        Some(Msg::PolicyStrengthenDailyLimit)
    );
}

#[test]
fn preview_completion_is_bound_to_instance_panel_version_and_expiry() {
    let mut page = enabled_page();
    page.policies.data.version = wire::selfreg::SelfregVersion(1);
    page.policies.settlement.extinguish = true;
    let Effect::Preview(load) = page.begin_policy_preview(id(1), 100) else {
        panic!("preview effect");
    };
    assert!(page.session.busy);
    assert!(page.policies.settlement.extinguish);
    page.session.instance = Some(wire::InstanceId("restarted".into()));
    assert!(!page.accept_policy_preview_completion(&load));
    page.session.instance = load.instance.clone();
    page.policies.dialog.panel = Some(PolicyPanel::Freeze(id(1)));
    assert!(!page.accept_policy_preview_completion(&load));
    page.policies.dialog.panel = Some(PolicyPanel::Extinguish(id(1)));
    assert!(page.accept_policy_preview_completion(&load));
    assert!(!page.session.busy);
    assert!(!page.policies.dialog.loading);
    let response = wire::selfreg::PolicyPreviewExtinguishResponse {
        token: wire::selfreg::SelfregPreviewToken("ticket".into()),
        policies: vec![id(1)],
        version: wire::selfreg::SelfregVersion(1),
    };
    assert!(matches!(
        page.finish_policy_preview(load, Ok(response)),
        Effect::PreviewExpiry(300_100)
    ));
    page.policies.settlement.day = page.data.snapshot.as_ref().map(|s| s.logical_day.clone());
    let Some(PolicyWrite::Settle(request)) = page.extinguish_write(uuid(), 101) else {
        panic!("settlement extinguish");
    };
    assert_eq!(
        request.timing,
        wire::selfreg::PolicySettlementTiming::ManualEarly
    );
    assert_eq!(
        request.unmet_action,
        wire::selfreg::PolicyUnmetAction::Extinguish
    );
    assert_eq!(request.preview_token.expect("preview token").0, "ticket");
    assert!(page.extinguish_write(uuid(), 300_100).is_none());
}

#[test]
fn closing_preview_releases_only_its_own_busy_state() {
    let mut page = enabled_page();
    assert!(matches!(
        page.begin_policy_preview(id(1), 0),
        Effect::Preview(_)
    ));
    page.close_policy_panel();
    assert!(!page.session.busy);
    assert!(!page.policies.dialog.loading);
    page.session.busy = true;
    page.close_policy_panel();
    assert!(page.session.busy);
}

#[test]
fn settlement_requires_all_choices_orders_members_before_groups_and_skips_completed() {
    let mut page = settlement_page();
    let mut group = policy(2);
    let mut member = policy(3);
    member.member_of = Some(id(2));
    group.group = Some(wire::selfreg::PolicyGroupView {
        tolerance: 0,
        members: vec![member],
    });
    page.policies.data.rows.push(wire::selfreg::PolicyTreeRow {
        policy: group,
        depth: 0,
    });
    assert!(matches!(
        page.begin_policy_settlement(|| Some(uuid())),
        Effect::None
    ));
    assert!(!page.session.busy);
    page.policies
        .select_result(id(1), wire::selfreg::PolicyCheckResult::Satisfied);
    page.policies
        .select_result(id(3), wire::selfreg::PolicyCheckResult::Unsatisfied);
    let Effect::Settle(batch) = page.begin_policy_settlement(|| Some(uuid())) else {
        panic!("settlement batch");
    };
    assert_eq!(
        batch
            .requests
            .iter()
            .map(|r| r.object.clone())
            .collect::<Vec<_>>(),
        vec![id(1), id(3), id(2)]
    );
    assert_eq!(batch.proposal, Some(id(2)));
    assert!(batch.requests.iter().all(|r| r.timing
        == wire::selfreg::PolicySettlementTiming::ManualEarly
        && r.unmet_action == wire::selfreg::PolicyUnmetAction::Keep));
    let effect = page.finish_policy_settlement(
        &batch.instance,
        wire::selfreg::SelfregVersion(2),
        vec![id(1)],
        batch.proposal,
        Some(LoadDataError::Stale),
    );
    assert!(matches!(
        effect,
        Effect::Reload {
            close_panel: false,
            error: Some(LoadDataError::Stale)
        }
    ));
    assert!(page.policies.settlement.completed.contains(&id(1)));
    assert!(page.policies.settlement.pending_group.is_none());
    let Effect::Settle(retry) = page.begin_policy_settlement(|| Some(uuid())) else {
        panic!("retry batch");
    };
    assert_eq!(
        retry
            .requests
            .iter()
            .map(|r| r.object.clone())
            .collect::<Vec<_>>(),
        vec![id(3), id(2)]
    );
    assert!(
        retry
            .requests
            .iter()
            .all(|r| r.expected_version == wire::selfreg::SelfregVersion(2))
    );
    let effect = page.finish_policy_settlement(
        &retry.instance,
        wire::selfreg::SelfregVersion(4),
        vec![id(3), id(2)],
        retry.proposal,
        None,
    );
    assert!(matches!(
        effect,
        Effect::Reload {
            close_panel: true,
            error: None
        }
    ));
    assert!(page.policies.dialog.panel.is_none());
    assert!(page.policies.settlement.results.is_empty());
    assert!(page.policies.settlement.completed.is_empty());
    assert_eq!(page.policies.settlement.pending_group, Some(id(2)));
}

#[test]
fn settlement_failure_to_allocate_ids_and_restarted_completions_leave_state_intact() {
    let mut page = settlement_page();
    page.policies
        .select_result(id(1), wire::selfreg::PolicyCheckResult::Unknown);
    assert!(matches!(
        page.begin_policy_settlement(|| None),
        Effect::None
    ));
    assert!(!page.session.busy);
    let Effect::Settle(batch) = page.begin_policy_settlement(|| Some(uuid())) else {
        panic!("settlement batch");
    };
    page.session.instance = Some(wire::InstanceId("new".into()));
    assert!(matches!(
        page.finish_policy_settlement(
            &batch.instance,
            wire::selfreg::SelfregVersion(5),
            vec![id(1)],
            None,
            None
        ),
        Effect::None
    ));
    assert!(page.policies.settlement.completed.is_empty());
    assert_eq!(
        page.data.snapshot.as_ref().expect("snapshot").version,
        wire::selfreg::SelfregVersion(1)
    );
}

#[test]
fn completed_day_settlement_skips_failed_and_frozen_policies() {
    let mut page = settlement_page();
    page.policies
        .settlement
        .day
        .as_mut()
        .expect("review day")
        .date = "2026-11-28".parse().expect("previous day");
    page.policies
        .data
        .rows
        .first_mut()
        .expect("first policy")
        .policy
        .failed = true;
    let mut frozen = policy(2);
    frozen.frozen_ranges.push(wire::selfreg::PolicyFrozenRange {
        generation: frozen.generation,
        from: "2026-11-28".into(),
        until: "2026-11-30".into(),
        reason: "Travel".into(),
        ended_early: false,
    });
    page.policies.data.rows.push(wire::selfreg::PolicyTreeRow {
        policy: frozen,
        depth: 0,
    });
    page.policies.data.rows.push(wire::selfreg::PolicyTreeRow {
        policy: policy(3),
        depth: 0,
    });
    page.policies
        .select_result(id(3), wire::selfreg::PolicyCheckResult::Unknown);
    let Effect::Settle(batch) = page.begin_policy_settlement(|| Some(uuid())) else {
        panic!("settlement batch");
    };
    assert_eq!(batch.requests.len(), 1);
    let request = batch.requests.first().expect("only request");
    assert_eq!(request.object, id(3));
    assert_eq!(
        request.timing,
        wire::selfreg::PolicySettlementTiming::CompletedDay
    );
    assert_eq!(request.result, wire::selfreg::PolicyCheckResult::Unknown);
}

#[test]
fn instance_reset_clears_policy_data_and_retains_existing_interaction_values() {
    let mut page = settlement_page();
    page.policies.tree.parent = Some(id(1));
    page.policies.tree.selected = Some(id(1));
    page.policies.group.name = "Evening".into();
    page.policies.data.version = wire::selfreg::SelfregVersion(9);
    page.policies.settlement.pending_group = Some(id(1));
    page.data.snapshot.as_mut().expect("snapshot").instance_id = wire::InstanceId("new".into());
    assert!(page.sync_instance());
    page.close_policy_panel();
    assert!(page.policies.data.rows.is_empty());
    assert_eq!(
        page.policies.data.version,
        wire::selfreg::SelfregVersion::default()
    );
    assert!(page.policies.settlement.pending_group.is_none());
    assert!(page.policies.dialog.panel.is_none());
    assert_eq!(page.policies.tree.parent, Some(id(1)));
    assert_eq!(page.policies.tree.selected, Some(id(1)));
    assert_eq!(page.policies.group.name, "Evening");
    page.disable();
    assert!(page.policies.tree.parent.is_none());
    assert!(page.policies.group.name.is_empty());
}

#[test]
fn keyboard_selection_wraps_and_library_filters_exclude_archived_and_lit_entries() {
    let mut page = settlement_page();
    page.policies.data.rows.push(wire::selfreg::PolicyTreeRow {
        policy: policy(2),
        depth: 0,
    });
    assert!(page.policies.move_selection(true));
    assert_eq!(page.policies.tree.selected, Some(id(1)));
    assert!(page.policies.move_selection(true));
    assert_eq!(page.policies.tree.selected, Some(id(2)));
    assert!(page.policies.move_selection(false));
    assert_eq!(page.policies.tree.selected, Some(id(1)));
    let mut unlit = policy(3);
    unlit.lit = false;
    let mut archived = unlit.clone();
    archived.definition.id = id(4);
    archived.archived = true;
    page.policies.data.library = vec![policy(1), unlit, archived];
    assert_eq!(
        page.policies
            .library_policies()
            .map(|p| p.definition.id.clone())
            .collect::<Vec<_>>(),
        vec![id(3)]
    );
    page.policies.data.rows.clear();
    assert!(!page.policies.move_selection(false));
}

#[test]
fn stale_preview_response_reports_an_error_and_keeps_confirmation_disabled() {
    let mut page = enabled_page();
    page.policies.data.version = wire::selfreg::SelfregVersion(1);
    let Effect::Preview(load) = page.begin_policy_preview(id(1), 100) else {
        panic!("preview load");
    };
    assert!(page.accept_policy_preview_completion(&load));
    let response = wire::selfreg::PolicyPreviewExtinguishResponse {
        token: wire::selfreg::SelfregPreviewToken("ticket".into()),
        policies: vec![id(1)],
        version: wire::selfreg::SelfregVersion(0),
    };
    assert!(matches!(
        page.finish_policy_preview(load, Ok(response)),
        Effect::None
    ));
    assert!(matches!(page.page_error(), Some(LoadDataError::Stale)));
    assert!(page.extinguish_write(uuid(), 101).is_none());
}

#[test]
fn evaluation_rejects_old_core_success_and_error_without_releasing_current_work() {
    for success in [true, false] {
        let mut page = settlement_page();
        assert!(matches!(
            page.begin_policy_evaluation(),
            Effect::Evaluate(_)
        ));
        let old_instance = page.session.instance.clone();
        let suggestion = wire::selfreg::PolicySuggestion {
            policy: id(1),
            configuration_version: 1,
            check: None,
            logical_day: page.policies.settlement.day.clone().expect("review day"),
            result: wire::selfreg::PolicyCheckResult::Satisfied,
            evidence: wire::selfreg::PolicyCheckEvidence {
                first_fact: None,
                last_fact: None,
                duration_ms: 100,
                active_time: None,
            },
            unknown: vec![],
        };
        let response = wire::selfreg::PolicyEvaluateResponse {
            suggestions: vec![suggestion],
            next: None,
            version: page.policies.data.version,
        };
        page.data.snapshot.as_mut().expect("snapshot").instance_id =
            wire::InstanceId("restarted".into());
        assert!(page.sync_instance());
        // A restarted core can reach the same data version as its predecessor.
        page.policies.data.version = response.version;
        page.policies.settlement.day = page.data.snapshot.as_ref().map(|s| s.logical_day.clone());
        assert!(matches!(
            page.begin_policy_evaluation(),
            Effect::Evaluate(_)
        ));
        let result = if success {
            Ok(response.clone())
        } else {
            Err(LoadDataError::InvalidData)
        };

        page.finish_policy_evaluation(&old_instance, result, true);

        assert!(page.session.busy);
        assert!(page.policies.data.suggestions.is_empty());
        assert!(page.page_error().is_none());
        let current_instance = page.session.instance.clone();
        page.finish_policy_evaluation(&current_instance, Ok(response.clone()), true);
        assert!(!page.session.busy);
        assert_eq!(page.policies.data.suggestions, response.suggestions);
    }
}

#[test]
fn evaluation_uses_the_selected_day_and_clears_busy_when_hidden() {
    let mut page = settlement_page();
    page.policies
        .settlement
        .day
        .as_mut()
        .expect("review day")
        .date = "2026-11-28".parse().expect("selected day");
    let Effect::Evaluate(day) = page.begin_policy_evaluation() else {
        panic!("evaluate request");
    };
    assert_eq!(day.date.to_string(), "2026-11-28");
    assert!(page.session.busy);
    let instance = page.session.instance.clone();
    page.finish_policy_evaluation(&instance, Err(LoadDataError::InvalidData), false);
    assert!(!page.session.busy);
    assert!(page.page_error().is_none());
    page.finish_policy_evaluation(&instance, Err(LoadDataError::InvalidData), true);
    assert!(matches!(
        page.page_error(),
        Some(LoadDataError::InvalidData)
    ));
}

#[test]
fn rule_choices_keep_qualified_name_label_and_version_and_skip_missing_identifiers() {
    use crate::model::rules::{
        EntryConditionSummary, RuleEntryDetail, RuleEntryLabel, RuleSetDetail,
    };
    let entry = |rule_id| RuleEntryDetail {
        entry_kind: wire::rules::RuleEntryKind::Rule,
        state: wire::rules::RuleEntryState::Effective,
        rule_id,
        label: RuleEntryLabel::Text("Walk daily".into()),
        category: None,
        target: None,
        priority: None,
        summary: EntryConditionSummary::Empty,
        provenance: vec![],
    };
    let detail = RuleSetDetail {
        key: "user.checks".into(),
        name: "Checks".into(),
        version: 4,
        parent_version: None,
        entries: vec![entry(None), entry(Some("walk".into()))],
        truncated: false,
    };
    assert_eq!(
        rule_choices(
            &detail,
            crate::format::Formatter::new(quartz_i18n::Language::English)
        ),
        vec![(
            "Walk daily · Checks v4".into(),
            "user.checks/walk".into(),
            4
        )]
    );
}
