use super::*;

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
            quartz_protocol::Op::SelfregPage,
            serde_json::json!({"logical_day":day,"after":null,"policy_after":null}),
            serde_json::to_value(&page).expect("page"),
        ),
        (
            quartz_protocol::Op::FocusHistory,
            serde_json::json!({"object":null,"after":focus.get(49).expect("item 49").id,"limit":null}),
            serde_json::to_value(focus_second).expect("focus second"),
        ),
        (
            quartz_protocol::Op::FocusHistory,
            serde_json::json!({"object":null,"after":focus.get(149).expect("item 149").id,"limit":null}),
            serde_json::to_value(focus_third).expect("focus third"),
        ),
        (
            quartz_protocol::Op::PolicyHistory,
            serde_json::json!({"object":null,"after":policies.get(49).expect("item 49").id,"limit":null}),
            serde_json::to_value(policy_second).expect("policy second"),
        ),
        (
            quartz_protocol::Op::PolicyHistory,
            serde_json::json!({"object":null,"after":policies.get(149).expect("item 149").id,"limit":null}),
            serde_json::to_value(policy_third).expect("policy third"),
        ),
    ];
    for (_, _, body) in &responses {
        let response = quartz_protocol::Envelope::Response(quartz_protocol::Response {
            id: Some(quartz_protocol::RequestId(u64::MAX)),
            outcome: quartz_protocol::ResponseOutcome::Ok { body: body.clone() },
        });
        quartz_protocol::encode_json(&response).expect("each response fits a frame");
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
    assert!(
        serde_json::to_vec(&actual).expect("assembled page").len() > quartz_protocol::MAX_FRAME_LEN
    );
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
        quartz_protocol::Op::SelfregPage,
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
            quartz_protocol::Op::SelfregPage,
            serde_json::json!({"logical_day":day,"after":null,"policy_after":null}),
            serde_json::to_value(&page).expect("page"),
        ),
        (
            quartz_protocol::Op::FocusHistory,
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
fn compact_tree_indentation_is_bounded_at_six_levels() {
    assert_eq!(
        crate::app::shell::pages::rules::view::tree_indent(7),
        crate::app::shell::pages::rules::view::tree_indent(6)
    );
    let tokens = crate::app::runtime::ThemeBundle::embedded()
        .expect("embedded theme")
        .tokens();
    let sizes = tokens.metrics().shell_sizes();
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

#[test]
fn daily_review_history_labels_split_config_events_and_omit_redundant_user_source() {
    use strum::VariantArray as _;
    for &kind in wire::selfreg::ProtocolEventKind::VARIANTS {
        assert_ne!(
            render::history_event_msg(Some(kind)),
            Msg::SelfregHistoryRecord,
            "every known event kind should have a dedicated label: {kind:?}"
        );
    }
    assert_eq!(render::history_event_msg(None), Msg::SelfregHistoryRecord);
    assert!(render::is_config_history_event(Some(
        wire::selfreg::ProtocolEventKind::ChainCreated
    )));
    assert!(render::is_config_history_event(Some(
        wire::selfreg::ProtocolEventKind::PolicyUpdated
    )));
    assert!(!render::is_config_history_event(Some(
        wire::selfreg::ProtocolEventKind::SessionStarted
    )));
    assert!(!render::is_config_history_event(Some(
        wire::selfreg::ProtocolEventKind::PolicySettled
    )));
    assert_eq!(
        render::history_source_msg(&wire::selfreg::SelfregSignalSource::User),
        None
    );
    assert_eq!(
        render::history_source_msg(&wire::selfreg::SelfregSignalSource::Hotkey),
        Some(Msg::SelfregSourceHotkey)
    );
    assert_eq!(
        render::history_source_msg(&wire::selfreg::SelfregSignalSource::Tray),
        Some(Msg::SelfregSourceTray)
    );
    assert_eq!(
        render::history_source_msg(&wire::selfreg::SelfregSignalSource::Cli),
        Some(Msg::SelfregSourceCli)
    );
    assert_eq!(
        render::history_source_msg(&wire::selfreg::SelfregSignalSource::Monitor),
        Some(Msg::SelfregSourceMonitor)
    );
}
