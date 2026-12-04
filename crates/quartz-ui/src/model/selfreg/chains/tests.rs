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
fn enabled_page() -> SelfRegPage {
    let mut page = SelfRegPage::default();
    page.data.snapshot = Some(serde_json::from_value(serde_json::json!({"instance_id":"test","version":1,"enabled":true,"focus":[],"policies":[],"pending_count":0,"logical_day":{"date":"2026-11-29","start_utc_ms":0,"end_utc_ms":86400000}})).expect("snapshot"));
    page.set_loaded_version(Some(wire::selfreg::SelfregVersion(1)));
    page
}
fn sent(effect: Effect) -> Option<FocusWrite> {
    match effect {
        Effect::SendWrite(write) => Some(write),
        _ => None,
    }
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
fn chain_actions_use_current_version_goal_and_exact_session() {
    let mut page = enabled_page();
    page.data.chains.push(chain());
    page.draft.goals.insert(id(1), "Finish replay tests".into());
    let Some(FocusWrite::Start(request)) =
        sent(page.apply_focus(&id(1), FocusAction::Start, uuid()))
    else {
        panic!("start")
    };
    assert_eq!(request.goal.as_deref(), Some("Finish replay tests"));
    assert_eq!(request.expected_version, wire::selfreg::SelfregVersion(1));
    page.data.chains.first_mut().expect("chain").phase = wire::selfreg::FocusPhase::Running {
        task: wire::selfreg::FocusTaskState {
            session_uuid: uuid(),
            started_at: 0,
            deadline: None,
            goal: None,
            unit_type: None,
            task: wire::selfreg::FocusTaskSpecView::Open,
        },
    };
    let Some(FocusWrite::Complete(request)) =
        sent(page.apply_focus(&id(1), FocusAction::Complete, uuid()))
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
        sent(page.apply_focus(&id(1), FocusAction::Report, uuid())),
        Some(FocusWrite::Report(_))
    ));
    assert!(matches!(
        sent(page.apply_focus(&id(1), FocusAction::Abandon, uuid())),
        Some(FocusWrite::Abandon(_))
    ));
    assert!(sent(page.apply_focus(&id(1), FocusAction::Start, uuid())).is_none());
}

#[test]
fn writes_wait_for_page_reload_and_matching_snapshot_version() {
    let mut page = enabled_page();
    page.data.chains.push(chain());
    assert!(page.write_ready());
    page.load.loading = true;
    assert!(!page.write_ready());
    assert!(sent(page.apply_focus(&id(1), FocusAction::Start, uuid())).is_none());
    page.load.loading = false;
    page.data.snapshot.as_mut().expect("snapshot").version = wire::selfreg::SelfregVersion(2);
    assert!(!page.write_ready());
    assert!(sent(page.apply_focus(&id(1), FocusAction::Start, uuid())).is_none());
    page.load.version = Some(wire::selfreg::SelfregVersion(2));
    assert!(page.write_ready());
    assert!(sent(page.apply_focus(&id(1), FocusAction::Start, uuid())).is_some());
    page.load.version = None;
    assert!(!page.write_ready());
}

#[test]
fn reservation_actions_preserve_count_stage_and_generation() {
    let mut page = enabled_page();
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
    page.data.chains.push(state);
    page.draft.counts.insert(id(2), "3".into());
    let Some(FocusWrite::Reserve(request)) =
        sent(page.apply_focus(&id(2), FocusAction::Reserve, uuid()))
    else {
        panic!("reserve")
    };
    assert_eq!(request.count.expect("count").get(), 3);
    page.data.chains.first_mut().expect("reservation").phase = wire::selfreg::FocusPhase::Waiting {
        reservation: wire::selfreg::FocusReservationState {
            issued_by: uuid(),
            generation: wire::selfreg::ChainGeneration(2),
            stage: 0,
            deadline: Some(870000),
            count: None,
        },
    };
    let Some(FocusWrite::Immediate(request)) =
        sent(page.apply_focus(&id(2), FocusAction::Immediate, uuid()))
    else {
        panic!("immediate")
    };
    assert_eq!(request.stage, 0);
    assert_eq!(request.generation, wire::selfreg::ChainGeneration(2));
    let reservation = reservation_activity(&page.data.chains.first().expect("reservation").phase)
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
        page.data.chains.first_mut().expect("reservation").phase = phase;
        for action in [FocusAction::Complete, FocusAction::Abandon] {
            assert!(!focus_available(
                page.data.chains.first().expect("reservation"),
                action,
                0
            ));
            assert!(sent(page.apply_focus(&id(2), action, uuid())).is_none());
        }
        assert!(matches!(
            sent(page.apply_focus(&id(2), FocusAction::Report, uuid())),
            Some(FocusWrite::Report(_))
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
        assert!(minutes(value).is_none(), "{value}");
    }
    form.duration = "25".into();
    form.arities = "3,0".into();
    assert_eq!(
        form.definition().expect_err("arity"),
        Msg::SelfregFormAritiesError
    );
    form.arities = "2,4".into();
    assert!(form.definition().is_ok());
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
    let mut page = enabled_page();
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
    page.data.chains.push(state);
    page.draft.abandon = Some(AbandonConfirmation {
        object: id(1),
        generation: wire::selfreg::ChainGeneration(1),
        version: wire::selfreg::SelfregVersion(1),
    });
    assert!(!page.abandon_ready());
    assert!(sent(page.apply_confirm_abandon(uuid())).is_none());
    page.draft.abandon = Some(AbandonConfirmation {
        object: id(1),
        generation: wire::selfreg::ChainGeneration(2),
        version: wire::selfreg::SelfregVersion(1),
    });
    page.draft.abandon.as_mut().expect("confirmation").version = wire::selfreg::SelfregVersion(0);
    assert!(!page.abandon_ready());
    assert!(sent(page.apply_confirm_abandon(uuid())).is_none());
    page.draft.abandon.as_mut().expect("confirmation").version = wire::selfreg::SelfregVersion(1);
    assert!(page.abandon_ready());
    let Some(FocusWrite::Abandon(request)) = sent(page.apply_confirm_abandon(uuid())) else {
        panic!("confirmed abandonment");
    };
    assert!(request.tray_confirmation);
    assert_eq!(request.expected_version, wire::selfreg::SelfregVersion(1));
    assert!(page.draft.abandon.is_none());
    assert!(sent(page.apply_confirm_abandon(uuid())).is_none());
}

#[test]
fn page_response_maps_all_sections_and_appends_history_updates() {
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
        Effect::RefreshReviewTarget
    ));
    assert_eq!(screen.loaded_version(), Some(response.version));
    assert_eq!(screen.data.chains, response.chains.chains);
    assert_eq!(screen.data.history.as_ref(), Some(&response.history));
    assert_eq!(screen.data.review.as_ref(), Some(&response.review));
    assert_eq!(
        screen
            .data
            .review
            .as_ref()
            .map(|review| &review.logical_day),
        Some(&response.review.logical_day)
    );
    assert_eq!(screen.policies.rows(), &response.tree.nodes);
    assert_eq!(screen.policies.library(), &response.library.policies);
    assert_eq!(screen.policies.lit_today(), response.tree.lit_today);
    assert_eq!(
        screen.policies.history().as_ref(),
        Some(&response.policy_history)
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
    update.history.events.first_mut().expect("first item").id = wire::selfreg::SelfregEventId(43);
    update.history.history_complete = false;
    update
        .policy_history
        .events
        .first_mut()
        .expect("first item")
        .id = wire::selfreg::SelfregEventId(44);
    let mut history = response.history.clone();
    history.events.extend(update.history.events.clone());
    history.version = update.version;
    history.history_complete = false;
    assert!(matches!(
        screen.apply_page(
            update,
            Some(wire::selfreg::SelfregEventId(1)),
            Some(wire::selfreg::SelfregEventId(2)),
            200,
        ),
        Effect::RefreshReviewTarget
    ));
    assert_eq!(screen.data.history.as_ref(), Some(&history));
    assert_eq!(
        screen
            .policies
            .history()
            .as_ref()
            .expect("policy history")
            .events
            .last()
            .expect("policy event")
            .id,
        wire::selfreg::SelfregEventId(44)
    );
}

#[test]
fn page_older_than_subscription_requests_reload_without_applying() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../quartz-protocol/tests/fixtures/selfreg-page.json"
    ))
    .expect("page fixture");
    let response: wire::selfreg::SelfregPageResponse =
        serde_json::from_value(fixture.get("response").expect("response").clone())
            .expect("page response");
    let mut page = enabled_page();
    let screen = &mut page;
    screen.data.snapshot.as_mut().expect("snapshot").version =
        wire::selfreg::SelfregVersion(response.version.0 + 1);
    assert!(matches!(
        screen.apply_page(response, None, None, 100),
        Effect::None
    ));
    assert!(screen.load.reload_pending);
    assert!(screen.data.chains.is_empty());
    assert!(screen.data.history.is_none());
}

#[test]
fn page_keeps_latest_multi_chain_snapshot_and_resets_on_restart() {
    let mut page = SelfRegPage::default();
    let snapshot: wire::selfreg::SelfregSnapshot = serde_json::from_value(serde_json::json!({
        "instance_id": "run1",
        "version": 9,
        "enabled": true,
        "focus": [
            {
                "object": "00000000-0000-4000-8000-000000000001",
                "generation": 1,
                "node_number": 3,
                "deadline": 1000,
                "pending_count": 1
            },
            {
                "object": "00000000-0000-4000-8000-000000000002",
                "generation": 2,
                "node_number": 4,
                "deadline": null,
                "pending_count": 2
            }
        ],
        "policies": [],
        "pending_count": 3,
        "logical_day": {
            "date": "2026-11-29",
            "start_utc_ms": 0,
            "end_utc_ms": 86400000
        }
    }))
    .expect("snapshot");
    page.apply_snapshot(snapshot.clone());
    page.version_conflict();
    page.apply_snapshot(snapshot.clone());
    assert!(page.session.conflicted);
    let mut old = snapshot.clone();
    old.version = wire::selfreg::SelfregVersion(8);
    old.pending_count = 0;
    page.apply_snapshot(old);
    assert!(page.session.conflicted);
    assert_eq!(
        page.data.snapshot.as_ref().expect("snapshot").pending_count,
        3
    );
    assert_eq!(
        page.data.snapshot.as_ref().expect("snapshot").focus.len(),
        2
    );
    let mut newer = snapshot.clone();
    newer.version = wire::selfreg::SelfregVersion(10);
    page.apply_snapshot(newer);
    assert!(page.session.conflicted);
    page.version_conflict();
    page.apply_chains(wire::selfreg::FocusChainsResponse {
        chains: vec![],
        next: None,
        version: wire::selfreg::SelfregVersion(11),
    });
    assert_eq!(
        page.data.snapshot.as_ref().expect("snapshot").version,
        wire::selfreg::SelfregVersion(11)
    );
    assert!(page.session.conflicted);
    page.apply_chains(wire::selfreg::FocusChainsResponse {
        chains: vec![],
        next: None,
        version: wire::selfreg::SelfregVersion(11),
    });
    assert!(page.session.conflicted);
    page.version_conflict();
    page.apply_chains(wire::selfreg::FocusChainsResponse {
        chains: vec![],
        next: None,
        version: wire::selfreg::SelfregVersion(9),
    });
    assert_eq!(
        page.data.snapshot.as_ref().expect("snapshot").version,
        wire::selfreg::SelfregVersion(11)
    );
    assert!(page.session.conflicted);
    let mut restarted = snapshot;
    restarted.instance_id = wire::InstanceId("run2".into());
    restarted.version = wire::selfreg::SelfregVersion(1);
    page.apply_snapshot(restarted.clone());
    assert!(!page.session.conflicted);
    assert_eq!(
        page.data.snapshot.as_ref().expect("snapshot").version,
        wire::selfreg::SelfregVersion(1)
    );
    page.version_conflict();
    restarted.enabled = false;
    page.apply_snapshot(restarted);
    assert!(!page.session.conflicted);
}

fn page_response() -> wire::selfreg::SelfregPageResponse {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../quartz-protocol/tests/fixtures/selfreg-page.json"
    ))
    .expect("page fixture");
    serde_json::from_value(fixture.get("response").expect("response").clone())
        .expect("page response")
}

#[test]
fn loading_captures_cursors_coalesces_reload_and_reports_errors() {
    let mut page = enabled_page();
    let response = page_response();
    page.data.history = Some(response.history.clone());
    page.load.error = Some(LoadDataError::InvalidData);
    let policy_after = Some(wire::selfreg::SelfregEventId(99));
    page.policies
        .set_review_day(Some(response.review.logical_day.clone()));
    page.policies.seed_history(response.policy_history.clone());
    page.policies
        .history_mut()
        .as_mut()
        .expect("policy history")
        .events
        .last_mut()
        .expect("policy event")
        .id = wire::selfreg::SelfregEventId(99);
    let Effect::LoadPage(load) = page.open_page(PageConnection::Available) else {
        panic!("page load");
    };
    assert_eq!(
        load.after,
        response.history.events.last().map(|event| event.id)
    );
    assert_eq!(load.policy_after, policy_after);
    assert_eq!(load.day, response.review.logical_day);
    assert!(page.load.loading);
    assert!(page.load.error.is_none());
    assert!(matches!(
        page.open_page(PageConnection::Available),
        Effect::None
    ));
    assert_eq!(page.load.generation, load.generation);
    assert!(page.load.reload_pending);
    assert!(matches!(
        page.apply_page_loaded(&load, Err(LoadDataError::InvalidData), 100),
        Some(Effect::None)
    ));
    assert!(!page.load.loading);
    assert!(matches!(page.load.error, Some(LoadDataError::InvalidData)));
    assert!(matches!(page.finish_page_load(), Effect::ReloadPage));
    assert!(matches!(page.finish_page_load(), Effect::None));
}

#[test]
fn restart_invalidates_loads_and_write_completions_from_the_previous_instance() {
    let mut page = enabled_page();
    assert!(!page.sync_instance());
    let instance = page.session.instance.clone();
    let Effect::LoadPage(old_load) = page.open_page(PageConnection::Available) else {
        panic!("old load");
    };
    let mut snapshot = page.data.snapshot.clone().expect("snapshot");
    snapshot.instance_id = wire::InstanceId("restarted".into());
    snapshot.version = wire::selfreg::SelfregVersion(0);
    page.apply_snapshot(snapshot);
    assert!(page.sync_instance());
    assert!(page.load.version.is_none());
    let Effect::LoadPage(current_load) = page.open_page(PageConnection::Available) else {
        panic!("current load");
    };
    page.session.busy = true;
    assert!(!page.accept_write_completion(&instance));
    assert!(page.session.busy);
    assert!(
        page.apply_page_loaded(&old_load, Ok(page_response()), 100)
            .is_none()
    );
    assert!(page.load.loading);
    assert!(page.data.chains.is_empty());
    assert!(page.load.error.is_none());
    assert!(matches!(
        page.apply_page_loaded(&current_load, Ok(page_response()), 200),
        Some(Effect::RefreshReviewTarget)
    ));
    assert!(!page.load.loading);
    assert_eq!(page.session.display_at, 200);
}

#[test]
fn write_bookkeeping_blocks_duplicates_keeps_versions_monotonic_and_retains_errors() {
    let mut page = enabled_page();
    assert!(!page.sync_instance());
    page.session.conflicted = true;
    page.draft.validation = Some(Msg::SelfregFormNameError);
    page.load.error = Some(LoadDataError::InvalidData);
    assert!(page.begin_write());
    assert!(!page.begin_write());
    assert!(!page.session.conflicted);
    assert!(page.draft.validation.is_none());
    assert!(page.load.error.is_none());
    let instance = page.session.instance.clone();
    assert!(page.accept_write_completion(&instance));
    assert!(!page.session.busy);
    assert!(matches!(
        page.finish_write(Ok(wire::selfreg::SelfregReceipt {
            request_uuid: uuid(),
            event_ids: vec![],
            state_version: wire::selfreg::SelfregVersion(0),
        })),
        Effect::ReloadPage
    ));
    assert_eq!(
        page.data.snapshot.as_ref().expect("snapshot").version,
        wire::selfreg::SelfregVersion(1)
    );
    assert!(page.begin_write());
    assert!(page.accept_write_completion(&instance));
    assert!(matches!(
        page.finish_write(Err(LoadDataError::InvalidData)),
        Effect::None
    ));
    assert!(matches!(page.load.error, Some(LoadDataError::InvalidData)));
    assert_eq!(page.load.version, Some(wire::selfreg::SelfregVersion(1)));
}

#[test]
fn saving_builds_booking_and_archival_in_one_write_and_keeps_validation_errors() {
    let mut page = enabled_page();
    let mut form = ChainForm::new(id(1), id(2));
    assert!(matches!(page.save_chain(&form, uuid()), Effect::None));
    assert_eq!(page.draft.validation, Some(Msg::SelfregFormNameError));
    form.name = " Research ".into();
    form.marker = " At desk ".into();
    form.reservation = ReservationMode::Two;
    form.stage_one = "14:30".into();
    let Some(FocusWrite::Save(request)) = sent(page.save_chain(&form, uuid())) else {
        panic!("save with booking");
    };
    assert_eq!(request.expected_version, wire::selfreg::SelfregVersion(1));
    assert_eq!(request.chain.name, "Research");
    assert_eq!(request.chain.marker, " At desk ");
    assert_eq!(request.booking.as_ref().expect("booking").id, id(2));
    assert!(request.archive_booking.is_none());
    form.reservation_existing = true;
    form.reservation = ReservationMode::None;
    let Some(FocusWrite::Save(request)) = sent(page.save_chain(&form, uuid())) else {
        panic!("save without booking");
    };
    assert!(request.booking.is_none());
    assert_eq!(request.archive_booking, Some(id(2)));
}

#[test]
fn history_continuation_preserves_snapshot_version_and_accumulates_completeness() {
    let mut history = page_response().history;
    let original_version = history.version;
    let original_count = history.events.len();
    let mut next = history.clone();
    next.version.0 += 1;
    next.next = None;
    next.history_complete = false;
    append_history_page(&mut history, next);
    assert_eq!(history.events.len(), original_count * 2);
    assert_eq!(history.version, original_version);
    assert!(history.next.is_none());
    assert!(!history.history_complete);
}

#[test]
fn disabling_invalidates_loads_without_reusing_their_generation_after_reenable() {
    let mut page = enabled_page();
    let Effect::LoadPage(old_load) = page.open_page(PageConnection::Available) else {
        panic!("old load");
    };
    page.disable();
    assert!(
        page.apply_page_loaded(&old_load, Ok(page_response()), 100)
            .is_none()
    );
    let Effect::LoadPage(current_load) = page.open_page(PageConnection::Available) else {
        panic!("current load after reenable");
    };
    assert!(current_load.generation > old_load.generation);
    assert!(
        page.apply_page_loaded(&old_load, Ok(page_response()), 100)
            .is_none()
    );
    assert!(page.load.loading);
    assert!(page.data.chains.is_empty());
    assert!(page.load.error.is_none());
    assert!(matches!(
        page.apply_page_loaded(&current_load, Ok(page_response()), 200),
        Some(Effect::RefreshReviewTarget)
    ));
    assert!(!page.load.loading);
    assert_eq!(page.session.display_at, 200);
}

#[test]
fn disable_clears_interaction_state_and_preserves_the_observed_instance() {
    let mut page = enabled_page();
    assert!(!page.sync_instance());
    page.session.busy = true;
    page.load.loading = true;
    page.draft.goals.insert(id(1), "Research".into());
    page.draft.counts.insert(id(2), "3".into());
    page.load.error = Some(LoadDataError::InvalidData);
    page.disable();
    assert!(!page.session.busy);
    assert!(!page.load.loading);
    assert!(page.load.version.is_none());
    assert!(page.draft.goals.is_empty());
    assert!(page.draft.counts.is_empty());
    assert!(page.load.error.is_none());
    assert_eq!(page.session.instance, Some(wire::InstanceId("test".into())));
}

#[test]
fn disconnected_open_defers_an_existing_load_without_starting_a_new_one() {
    let mut page = enabled_page();
    assert!(matches!(
        page.open_page(PageConnection::Unavailable),
        Effect::None
    ));
    assert!(!page.load.loading);
    assert_eq!(page.load.generation, 0);
    page.load.loading = true;
    assert!(matches!(
        page.open_page(PageConnection::Unavailable),
        Effect::None
    ));
    assert!(page.load.reload_pending);
    assert_eq!(page.load.generation, 0);
}

#[test]
fn snapshot_refresh_updates_the_clock_and_requests_only_missing_page_versions() {
    let mut page = enabled_page();
    assert!(matches!(page.refresh_snapshot(100), Effect::None));
    assert_eq!(page.session.display_at, 100);
    page.data.snapshot.as_mut().expect("snapshot").version = wire::selfreg::SelfregVersion(2);
    assert!(matches!(page.refresh_snapshot(200), Effect::ReloadPage));
    assert_eq!(page.session.display_at, 200);
    page.data.snapshot = None;
    assert!(matches!(page.refresh_snapshot(300), Effect::None));
}

#[test]
fn first_instance_observation_preserves_in_flight_page_state() {
    let mut page = enabled_page();
    page.load.loading = true;
    page.session.busy = true;
    assert!(!page.sync_instance());
    assert_eq!(page.session.instance, Some(wire::InstanceId("test".into())));
    assert!(page.load.loading);
    assert!(page.session.busy);
    assert_eq!(page.load.version, Some(wire::selfreg::SelfregVersion(1)));
}

#[test]
fn snapshot_and_catalog_updates_leave_the_page_request_in_flight() {
    let mut page = enabled_page();
    let Effect::LoadPage(load) = page.open_page(PageConnection::Available) else {
        panic!("page request starts");
    };
    let snapshot = page.snapshot().as_ref().expect("snapshot").clone();
    page.apply_snapshot(snapshot);
    page.apply_chains(wire::selfreg::FocusChainsResponse {
        chains: Vec::new(),
        next: None,
        version: wire::selfreg::SelfregVersion(1),
    });
    assert!(page.page_loading());
    assert!(!page.write_ready());
    assert!(matches!(
        page.apply_page_loaded(&load, Err(LoadDataError::InvalidData), 100),
        Some(Effect::None)
    ));
    assert!(!page.page_loading());
    assert!(matches!(
        page.page_error(),
        Some(LoadDataError::InvalidData)
    ));
}

#[test]
fn catalog_updates_preserve_the_page_error_until_the_next_page_request() {
    let mut page = enabled_page();
    page.set_page_error(Some(LoadDataError::InvalidData));
    page.apply_chains(wire::selfreg::FocusChainsResponse {
        chains: Vec::new(),
        next: None,
        version: wire::selfreg::SelfregVersion(1),
    });
    assert!(matches!(
        page.page_error(),
        Some(LoadDataError::InvalidData)
    ));
    assert!(matches!(
        page.open_page(PageConnection::Available),
        Effect::LoadPage(_)
    ));
    assert!(page.page_error().is_none());
    assert!(page.page_loading());
}
