use super::super::timeline::tests::shell;
use super::*;
fn decode<T: serde::de::DeserializeOwned>(
    value: &impl serde::Serialize,
) -> Result<T, serde_json::Error> {
    serde_json::from_value(serde_json::to_value(value)?)
}
fn id(number: u8) -> wire::selfreg::ProtocolObjectId {
    format!("00000000-0000-4000-8000-{number:012}")
        .parse()
        .expect("id")
}
fn uuid() -> wire::selfreg::SelfregRequestUuid {
    wire::selfreg::SelfregRequestUuid(id(9).0)
}
fn enabled() -> AppShell<()> {
    let mut shell = shell();
    shell
        .settings_screen
        .selfreg_settings
        .apply_settings(wire::settings::SelfregSettings {
            enabled: wire::settings::SelfregEnabled::Enabled,
            ..Default::default()
        });
    shell.selfreg_screen.selfreg.snapshot=Some(serde_json::from_value(serde_json::json!({"instance_id":"test","version":1,"enabled":true,"focus":[],"policies":[],"pending_count":0,"logical_day":{"date":"2026-11-29","start_utc_ms":0,"end_utc_ms":86400000}})).expect("snapshot"));
    shell.selfreg_screen.selfreg_view.loaded_version = Some(wire::selfreg::SelfregVersion(1));
    shell
}
fn chain() -> wire::selfreg::FocusObjectState {
    let mut form = ChainForm::new(id(1), id(2));
    form.name = "Research".into();
    form.marker = "At desk".into();
    form.task = TaskMode::Open;
    wire::selfreg::FocusObjectState {
        requires_confirmation: false,
        definition: decode(&wire::selfreg::FocusDefinition::Chain {
            definition: form.definition().expect("definition"),
        })
        .expect("view"),
        generation: wire::selfreg::ChainGeneration(2),
        node_number: 3,
        phase: wire::selfreg::FocusPhase::Ready,
        archived: false,
        pending: vec![],
        precedents: vec![],
        hierarchy: vec![],
        history_complete: true,
    }
}
#[test]
fn navigation_and_tabs_follow_enabled_state() {
    let mut shell = enabled();
    assert!(shell.nav_pages().any(|page| page == Page::SelfReg));
    shell.selfreg_screen.select_selfreg_tab(Tab::Policies);
    assert_eq!(shell.selfreg_screen.selfreg_view.tab, Tab::Policies);
    shell.selfreg_screen.select_selfreg_tab(Tab::Focus);
    assert_eq!(shell.selfreg_screen.selfreg_view.tab, Tab::Focus);
    shell
        .settings_screen
        .selfreg_settings
        .apply_settings(wire::settings::SelfregSettings {
            enabled: wire::settings::SelfregEnabled::Disabled,
            ..Default::default()
        });
    assert!(!shell.nav_pages().any(|page| page == Page::SelfReg));
    assert!(
        shell
            .focus_write(&id(1), FocusAction::Start, uuid())
            .is_none()
    );
}
#[test]
fn chain_actions_use_current_version_goal_and_exact_session() {
    let mut shell = enabled();
    shell.selfreg_screen.selfreg.chains.push(chain());
    shell
        .selfreg_screen
        .selfreg_view
        .goal_values
        .insert(id(1), "Finish replay tests".into());
    let Some(Write::Start(request)) = shell.focus_write(&id(1), FocusAction::Start, uuid()) else {
        panic!("start")
    };
    assert_eq!(request.goal.as_deref(), Some("Finish replay tests"));
    assert_eq!(request.expected_version, wire::selfreg::SelfregVersion(1));
    shell
        .selfreg_screen
        .selfreg
        .chains
        .first_mut()
        .expect("chain")
        .phase = wire::selfreg::FocusPhase::Running {
        task: wire::selfreg::FocusTaskState {
            session_uuid: uuid(),
            started_at: 0,
            deadline: None,
            goal: None,
            unit_type: None,
            task: wire::selfreg::FocusTaskSpecView::Open,
        },
    };
    let Some(Write::Complete(request)) = shell.focus_write(&id(1), FocusAction::Complete, uuid())
    else {
        panic!("complete")
    };
    assert!(matches!(
        request.target,
        wire::selfreg::FocusActivityRef::Task {
            generation: wire::selfreg::ChainGeneration(2),
            ..
        }
    ));
    assert!(matches!(
        shell.focus_write(&id(1), FocusAction::Report, uuid()),
        Some(Write::Report(_))
    ));
    assert!(matches!(
        shell.focus_write(&id(1), FocusAction::Abandon, uuid()),
        Some(Write::Abandon(_))
    ));
    assert!(
        shell
            .focus_write(&id(1), FocusAction::Start, uuid())
            .is_none()
    );
}
#[test]
fn writes_wait_for_page_reload_and_matching_snapshot_version() {
    let mut shell = enabled();
    shell.selfreg_screen.selfreg.chains.push(chain());
    assert!(shell.selfreg_write_ready());
    shell.selfreg_screen.selfreg_view.loading = true;
    assert!(!shell.selfreg_write_ready());
    assert!(
        shell
            .focus_write(&id(1), FocusAction::Start, uuid())
            .is_none()
    );
    shell.selfreg_screen.selfreg_view.loading = false;
    shell
        .selfreg_screen
        .selfreg
        .snapshot
        .as_mut()
        .expect("snapshot")
        .version = wire::selfreg::SelfregVersion(2);
    assert!(!shell.selfreg_write_ready());
    assert!(
        shell
            .focus_write(&id(1), FocusAction::Start, uuid())
            .is_none()
    );
    shell.selfreg_screen.selfreg_view.loaded_version = Some(wire::selfreg::SelfregVersion(2));
    assert!(shell.selfreg_write_ready());
    assert!(
        shell
            .focus_write(&id(1), FocusAction::Start, uuid())
            .is_some()
    );
    shell.selfreg_screen.selfreg_view.loaded_version = None;
    assert!(!shell.selfreg_write_ready());
}
#[test]
fn cold_start_review_deep_link_survives_the_first_snapshot() {
    let mut shell = enabled();
    let intent = wire::selfreg::SelfregOpenReview::Pending {
        preselect_allow: false,
        object: id(1),
        generation: wire::selfreg::ChainGeneration(2),
        event_uuid: uuid(),
        version: wire::selfreg::SelfregVersion(1),
    };
    shell.selfreg_screen.adjudication.intent = Some(intent.clone());
    shell.selfreg_screen.selfreg_view.open_review = Some(wire::selfreg::FocusSuspectRef {
        object: id(1),
        generation: wire::selfreg::ChainGeneration(2),
        event_id: wire::selfreg::SelfregEventId(1),
    });
    shell.selfreg_screen.adjudication.panel = super::super::adjudicate_panel::Panel::Loading;
    shell.selfreg_screen.selfreg_view.panel = Some(PolicyPanel::Settle(id(3)));
    shell.selfreg_screen.selfreg_view.loading = true;
    assert!(!shell.sync_selfreg_instance());
    assert_eq!(
        shell.selfreg_screen.selfreg_view.instance,
        Some(wire::InstanceId("test".into()))
    );
    assert_eq!(shell.selfreg_screen.adjudication.intent, Some(intent));
    assert!(shell.selfreg_screen.selfreg_view.open_review.is_some());
    assert!(matches!(
        shell.selfreg_screen.adjudication.panel,
        super::super::adjudicate_panel::Panel::Loading
    ));
    assert!(matches!(
        shell.selfreg_screen.selfreg_view.panel,
        Some(PolicyPanel::Settle(_))
    ));
    assert!(shell.selfreg_screen.selfreg_view.loading);
    assert_eq!(
        shell.selfreg_screen.selfreg_view.loaded_version,
        Some(wire::selfreg::SelfregVersion(1))
    );
}
#[test]
fn closing_policy_panel_cancels_its_preview_and_expiry_without_releasing_a_write() {
    let mut shell = enabled();
    shell.selfreg_screen.selfreg_view.panel = Some(PolicyPanel::Extinguish(id(3)));
    shell.selfreg_screen.selfreg_view.policy_preview = Some(Task::ready(()));
    shell.selfreg_screen.selfreg_view.policy_expiry = Some(Task::ready(()));
    shell.selfreg_screen.selfreg_view.busy = true;
    shell.selfreg_screen.close_policy_panel();
    assert!(shell.selfreg_screen.selfreg_view.panel.is_none());
    assert!(shell.selfreg_screen.selfreg_view.policy_preview.is_none());
    assert!(shell.selfreg_screen.selfreg_view.policy_expiry.is_none());
    assert!(!shell.selfreg_screen.selfreg_view.busy);
    shell.selfreg_screen.selfreg_view.busy = true;
    shell.selfreg_screen.close_policy_panel();
    assert!(shell.selfreg_screen.selfreg_view.busy);
}
#[test]
fn core_restart_closes_review_and_resets_page_and_source_versions() {
    let mut shell = enabled();
    shell.selfreg_screen.selfreg_view.instance = Some(wire::InstanceId("test".into()));
    shell.selfreg_screen.selfreg_view.loading = true;
    shell.selfreg_screen.selfreg_view.busy = true;
    shell.selfreg_screen.selfreg_view.policies.version = wire::selfreg::SelfregVersion(9);
    shell.settings_screen.selfreg_settings.source_version = wire::selfreg::SelfregVersion(9);
    shell.settings_screen.selfreg_settings.conflicted = true;
    shell.selfreg_screen.adjudication.panel = super::super::adjudicate_panel::Panel::Loading;
    let snapshot = shell
        .selfreg_screen
        .selfreg
        .snapshot
        .as_mut()
        .expect("snapshot");
    snapshot.instance_id = wire::InstanceId("restarted".into());
    snapshot.version = wire::selfreg::SelfregVersion(0);
    assert!(shell.sync_selfreg_instance());
    assert!(matches!(
        shell.selfreg_screen.adjudication.panel,
        super::super::adjudicate_panel::Panel::Closed
    ));
    assert_eq!(
        shell.settings_screen.selfreg_settings.source_version,
        wire::selfreg::SelfregVersion::default()
    );
    assert_eq!(
        shell.selfreg_screen.selfreg_view.policies.version,
        wire::selfreg::SelfregVersion::default()
    );
    assert_eq!(shell.selfreg_screen.selfreg_view.loaded_version, None);
    assert!(!shell.selfreg_screen.selfreg_view.loading);
    assert!(!shell.selfreg_screen.selfreg_view.busy);
    assert!(!shell.settings_screen.selfreg_settings.conflicted);
    assert!(!shell.sync_selfreg_instance());
}
#[test]
fn reservation_actions_preserve_count_stage_and_generation() {
    let mut shell = enabled();
    let mut form = ChainForm::new(id(1), id(2));
    form.reservation = ReservationMode::Two;
    form.stage_one = "14:30".into();
    form.per_count = "5".into();
    let reservation = form.reservation_definition().expect("reservation");
    assert_eq!(
        reservation
            .stages
            .first()
            .expect("stage")
            .within_ms
            .expect("limit")
            .get(),
        870000
    );
    assert!(
        reservation
            .stages
            .get(1)
            .expect("stage")
            .within_ms
            .is_none()
    );
    let mut state = chain();
    state.definition = decode(&wire::selfreg::FocusDefinition::Reservation {
        definition: reservation,
    })
    .expect("view");
    shell.selfreg_screen.selfreg.chains.push(state);
    shell
        .selfreg_screen
        .selfreg_view
        .count_values
        .insert(id(2), "3".into());
    let Some(Write::Reserve(request)) = shell.focus_write(&id(2), FocusAction::Reserve, uuid())
    else {
        panic!("reserve")
    };
    assert_eq!(request.count.expect("count").get(), 3);
    shell
        .selfreg_screen
        .selfreg
        .chains
        .first_mut()
        .expect("reservation")
        .phase = wire::selfreg::FocusPhase::Waiting {
        reservation: wire::selfreg::FocusReservationState {
            issued_by: uuid(),
            generation: wire::selfreg::ChainGeneration(2),
            stage: 0,
            deadline: Some(870000),
            count: None,
        },
    };
    let Some(Write::Immediate(request)) = shell.focus_write(&id(2), FocusAction::Immediate, uuid())
    else {
        panic!("immediate")
    };
    assert_eq!(request.stage, 0);
    assert_eq!(request.generation, wire::selfreg::ChainGeneration(2));
    let reservation = reservation_activity(
        &shell
            .selfreg_screen
            .selfreg
            .chains
            .first()
            .expect("reservation")
            .phase,
    )
    .expect("activity")
    .clone();
    for phase in [
        wire::selfreg::FocusPhase::Waiting {
            reservation: reservation.clone(),
        },
        wire::selfreg::FocusPhase::AwaitingJudgment {
            active: wire::selfreg::FocusActivity::Reservation { reservation },
        },
    ] {
        shell
            .selfreg_screen
            .selfreg
            .chains
            .first_mut()
            .expect("reservation")
            .phase = phase;
        for action in [FocusAction::Complete, FocusAction::Abandon] {
            assert!(!focus_available(
                shell
                    .selfreg_screen
                    .selfreg
                    .chains
                    .first()
                    .expect("reservation"),
                action,
                0
            ));
            assert!(shell.focus_write(&id(2), action, uuid()).is_none());
        }
        assert!(matches!(
            shell.focus_write(&id(2), FocusAction::Report, uuid()),
            Some(Write::Report(_))
        ));
    }
}
#[test]
fn definitions_reject_empty_names_and_invalid_durations() {
    let mut form = ChainForm::new(id(1), id(2));
    assert_eq!(
        form.definition().expect_err("name"),
        Msg::SelfregFormNameError
    );
    form.name = "Research".into();
    form.marker = "At desk".into();
    form.duration = "0".into();
    assert_eq!(
        form.definition().expect_err("duration"),
        Msg::SelfregFormDurationError
    );
    for value in ["-1", "1:60", "abc", "18446744073709551615"] {
        assert!(forms::minutes(value).is_none(), "{value}");
    }
    form.duration = "25".into();
    form.arities = "3,0".into();
    assert_eq!(
        form.definition().expect_err("arity"),
        Msg::SelfregFormAritiesError
    );
    form.arities = "2,4".into();
    assert!(form.definition().is_ok());
    let mut policy = PolicyForm::new(id(3));
    policy.name = "Walk".into();
    policy.evaluation = Evaluation::Automatic;
    assert_eq!(
        policy.definition().expect_err("reference"),
        Msg::SelfregFormRuleError
    );
    policy.rule_name = "user.checks/walk".into();
    assert!(policy.definition().is_ok());
}
#[test]
fn daily_limit_and_extinguish_confirmation_use_the_preview_ticket() {
    let mut shell = enabled();
    shell.selfreg_screen.selfreg_view.policies.lit_today = true;
    assert!(shell.light_write(id(3), uuid()).is_none());
    shell.selfreg_screen.selfreg_view.policies.version = wire::selfreg::SelfregVersion(1);
    assert!(shell.selfreg_screen.selfreg_view.policies.accept_preview(
        id(3),
        wire::selfreg::PolicyPreviewExtinguishResponse {
            token: wire::selfreg::SelfregPreviewToken("preview".into()),
            policies: vec![id(3), id(4)],
            version: wire::selfreg::SelfregVersion(1)
        },
        100
    ));
    shell.selfreg_screen.selfreg_view.panel = Some(PolicyPanel::Extinguish(id(3)));
    let Some(Write::Extinguish(request)) = shell.extinguish_write(uuid(), 101) else {
        panic!("extinguish")
    };
    assert_eq!(request.preview_token.0, "preview");
    assert_eq!(
        request.confirmation,
        wire::selfreg::UserConfirmation::Confirmed
    );
    assert!(shell.extinguish_write(uuid(), 600100).is_none());
}
#[test]
fn compact_tree_indentation_is_bounded_at_six_levels() {
    assert_eq!(
        super::super::rules::tree_indent(7),
        super::super::rules::tree_indent(6)
    );
    let sizes = shell().tokens.metrics().shell_sizes();
    let layout = crate::layout::ShellLayout::resolve(
        640.,
        crate::layout::NavLayout::Expanded,
        crate::layout::PanelState::Closed,
        &sizes,
    );
    assert_eq!(layout.nav, crate::layout::NavLayout::Rail);
    assert!(super::super::rules::tree_indent(usize::MAX) < 640. - 48. - 360.);
}

#[test]
fn saving_chain_keeps_pending_reservation_changes_dirty() {
    let mut form = ChainForm::new(id(1), id(2));
    form.name = "Research".into();
    form.marker = "Desk".into();
    form.reservation = ReservationMode::Two;
    form.stage_one = "14:30".into();
    form.original = Some(form.definition().expect("chain"));
    assert!(form.dirty());
    form.reservation_original = Some(form.reservation_definition().expect("reservation"));
    assert!(!form.dirty());
    form.stage_one = "12:00".into();
    assert!(form.dirty());
}
#[test]
fn editing_preserves_subsecond_durations() {
    let mut form = ChainForm::new(id(1), id(2));
    form.name = "Research".into();
    form.marker = "Desk".into();
    for millis in [1, 75, 1_500, 60_000, 90_001, 3_600_000] {
        let mut definition = form.definition().expect("chain");
        definition.task = wire::selfreg::FocusTaskSpec::Fixed {
            duration_ms: std::num::NonZeroU64::new(millis).expect("duration"),
        };
        let edited = ChainForm::edit(definition.clone(), None, id(2));
        assert_eq!(
            edited.definition().expect("roundtrip"),
            definition,
            "{millis} ms"
        );
    }
}

#[test]
fn stale_preview_version_cannot_extinguish_a_new_snapshot() {
    let mut shell = enabled();
    shell.selfreg_screen.selfreg_view.policies.version = wire::selfreg::SelfregVersion(1);
    assert!(shell.selfreg_screen.selfreg_view.policies.accept_preview(
        id(3),
        wire::selfreg::PolicyPreviewExtinguishResponse {
            token: wire::selfreg::SelfregPreviewToken("ticket".into()),
            policies: vec![id(3)],
            version: wire::selfreg::SelfregVersion(1)
        },
        100
    ));
    shell.selfreg_screen.selfreg_view.panel = Some(PolicyPanel::Extinguish(id(3)));
    shell
        .selfreg_screen
        .selfreg
        .snapshot
        .as_mut()
        .expect("snapshot")
        .version = wire::selfreg::SelfregVersion(2);
    assert!(shell.extinguish_write(uuid(), 101).is_none());
}

#[test]
fn policy_tree_keyboard_navigation_opens_and_closes_the_selected_review() {
    let mut shell = enabled();
    shell.selfreg_screen.select_selfreg_tab(Tab::Policies);
    let row:wire::selfreg::PolicyTreeRow=serde_json::from_value(serde_json::json!({"policy":{"definition":{"version":1,"id":"00000000-0000-4000-8000-000000000003","name":"Walk","description":"Walk daily","kind":"active","evaluation":{"kind":"manual"}},"configuration_version":1,"generation":1,"parent":null,"lit":true,"archived":false,"internalized_days":4},"depth":0})).expect("row");
    shell.selfreg_screen.selfreg_view.policies.rows.push(row);
    assert!(shell.selfreg_tree_key("down"));
    assert_eq!(shell.selfreg_screen.selfreg_view.tree_selected, Some(id(3)));
    assert!(shell.selfreg_tree_key("enter"));
    assert_eq!(
        shell.side_panel,
        Some(super::super::side_panel::SidePanel::PolicySettle)
    );
    assert!(matches!(
        shell.selfreg_screen.selfreg_view.panel,
        Some(PolicyPanel::Settle(_))
    ));
    assert!(shell.selfreg_tree_key("escape"));
    assert_eq!(shell.side_panel, None);
    assert!(shell.selfreg_screen.selfreg_view.panel.is_none());
    assert!(shell.selfreg_screen.selfreg_view.parent.is_none());
}

#[test]
fn incomplete_chain_blocks_task_actions_until_user_confirmation() {
    let mut state = chain();
    state.history_complete = false;
    state.requires_confirmation = true;
    for action in [
        FocusAction::Start,
        FocusAction::Reserve,
        FocusAction::Immediate,
        FocusAction::Complete,
        FocusAction::Abandon,
        FocusAction::Report,
    ] {
        assert!(!focus_available(&state, action, 0));
    }
    state.requires_confirmation = false;
    assert!(focus_available(&state, FocusAction::Start, 0));
}

#[test]
fn abandon_confirmation_requires_current_generation_and_explicit_confirmation() {
    let mut shell = enabled();
    let mut state = chain();
    state.phase = wire::selfreg::FocusPhase::Running {
        task: wire::selfreg::FocusTaskState {
            session_uuid: uuid(),
            started_at: 0,
            deadline: None,
            goal: None,
            unit_type: None,
            task: wire::selfreg::FocusTaskSpecView::Open,
        },
    };
    shell.selfreg_screen.selfreg.chains.push(state);
    shell.selfreg_screen.selfreg_view.abandon = Some(AbandonConfirmation {
        object: id(1),
        generation: wire::selfreg::ChainGeneration(1),
        version: wire::selfreg::SelfregVersion(1),
    });
    assert!(!shell.abandon_ready());
    assert!(shell.abandon_write(uuid()).is_none());
    shell.selfreg_screen.selfreg_view.abandon = Some(AbandonConfirmation {
        object: id(1),
        generation: wire::selfreg::ChainGeneration(2),
        version: wire::selfreg::SelfregVersion(1),
    });
    shell
        .selfreg_screen
        .selfreg_view
        .abandon
        .as_mut()
        .expect("confirmation")
        .version = wire::selfreg::SelfregVersion(0);
    assert!(!shell.abandon_ready());
    assert!(shell.abandon_write(uuid()).is_none());
    shell
        .selfreg_screen
        .selfreg_view
        .abandon
        .as_mut()
        .expect("confirmation")
        .version = wire::selfreg::SelfregVersion(1);
    assert!(shell.abandon_ready());
    let Some(Write::Abandon(request)) = shell.abandon_write(uuid()) else {
        panic!("confirmed abandonment");
    };
    assert!(request.tray_confirmation);
    assert_eq!(request.expected_version, wire::selfreg::SelfregVersion(1));
    assert!(shell.selfreg_screen.selfreg_view.abandon.is_none());
    assert!(shell.abandon_write(uuid()).is_none());
}
