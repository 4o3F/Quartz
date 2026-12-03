use super::super::{
    selfreg::{ChainForm, object_id},
    timeline::tests::shell,
};
use super::*;
use crate::model::selfreg::LadderEvidence;
fn id(value: u8) -> wire::selfreg::ProtocolObjectId {
    format!("00000000-0000-4000-8000-{value:012}")
        .parse()
        .expect("id")
}
fn uuid(value: u8) -> wire::selfreg::SelfregRequestUuid {
    wire::selfreg::SelfregRequestUuid(id(value).0)
}
fn loaded() -> Loaded {
    let mut form = ChainForm::new(id(1), id(2));
    form.name = "Research".into();
    form.marker = "Desk".into();
    let pending = wire::selfreg::FocusPendingSuspect {
        summary: None,
        target: wire::selfreg::FocusSuspectRefView {
            object: id(1),
            generation: wire::selfreg::ChainGeneration(2),
            event_id: wire::selfreg::SelfregEventId(7),
        },
        evidence: wire::selfreg::SelfregEvidenceView::None,
        at: 100,
    };
    Loaded {
        state: wire::selfreg::FocusObjectState {
            requires_confirmation: false,
            definition: selfreg::decode(&wire::selfreg::FocusDefinition::Chain {
                definition: form.definition().expect("definition"),
            })
            .expect("view"),
            generation: wire::selfreg::ChainGeneration(2),
            node_number: 3,
            phase: wire::selfreg::FocusPhase::Ready,
            archived: false,
            pending: vec![pending.clone()],
            precedents: vec![],
            hierarchy: vec![],
            history_complete: true,
        },
        version: wire::selfreg::SelfregVersion(8),
        pending,
        evidence: Evidence {
            fields: LadderEvidence {
                title: Some("Visible title".into()),
                document: Some("paper.pdf".into()),
                domain: Some("example.org".into()),
                application: Some("exe:editor.exe".into()),
                category: Some(id(5).0),
            },
            application: Some("Editor".into()),
            ..Default::default()
        },
    }
}
fn ready() -> Ready {
    Ready::new(loaded(), wire::selfreg::PrecedentId(id(3).0))
}
fn preview(ready: &Ready) -> wire::selfreg::FocusPreviewAllowResponse {
    serde_json::from_value(serde_json::json!({"token":"preview","version":8,"generation":2,"text":"Research","scope":ready.model.scope(),"days":30,"matched_duration_ms":1000,"matched_tasks":1,"matched_segments":1,"missing_facts":0,"applications":[],"domains":[],"samples":[],"truncated":false})).expect("preview")
}
#[test]
fn narrowest_scope_and_private_title_degrade_without_guessing() {
    let ready = ready();
    assert_eq!(ready.model.scope(), wire::selfreg::PrecedentScope::Title);
    let mut data = loaded();
    data.evidence.fields.title = None;
    let ready = Ready::new(data, wire::selfreg::PrecedentId(id(3).0));
    assert_eq!(ready.model.scope(), wire::selfreg::PrecedentScope::Document);
    assert!(
        !ready
            .model
            .scopes()
            .any(|s| s == wire::selfreg::PrecedentScope::Title)
    );
}
#[test]
fn blank_text_and_missing_or_expired_preview_block_allow() {
    let mut ready = ready();
    assert!(!ready.can_allow(100));
    ready.model.set_text("Research");
    ready.new_text = "Research".into();
    ready.machine = true;
    ready.model.set_machine_scope(ready.model.scope());
    assert!(!ready.can_allow(100));
    let request = ready.model.preview_request().expect("request");
    assert!(ready.model.accept_preview(request, preview(&ready), 100));
    assert!(ready.can_allow(101));
    assert!(!ready.can_allow(600100));
    ready.model.set_text("Changed");
    assert!(!ready.can_allow(101));
}
#[test]
fn allow_and_fail_requests_bind_target_generation_and_version() {
    let mut ready = ready();
    ready.model.set_text("Research");
    let allow = ready.allow(uuid(6), 100).expect("allow");
    assert_eq!(allow.expected_version, wire::selfreg::SelfregVersion(8));
    assert_eq!(allow.suspect, ready.target);
    assert!(allow.preview_token.is_none());
    assert!(ready.allow(uuid(6), 100).is_none());
    ready.model.finish_save();
    let fail = ready
        .fail(uuid(9), wire::selfreg::SelfregVersion(9))
        .expect("fail");
    assert_eq!(fail.suspect.generation, wire::selfreg::ChainGeneration(2));
    assert_eq!(fail.expected_version, wire::selfreg::SelfregVersion(9));
}
#[test]
fn caps_are_submitted_after_a_fresh_preview_and_invalid_minutes_are_rejected() {
    let mut ready = ready();
    ready.model.set_text("Research");
    ready.machine = true;
    ready.model.set_machine_scope(ready.model.scope());
    ready.continuous = "3".into();
    ready.cumulative = "7".into();
    ready.update_caps();
    assert!(
        ready
            .model
            .set_machine_scope(wire::selfreg::PrecedentScope::Application)
    );
    assert!(!ready.invalid_caps());
    assert!(!ready.can_allow(100));
    let request = ready.model.preview_request().expect("request");
    let wire::selfreg::PrecedentChoice::New {
        machine_condition: Some(rule),
        ..
    } = &request.precedent
    else {
        panic!("machine condition");
    };
    assert_eq!(
        rule.caps
            .expect("caps")
            .continuous_ms
            .expect("continuous")
            .get(),
        180_000
    );
    assert_eq!(
        rule.caps
            .expect("caps")
            .cumulative_ms
            .expect("cumulative")
            .get(),
        420_000
    );
    let mut response = preview(&ready);
    response.capped_duration_ms = 9000;
    assert!(ready.model.accept_preview(request, response, 100));
    assert_eq!(
        ready.model.preview().expect("preview").capped_duration_ms,
        9000
    );
    assert!(ready.allow(uuid(9), 101).is_some());
    ready.model.finish_save();
    ready.continuous = "4".into();
    ready.update_caps();
    assert!(!ready.can_allow(101));
    for invalid in ["0", "-1", "1.5", "18446744073709551615", "abc"] {
        ready.continuous = invalid.into();
        ready.update_caps();
        assert!(ready.invalid_caps(), "{invalid}");
        assert!(ready.allow(uuid(9), 101).is_none());
    }
    ready.machine = false;
    ready.model.text_only();
    assert!(ready.can_allow(101));
}
#[test]
fn deep_link_matches_event_uuid_and_rejects_handled_or_old_generation() {
    let data = loaded();
    let mut history = wire::selfreg::SelfregHistoryResponse {
        events: vec![],
        next: None,
        version: wire::selfreg::SelfregVersion(8),
        history_complete: true,
    };
    history.events.push(wire::selfreg::SelfregEventRecord {
        payload: wire::selfreg::SelfregEventPayload {
            version: 1,
            data: serde_json::json!({"metadata":{"request_uuid":uuid(7)}}),
        },
        id: wire::selfreg::SelfregEventId(7),
        object: id(1),
        kind: "violation_suspected".into(),
        at: 100,
        logical_day: wire::selfreg::SelfregLogicalDayView {
            date: "2026-11-29".parse().expect("date"),
            start_utc_ms: 0,
            end_utc_ms: 86400000,
        },
        configuration_version: 1,
        generation: wire::selfreg::ChainGeneration(2),
        source: wire::selfreg::SelfregSignalSource::Monitor,
        evidence: wire::selfreg::SelfregEvidenceView::None,
    });
    let target = Target::Link(wire::selfreg::SelfregOpenReview::Pending {
        preselect_allow: false,
        object: id(1),
        generation: wire::selfreg::ChainGeneration(2),
        event_uuid: uuid(7),
        version: wire::selfreg::SelfregVersion(8),
    });
    assert!(evidence::locate(&target, &data.state, &history).is_some());
    let old = Target::Link(wire::selfreg::SelfregOpenReview::Pending {
        preselect_allow: false,
        object: id(1),
        generation: wire::selfreg::ChainGeneration(1),
        event_uuid: uuid(7),
        version: wire::selfreg::SelfregVersion(8),
    });
    assert!(evidence::locate(&old, &data.state, &history).is_none());
    let mut state = data.state;
    state.pending.clear();
    assert!(evidence::locate(&target, &state, &history).is_none());
    assert!(
        evidence::locate(
            &Target::Link(wire::selfreg::SelfregOpenReview::Handled),
            &state,
            &history
        )
        .is_none()
    );
}
#[test]
fn deleted_evidence_keeps_text_judgment_and_copy_is_editable_safe_text() {
    let mut data = loaded();
    data.evidence.deleted = true;
    data.evidence.fields.title = None;
    let mut ready = Ready::new(data, wire::selfreg::PrecedentId(id(3).0));
    assert!(ready.model.scopes().next().is_none());
    ready.model.set_text("Research");
    assert!(ready.can_allow(100));
    let text = ready.report();
    assert!(text.contains("quartz-rules/1"));
    assert!(text.contains("rule-format.md"));
    for forbidden in [
        "secret_protected",
        "signature",
        "Visible title",
        "OneTimeSourceSecret",
    ] {
        assert!(!text.contains(forbidden), "{forbidden}");
    }
}
#[test]
fn feedback_is_shown_once_and_narrow_panel_uses_existing_overlay_rules() {
    let mut shell = shell();
    shell
        .selfreg_screen
        .observe_toast_feedback(Some(wire::selfreg::ToastFeedback::Handled));
    assert_eq!(
        shell.selfreg_screen.adjudication.notice,
        Some(Msg::AdjudicateHandled)
    );
    shell.selfreg_screen.adjudication.notice = None;
    shell
        .selfreg_screen
        .observe_toast_feedback(Some(wire::selfreg::ToastFeedback::Handled));
    assert!(shell.selfreg_screen.adjudication.notice.is_none());
    shell
        .selfreg_screen
        .observe_toast_feedback(Some(wire::selfreg::ToastFeedback::Expired));
    assert_eq!(
        shell.selfreg_screen.adjudication.notice,
        Some(Msg::AdjudicateExpired)
    );
    shell.selfreg_screen.adjudication.panel = Panel::Ready(Box::new(ready()));
    assert!(shell.replace_side_panel(Some(super::super::side_panel::SidePanel::Adjudication)));
    assert_eq!(
        shell.side_panel,
        Some(super::super::side_panel::SidePanel::Adjudication)
    );
    let sizes = shell.tokens.metrics().shell_sizes();
    use crate::layout::{NavLayout, PanelPlacement, PanelState, ShellLayout};
    assert_eq!(
        ShellLayout::resolve(1280., NavLayout::Rail, PanelState::Open, &sizes).panel,
        PanelPlacement::Beside
    );
    assert_eq!(
        ShellLayout::resolve(640., NavLayout::Rail, PanelState::Open, &sizes).panel,
        PanelPlacement::Overlay
    );
    assert!(shell.replace_side_panel(None));
    assert_eq!(shell.side_panel, None);
}
#[test]
fn local_target_uses_numeric_event_and_exact_chain() {
    let data = loaded();
    let target = Target::Local(wire::selfreg::FocusSuspectRef {
        object: object_id(&data.state).clone(),
        generation: wire::selfreg::ChainGeneration(2),
        event_id: wire::selfreg::SelfregEventId(7),
    });
    let history = wire::selfreg::SelfregHistoryResponse {
        events: vec![],
        next: None,
        version: wire::selfreg::SelfregVersion(8),
        history_complete: true,
    };
    assert!(evidence::locate(&target, &data.state, &history).is_some());
}

#[test]
fn notification_button_preselects_allow_and_body_and_local_review_leave_choice_empty() {
    let mut ready = ready();
    for preselect_allow in [true, false] {
        ready.preselect(&Target::Link(wire::selfreg::SelfregOpenReview::Pending {
            preselect_allow,
            object: id(1),
            generation: wire::selfreg::ChainGeneration(2),
            event_uuid: uuid(7),
            version: wire::selfreg::SelfregVersion(8),
        }));
        assert_eq!(ready.outcome, preselect_allow.then_some(true));
        assert_eq!(ready.model.submission, Submission::Editing);
    }
    ready.preselect(&Target::Local(ready.target.clone()));
    assert_eq!(ready.outcome, None);
    let legacy: wire::selfreg::SelfregOpenReview = serde_json::from_value(serde_json::json!({
        "kind":"pending", "object":id(1), "generation":2, "event_uuid":uuid(7), "version":8
    }))
    .expect("legacy review message");
    ready.preselect(&Target::Link(legacy));
    assert_eq!(ready.outcome, None);
}
