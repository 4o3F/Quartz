use super::*;
use crate::app::shell::side_panel::SidePanel;
fn id(number: u8) -> wire::selfreg::ProtocolObjectId {
    format!("00000000-0000-4000-8000-{number:012}")
        .parse()
        .expect("id")
}
fn uuid() -> wire::selfreg::SelfregRequestUuid {
    wire::selfreg::SelfregRequestUuid(id(9).0)
}
fn enabled() -> SelfRegScreen<()> {
    let mut page = SelfRegScreen::with_focus(
        crate::app::shell::pages::selfreg::SelfRegContext {
            formatter: crate::format::Formatter::new(quartz_i18n::Language::English),
            tokens: crate::app::runtime::ThemeBundle::embedded()
                .expect("embedded theme")
                .tokens(),
            text_scale: crate::text_scale::TextScale::UNSCALED,
            mode: gpui_kit::component::ThemeMode::Light,
        },
        (),
        (),
    );
    page.enabled = Some(true);
    page.selfreg.snapshot=Some(serde_json::from_value(serde_json::json!({"instance_id":"test","version":1,"enabled":true,"focus":[],"policies":[],"pending_count":0,"logical_day":{"date":"2026-11-29","start_utc_ms":0,"end_utc_ms":86400000}})).expect("snapshot"));
    page.selfreg.loaded_version = Some(wire::selfreg::SelfregVersion(1));
    page
}
#[test]
fn page_visibility_and_tabs_follow_enabled_state() {
    let mut page = enabled();
    assert!(page.selfreg_visible());
    page.select_selfreg_tab(Tab::Policies);
    assert_eq!(page.selfreg_view.tab, Tab::Policies);
    page.select_selfreg_tab(Tab::Focus);
    assert_eq!(page.selfreg_view.tab, Tab::Focus);
    page.enabled = Some(false);
    assert!(!page.selfreg_visible());
    assert!(!page.selfreg_write_ready());
}

#[test]
fn cold_start_review_deep_link_survives_the_first_snapshot() {
    let mut page = enabled();
    let intent = wire::selfreg::SelfregOpenReview::Pending {
        preselect_allow: false,
        object: id(1),
        generation: wire::selfreg::ChainGeneration(2),
        event_uuid: uuid(),
        version: wire::selfreg::SelfregVersion(1),
    };
    page.adjudication.state.intent = Some(intent.clone());
    page.selfreg_view.open_review = Some(wire::selfreg::FocusSuspectRef {
        object: id(1),
        generation: wire::selfreg::ChainGeneration(2),
        event_id: wire::selfreg::SelfregEventId(1),
    });
    page.adjudication.state.panel = crate::model::selfreg::adjudication::Panel::Loading;
    page.selfreg.policies.panel = Some(PolicyPanel::Settle(id(3)));
    page.selfreg.page_loading = true;
    assert!(!page.sync_selfreg_instance());
    assert_eq!(page.selfreg.instance, Some(wire::InstanceId("test".into())));
    assert_eq!(page.adjudication.state.intent, Some(intent));
    assert!(page.selfreg_view.open_review.is_some());
    assert!(matches!(
        page.adjudication.state.panel,
        crate::model::selfreg::adjudication::Panel::Loading
    ));
    assert!(matches!(
        page.selfreg.policies.panel,
        Some(PolicyPanel::Settle(_))
    ));
    assert!(page.selfreg.page_loading);
    assert_eq!(
        page.selfreg.loaded_version,
        Some(wire::selfreg::SelfregVersion(1))
    );
}
#[test]
fn closing_policy_panel_cancels_its_preview_and_expiry_without_releasing_a_write() {
    let mut page = enabled();
    page.selfreg.policies.panel = Some(PolicyPanel::Extinguish(id(3)));
    page.selfreg_view.policy_preview = Some(Task::ready(()));
    page.selfreg.policies.preview_loading = true;
    page.selfreg_view.policy_expiry = Some(Task::ready(()));
    page.selfreg.busy = true;
    page.close_policy_state();
    assert!(page.selfreg.policies.panel.is_none());
    assert!(page.selfreg_view.policy_preview.is_none());
    assert!(page.selfreg_view.policy_expiry.is_none());
    assert!(!page.selfreg.busy);
    page.selfreg.busy = true;
    page.close_policy_state();
    assert!(page.selfreg.busy);
}
#[test]
fn core_restart_closes_review_and_resets_page_versions() {
    let mut page = enabled();
    page.selfreg.instance = Some(wire::InstanceId("test".into()));
    page.selfreg.page_loading = true;
    page.selfreg.busy = true;
    page.adjudication.expiry = Some(Task::ready(()));
    page.selfreg.policies.version = wire::selfreg::SelfregVersion(9);
    page.adjudication.state.panel = crate::model::selfreg::adjudication::Panel::Loading;
    let snapshot = page.selfreg.snapshot.as_mut().expect("snapshot");
    snapshot.instance_id = wire::InstanceId("restarted".into());
    snapshot.version = wire::selfreg::SelfregVersion(0);
    assert!(page.sync_selfreg_instance());
    assert!(matches!(
        page.adjudication.state.panel,
        crate::model::selfreg::adjudication::Panel::Closed
    ));
    assert_eq!(
        page.selfreg.policies.version,
        wire::selfreg::SelfregVersion::default()
    );
    assert!(page.adjudication.expiry.is_none());
    assert_eq!(page.selfreg.loaded_version, None);
    assert!(!page.selfreg.page_loading);
    assert!(!page.selfreg.busy);
    assert!(!page.sync_selfreg_instance());
}

#[test]
fn compact_tree_indentation_is_bounded_at_six_levels() {
    assert_eq!(
        crate::app::shell::pages::rules::view::tree_indent(7),
        crate::app::shell::pages::rules::view::tree_indent(6)
    );
    let sizes = enabled().tokens.metrics().shell_sizes();
    let layout = crate::layout::ShellLayout::resolve(
        640.,
        crate::layout::NavLayout::Expanded,
        crate::layout::PanelState::Closed,
        &sizes,
    );
    assert_eq!(layout.nav, crate::layout::NavLayout::Rail);
    assert!(crate::app::shell::pages::rules::view::tree_indent(usize::MAX) < 640. - 48. - 360.);
}

#[test]
fn policy_tree_keyboard_navigation_opens_and_closes_the_selected_review() {
    let mut page = enabled();
    page.select_selfreg_tab(Tab::Policies);
    let row:wire::selfreg::PolicyTreeRow=serde_json::from_value(serde_json::json!({"policy":{"definition":{"version":1,"id":"00000000-0000-4000-8000-000000000003","name":"Walk","description":"Walk daily","kind":"active","evaluation":{"kind":"manual"}},"configuration_version":1,"generation":1,"parent":null,"lit":true,"archived":false,"internalized_days":4},"depth":0})).expect("row");
    page.selfreg.policies.rows.push(row);
    assert!(page.tree_key("down"));
    assert_eq!(page.selfreg.policies.tree_selected, Some(id(3)));
    assert!(page.tree_key("enter"));
    assert_eq!(
        page.side_panel,
        Some(crate::app::shell::side_panel::SidePanel::PolicySettle)
    );
    assert!(matches!(
        page.selfreg.policies.panel,
        Some(PolicyPanel::Settle(_))
    ));
    assert!(page.tree_key("escape"));
    assert_eq!(page.side_panel, None);
    assert!(page.selfreg.policies.panel.is_none());
    assert!(page.selfreg.policies.parent.is_none());
}

#[tokio::test]
async fn page_loader_continues_both_histories_without_changing_snapshot_version() {
    fn history(
        events: &[wire::selfreg::SelfregEventRecord],
        next: Option<wire::selfreg::SelfregEventId>,
        version: u64,
        complete: bool,
    ) -> wire::selfreg::SelfregHistoryResponse {
        wire::selfreg::SelfregHistoryResponse {
            events: events.to_vec(),
            next,
            version: wire::selfreg::SelfregVersion(version),
            history_complete: complete,
        }
    }
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../quartz-protocol/tests/fixtures/selfreg-page.json"
    )))
    .expect("page fixture");
    let mut page: wire::selfreg::SelfregPageResponse =
        serde_json::from_value(fixture.get("response").expect("response").clone())
            .expect("page response");
    page.version = wire::selfreg::SelfregVersion(500);
    for version in [
        &mut page.chains.version,
        &mut page.tree.version,
        &mut page.library.version,
        &mut page.review.version,
    ] {
        *version = page.version;
    }
    let focus: Vec<_> = (1..=205)
        .map(|n| {
            let mut event = page.history.events.first().expect("first item").clone();
            event.id = wire::selfreg::SelfregEventId(n * 2 - 1);
            event
                .payload
                .data
                .as_object_mut()
                .expect("event payload object")
                .insert("padding".to_owned(), serde_json::json!("x".repeat(4096)));
            event
        })
        .collect();
    let policies: Vec<_> = (1..=203)
        .map(|n| {
            let mut event = page
                .policy_history
                .events
                .first()
                .expect("first item")
                .clone();
            event.id = wire::selfreg::SelfregEventId(n * 2);
            event
                .payload
                .data
                .as_object_mut()
                .expect("event payload object")
                .insert("padding".to_owned(), serde_json::json!("x".repeat(4096)));
            event
        })
        .collect();
    page.history = history(
        focus.get(..50).expect("history page range"),
        Some(focus.get(49).expect("item 49").id),
        500,
        true,
    );
    page.policy_history = history(
        policies.get(..50).expect("history page range"),
        Some(policies.get(49).expect("item 49").id),
        500,
        false,
    );
    let focus_second = history(
        focus.get(50..150).expect("history page range"),
        Some(focus.get(149).expect("item 149").id),
        501,
        true,
    );
    let focus_third = history(
        focus.get(150..).expect("history page range"),
        None,
        502,
        false,
    );
    let policy_second = history(
        policies.get(50..150).expect("history page range"),
        Some(policies.get(149).expect("item 149").id),
        503,
        true,
    );
    let policy_third = history(
        policies.get(150..).expect("history page range"),
        None,
        504,
        true,
    );
    let day = page.review.logical_day.clone();
    let responses = vec![
        (
            wire::Op::SelfregPage,
            serde_json::json!({"logical_day":day,"after":null,"policy_after":null}),
            serde_json::to_value(&page).expect("page"),
        ),
        (
            wire::Op::FocusHistory,
            serde_json::json!({"object":null,"after":focus.get(49).expect("item 49").id,"limit":null}),
            serde_json::to_value(focus_second).expect("focus second"),
        ),
        (
            wire::Op::FocusHistory,
            serde_json::json!({"object":null,"after":focus.get(149).expect("item 149").id,"limit":null}),
            serde_json::to_value(focus_third).expect("focus third"),
        ),
        (
            wire::Op::PolicyHistory,
            serde_json::json!({"object":null,"after":policies.get(49).expect("item 49").id,"limit":null}),
            serde_json::to_value(policy_second).expect("policy second"),
        ),
        (
            wire::Op::PolicyHistory,
            serde_json::json!({"object":null,"after":policies.get(149).expect("item 149").id,"limit":null}),
            serde_json::to_value(policy_third).expect("policy third"),
        ),
    ];
    for (_, _, body) in &responses {
        let response = wire::Envelope::Response(wire::Response {
            id: Some(wire::RequestId(u64::MAX)),
            outcome: wire::ResponseOutcome::Ok { body: body.clone() },
        });
        wire::encode_json(&response).expect("each response fits a frame");
    }
    let (link, requests) = Link::scripted_selfreg_for_test(responses);
    let actual = load_page(&link, day, None, None)
        .await
        .expect("page with newer history versions");
    drop(link);
    requests.await.expect("request script");
    page.history.events = focus;
    page.history.next = None;
    page.history.history_complete = false;
    page.policy_history.events = policies;
    page.policy_history.next = None;
    assert!(serde_json::to_vec(&actual).expect("assembled page").len() > wire::MAX_FRAME_LEN);
    assert_eq!(actual, page);
}

#[tokio::test]
async fn page_loader_stops_when_neither_history_has_a_cursor() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../quartz-protocol/tests/fixtures/selfreg-page.json"
    )))
    .expect("page fixture");
    let mut page: wire::selfreg::SelfregPageResponse =
        serde_json::from_value(fixture.get("response").expect("response").clone())
            .expect("page response");
    page.history.events.clear();
    page.history.next = None;
    page.policy_history.events.clear();
    page.policy_history.next = None;
    let day = page.review.logical_day.clone();
    let after = Some(wire::selfreg::SelfregEventId(7));
    let policy_after = Some(wire::selfreg::SelfregEventId(9));
    let (link, requests) = Link::scripted_selfreg_for_test(vec![(
        wire::Op::SelfregPage,
        serde_json::json!({"logical_day":day,"after":after,"policy_after":policy_after}),
        serde_json::to_value(&page).expect("page"),
    )]);
    let actual = load_page(&link, day, after, policy_after)
        .await
        .expect("single response");
    drop(link);
    requests.await.expect("request script");
    assert_eq!(actual, page);
}

#[tokio::test]
async fn page_loader_resumes_an_empty_initial_history_page() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../quartz-protocol/tests/fixtures/selfreg-page.json"
    )))
    .expect("page fixture");
    let mut page: wire::selfreg::SelfregPageResponse =
        serde_json::from_value(fixture.get("response").expect("response").clone())
            .expect("page response");
    let mut history = page.history.clone();
    history.next = None;
    history.version.0 += 1;
    page.history.events.clear();
    page.history.next = Some(wire::selfreg::SelfregEventId(0));
    page.policy_history.next = None;
    let day = page.review.logical_day.clone();
    let (link, requests) = Link::scripted_selfreg_for_test(vec![
        (
            wire::Op::SelfregPage,
            serde_json::json!({"logical_day":day,"after":null,"policy_after":null}),
            serde_json::to_value(&page).expect("page"),
        ),
        (
            wire::Op::FocusHistory,
            serde_json::json!({"object":null,"after":0,"limit":null}),
            serde_json::to_value(&history).expect("history"),
        ),
    ]);
    let actual = load_page(&link, day, None, None)
        .await
        .expect("deferred history");
    drop(link);
    requests.await.expect("request script");
    page.history.events = history.events;
    page.history.next = None;
    assert_eq!(actual, page);
}

#[test]
fn replacement_cancels_the_previous_panel() {
    let mut page = enabled();
    let panel = Some(SidePanel::Adjudication);
    page.adjudication.state.panel = crate::model::selfreg::adjudication::Panel::Loading;
    assert!(page.cancel_panel(panel));
    assert!(matches!(
        page.adjudication.state.panel,
        crate::model::selfreg::adjudication::Panel::Closed
    ));
}

#[test]
fn busy_panel_blocks_close_and_replacement() {
    let mut page = enabled();
    page.selfreg.busy = true;
    for panel in [
        SidePanel::Adjudication,
        SidePanel::SelfregForm,
        SidePanel::PolicySettle,
    ] {
        assert!(!page.cancel_panel(Some(panel)));
    }
}

#[test]
fn replacing_a_dirty_chain_waits_for_the_existing_discard_confirmation() {
    use crate::model::selfreg::chains::{ChainForm, TaskMode};
    let mut page = enabled();
    let mut form = ChainForm::new(
        "00000000-0000-4000-8000-000000000001"
            .parse()
            .expect("chain id"),
        "00000000-0000-4000-8000-000000000002"
            .parse()
            .expect("reservation id"),
    );
    form.name = "Research".into();
    form.marker = "At desk".into();
    form.task = TaskMode::Open;
    assert!(form.dirty());
    page.selfreg_view.form = Some(Form::Chain(Box::new(form)));
    page.side_panel = Some(SidePanel::SelfregForm);
    assert!(!page.cancel_panel(page.side_panel));
    assert_eq!(page.side_panel, Some(SidePanel::SelfregForm));
    assert_eq!(page.selfreg_view.leave, Some(Page::SelfReg));
    assert!(page.selfreg_view.form.is_some());
}
#[test]
fn a_removed_settlement_target_releases_the_panel_slot() {
    let mut page = enabled();
    let object = "00000000-0000-4000-8000-000000000001"
        .parse()
        .expect("policy id");
    page.side_panel = Some(SidePanel::PolicySettle);
    page.selfreg.policies.panel =
        Some(crate::app::shell::pages::selfreg::view::PolicyPanel::Settle(object));
    assert!(!page.settlement_available());
    assert!(page.cancel_panel(page.side_panel));
    page.side_panel = None;
    assert_eq!(page.side_panel, None);
    assert!(page.selfreg.policies.panel.is_none());
}

#[test]
fn closing_a_clean_policy_form_clears_inputs_without_a_discard_prompt() {
    let mut page = enabled();
    let form = crate::model::selfreg::policies::PolicyForm::new(id(1));
    page.selfreg_view.form = Some(Form::Policy(form));
    assert!(page.cancel_panel(Some(SidePanel::SelfregForm)));
    assert!(page.selfreg_view.form.is_none());
    assert!(page.selfreg_view.inputs.is_empty());
    assert!(page.selfreg_view.leave.is_none());
}

#[test]
fn navigation_guard_keeps_dirty_forms_and_allows_reselecting_the_page() {
    use crate::app::shell::page_lifecycle::LeaveOutcome;
    let mut page = enabled();
    assert_eq!(page.leave_outcome(Page::Today), LeaveOutcome::Allow);
    page.selfreg_view.dirty = true;
    assert_eq!(
        page.leave_outcome(Page::Settings),
        LeaveOutcome::BlockAndPrompt
    );
    assert_eq!(page.leave_outcome(Page::SelfReg), LeaveOutcome::Allow);
    assert!(page.selfreg_view.dirty);
    assert!(page.selfreg_view.leave.is_none());
}

#[test]
fn navigation_guard_blocks_busy_selfreg_even_without_a_dirty_form() {
    use crate::app::shell::page_lifecycle::LeaveOutcome;
    let mut page = enabled();
    page.selfreg.busy = true;
    assert_eq!(page.leave_outcome(Page::Week), LeaveOutcome::BlockAndPrompt);
    assert_eq!(
        page.leave_outcome(Page::SelfReg),
        LeaveOutcome::BlockAndPrompt
    );
    assert!(page.selfreg_view.leave.is_none());
}

#[test]
fn an_injected_display_clock_and_labels_do_not_change_the_observed_time() {
    let mut page = enabled();
    page.selfreg.display_at = 75_780_000;
    page.selfreg_view.time_pattern = Some("%H:%M".into());
    assert_eq!(page.deadline_time(75_780_000), "21:03");
    page.selfreg_view
        .time_labels
        .insert(75_780_000, "Observed at 21:14".into());
    assert_eq!(page.deadline_time(75_780_000), "Observed at 21:14");
    assert_eq!(page.selfreg.display_at, 75_780_000);
}
#[test]
fn review_debug_does_not_expose_entry_text() {
    let review = ReviewTimeline {
        settlement: "private settlement".into(),
        entries: vec![ReviewEntry {
            time: "19:12".into(),
            kind: Msg::SelfregHistoryRecord,
            text: "private document title".into(),
            source: "private source".into(),
        }],
    };
    let debug = format!("{review:?}");
    assert!(!debug.contains("private"));
    assert!(debug.contains("entries: 1"));
}
