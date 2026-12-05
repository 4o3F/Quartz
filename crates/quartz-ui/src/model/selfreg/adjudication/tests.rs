use super::*;
use crate::model::selfreg::chains::ChainForm;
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
            definition: serde_json::from_value(
                serde_json::to_value(wire::selfreg::FocusDefinition::Chain {
                    definition: form.definition().expect("definition"),
                })
                .expect("definition JSON"),
            )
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
#[test]
fn ready_debug_redacts_draft_text_and_activity_details() {
    let mut ready = ready();
    ready.new_text = "private precedent draft".into();
    ready.activity_summary = Some("private activity summary".into());
    ready.activity_rows.push(ActivityRow {
        date: "2026-11-29".into(),
        title: "private activity title".into(),
        duration: "1 min".into(),
    });
    let panel = Panel::Ready(Box::new(ready));
    for debug in [format!("{panel:?}"), format!("{panel:#?}")] {
        assert!(debug.contains("Ready"));
        assert!(debug.contains("[redacted]"));
        for private in [
            "private precedent draft",
            "private activity summary",
            "private activity title",
            "Visible title",
            "paper.pdf",
        ] {
            assert!(!debug.contains(private), "Debug exposed {private}");
        }
    }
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

#[test]
fn adjudication_response_maps_all_server_evidence_fields() {
    let original = loaded();
    let mapped = Loaded::from(wire::selfreg::FocusEvidenceLoaded {
        state: original.state.clone(),
        version: original.version,
        pending: original.pending.clone(),
        evidence: wire::selfreg::FocusEvidence {
            title: Some("Visible title".into()),
            document: Some("paper.pdf".into()),
            application_identity: Some("exe:editor.exe".into()),
            category: Some(id(5).0),
            application: Some("Editor".into()),
            domain: Some("example.org".into()),
            duration_ms: 1200,
            source: wire::selfreg::FocusEvidenceSource::External {
                name: Some("Timer".into()),
            },
            deleted: true,
            incomplete: true,
        },
    });
    assert_eq!(mapped.state, original.state);
    assert_eq!(mapped.pending, original.pending);
    assert_eq!(mapped.version, original.version);
    assert_eq!(mapped.evidence.fields.title, original.evidence.fields.title);
    assert_eq!(
        mapped.evidence.fields.document,
        original.evidence.fields.document
    );
    assert_eq!(
        mapped.evidence.fields.domain,
        original.evidence.fields.domain
    );
    assert_eq!(
        mapped.evidence.fields.application,
        original.evidence.fields.application
    );
    assert_eq!(
        mapped.evidence.fields.category,
        original.evidence.fields.category
    );
    assert_eq!(mapped.evidence.application.as_deref(), Some("Editor"));
    assert_eq!(mapped.evidence.domain.as_deref(), Some("example.org"));
    assert_eq!(mapped.evidence.duration_ms, 1200);
    assert!(mapped.evidence.deleted && mapped.evidence.incomplete);
    assert!(matches!(mapped.evidence.source, Source::External(Some(name)) if name == "Timer"));
}

fn adjudication() -> Adjudication {
    Adjudication {
        panel: Panel::Ready(Box::new(ready())),
        ..Default::default()
    }
}
fn current(state: &Adjudication) -> &Ready {
    let Panel::Ready(ready) = &state.panel else {
        panic!("ready adjudication");
    };
    ready
}
fn page() -> SelfRegPage {
    let mut page = SelfRegPage::default();
    page.data.snapshot = Some(serde_json::from_value(serde_json::json!({"instance_id":"test","version":8,"enabled":true,"focus":[],"policies":[],"pending_count":1,"logical_day":{"date":"2026-11-29","start_utc_ms":0,"end_utc_ms":86400000}})).expect("snapshot"))
    ;
    page.data.chains = vec![loaded().state];
    page.set_loaded_version(Some(wire::selfreg::SelfregVersion(8)));
    page
}
fn preview_load(state: &mut Adjudication, at: i64) -> PreviewLoad {
    let Effect::Preview(load) = state.begin_preview(at) else {
        panic!("preview effect");
    };
    load
}
fn link_target(preselect_allow: bool) -> Target {
    Target::Link(wire::selfreg::SelfregOpenReview::Pending {
        preselect_allow,
        object: id(1),
        generation: wire::selfreg::ChainGeneration(2),
        event_uuid: uuid(7),
        version: wire::selfreg::SelfregVersion(8),
    })
}

#[test]
fn target_requests_keep_each_evidence_address() {
    let suspect = ready().target;
    assert_eq!(
        Target::Local(suspect.clone())
            .request()
            .expect("local request")
            .target,
        wire::selfreg::FocusEvidenceTarget::Suspect { suspect }
    );
    for preselect in [true, false] {
        assert_eq!(
            link_target(preselect)
                .request()
                .expect("pending request")
                .target,
            wire::selfreg::FocusEvidenceTarget::Pending {
                object: id(1),
                generation: wire::selfreg::ChainGeneration(2),
                event_uuid: uuid(7),
            }
        );
    }
    assert_eq!(
        Target::Link(wire::selfreg::SelfregOpenReview::PendingList)
            .request()
            .expect("list request")
            .target,
        wire::selfreg::FocusEvidenceTarget::PendingList {}
    );
    assert!(
        Target::Link(wire::selfreg::SelfregOpenReview::Handled)
            .request()
            .is_none()
    );
    assert!(
        Target::Link(wire::selfreg::SelfregOpenReview::Abandon {
            object: id(1),
            generation: wire::selfreg::ChainGeneration(2),
            version: wire::selfreg::SelfregVersion(8),
        })
        .request()
        .is_none()
    );
}

#[test]
fn replacing_or_closing_loads_drops_old_successes_and_errors() {
    let mut state = Adjudication::default();
    let Effect::Load(first) = state.begin_load(link_target(true)) else {
        panic!("first load");
    };
    let Effect::Load(second) = state.begin_load(link_target(false)) else {
        panic!("second load");
    };
    assert!(!state.finish_load(first.generation, Err(LoadDataError::InvalidData), None));
    assert!(matches!(state.panel, Panel::Loading));
    assert!(state.error.is_none());
    assert!(state.finish_load(
        second.generation,
        Ok(Some(loaded())),
        Some(wire::selfreg::PrecedentId(id(3).0))
    ));
    assert_eq!(current(&state).outcome, None);
    state.close();
    assert!(!state.finish_load(
        second.generation,
        Ok(Some(loaded())),
        Some(wire::selfreg::PrecedentId(id(3).0))
    ));
    assert!(matches!(state.panel, Panel::Closed));
    assert!(state.target.is_none());
}

#[test]
fn load_completion_preselects_and_handles_missing_evidence_errors_and_ids() {
    let mut state = Adjudication::default();
    let Effect::Load(load) = state.begin_load(link_target(true)) else {
        panic!("load");
    };
    assert!(state.finish_load(
        load.generation,
        Ok(Some(loaded())),
        Some(wire::selfreg::PrecedentId(id(3).0))
    ));
    assert_eq!(current(&state).outcome, Some(true));
    assert!(state.finish_load(load.generation, Err(LoadDataError::InvalidData), None));
    assert!(matches!(state.panel, Panel::Failed));
    assert!(state.error.is_some());
    let Effect::Load(load) = state.begin_load(link_target(true)) else {
        panic!("retry");
    };
    assert!(state.error.is_none());
    assert!(state.finish_load(load.generation, Ok(Some(loaded())), None));
    assert!(matches!(state.panel, Panel::Failed));
    assert!(state.finish_load(load.generation, Ok(None), None));
    assert!(matches!(state.panel, Panel::Handled));
}

#[test]
fn preview_completion_rejects_edits_and_closed_panel_responses() {
    let mut state = adjudication();
    state.set_text("Research".into());
    assert!(matches!(state.toggle_machine(), Effect::RefreshPreview));
    let load = preview_load(&mut state, 100);
    assert!(matches!(state.begin_preview(101), Effect::None));
    let response = preview(current(&state));
    assert!(matches!(
        state.set_text("Changed".into()),
        Effect::CancelExpiry
    ));
    assert!(matches!(
        state.finish_preview(load, Ok(response)),
        Some(Effect::None)
    ));
    assert!(!current(&state).previewing);
    assert!(current(&state).model.preview().is_none());
    state.set_text("Research".into());
    let load = preview_load(&mut state, 200);
    let response = preview(current(&state));
    assert!(matches!(
        state.finish_preview(load, Ok(response)),
        Some(Effect::PreviewExpiry(600_200))
    ));
    assert!(current(&state).can_allow(201));
    assert!(matches!(
        state.set_cap(CapField::Continuous, "2".into()),
        Effect::CancelExpiry
    ));
    assert!(!current(&state).can_allow(201));
    let load = preview_load(&mut state, 300);
    state.close();
    assert!(
        state
            .finish_preview(load, Err(LoadDataError::InvalidData))
            .is_none()
    );
    assert!(matches!(state.panel, Panel::Closed));
    assert!(state.error.is_none());
}

#[test]
fn invalid_caps_block_preview_and_precedent_selection_clears_machine_rule() {
    let mut data = loaded();
    let precedent = wire::selfreg::FocusPrecedent {
        id: wire::selfreg::PrecedentId(id(4).0),
        text: "Existing reason".into(),
        machine_condition: None,
        reuse_count: 2,
        generation: wire::selfreg::ChainGeneration(2),
    };
    data.state.precedents.push(precedent.clone());
    let mut state = Adjudication {
        panel: Panel::Ready(Box::new(Ready::new(
            data,
            wire::selfreg::PrecedentId(id(3).0),
        ))),
        ..Default::default()
    };
    assert!(
        matches!(current(&state).model.precedent(), super::super::PrecedentDraft::Existing { id } if id == &precedent.id)
    );
    state.set_text("Research".into());
    state.write_new();
    state.toggle_machine();
    state.set_cap(CapField::Cumulative, "0".into());
    assert!(current(&state).invalid_caps());
    assert!(matches!(state.begin_preview(100), Effect::None));
    assert!(matches!(state.reuse(&precedent.id), Effect::CancelExpiry));
    assert!(!current(&state).machine);
    assert!(current(&state).can_allow(100));
    state.write_new();
    assert!(
        matches!(current(&state).model.precedent(), super::super::PrecedentDraft::New { text, machine_condition: None, .. } if text == "Research")
    );
}

#[test]
fn judgment_effects_block_duplicates_and_restore_editing_after_failure() {
    let mut state = adjudication();
    let mut page = page();
    state.set_text("Research".into());
    assert!(matches!(
        state.begin_submit(&mut page, uuid(9), 100, PageConnection::Available),
        Effect::None
    ));
    state.select_outcome(true);
    page.session.conflicted = true;
    state.error = Some(LoadDataError::InvalidData);
    let Effect::SendWrite {
        generation,
        write: ReviewWrite::Allow(request),
    } = state.begin_submit(&mut page, uuid(9), 100, PageConnection::Available)
    else {
        panic!("allow effect");
    };
    assert_eq!(request.expected_version, wire::selfreg::SelfregVersion(8));
    assert_eq!(request.suspect, current(&state).target);
    assert!(page.session.busy);
    assert!(!page.session.conflicted);
    assert!(state.error.is_none());
    assert!(matches!(
        state.begin_submit(&mut page, uuid(9), 100, PageConnection::Available),
        Effect::None
    ));
    state.select_outcome(false);
    assert_eq!(current(&state).outcome, Some(true));
    assert!(matches!(
        state.finish_write(&mut page, generation, Err(LoadDataError::InvalidData)),
        Some(Effect::ReloadPage {
            cancel_expiry: false
        })
    ));
    assert!(!page.session.busy);
    assert_eq!(current(&state).model.submission, Submission::Editing);
    assert!(current(&state).model.preview().is_none());
    assert!(state.error.is_some());
    state.select_outcome(false);
    page.data.snapshot.as_mut().expect("snapshot").version = wire::selfreg::SelfregVersion(9);
    page.set_loaded_version(Some(wire::selfreg::SelfregVersion(9)));
    let Effect::SendWrite {
        generation,
        write: ReviewWrite::Fail(request),
    } = state.begin_submit(&mut page, uuid(9), 100, PageConnection::Available)
    else {
        panic!("fail effect");
    };
    assert_eq!(request.expected_version, wire::selfreg::SelfregVersion(9));
    assert_eq!(request.suspect, current(&state).target);
    let receipt = wire::selfreg::SelfregReceipt {
        request_uuid: uuid(9),
        event_ids: vec![],
        state_version: wire::selfreg::SelfregVersion(10),
    };
    assert!(matches!(
        state.finish_write(&mut page, generation, Ok(receipt)),
        Some(Effect::ReloadPage {
            cancel_expiry: true
        })
    ));
    assert!(!page.session.busy);
    assert!(matches!(state.panel, Panel::Handled));
    assert_eq!(
        page.data.snapshot.as_ref().expect("snapshot").version,
        wire::selfreg::SelfregVersion(10)
    );
}

#[test]
fn stale_write_completion_does_not_change_replacement_panel_or_page() {
    let mut state = adjudication();
    let mut page = page();
    state.select_outcome(false);
    let Effect::SendWrite { generation, .. } =
        state.begin_submit(&mut page, uuid(9), 100, PageConnection::Available)
    else {
        panic!("write");
    };
    state.close();
    state.panel = Panel::Loading;
    assert!(
        state
            .finish_write(&mut page, generation, Err(LoadDataError::InvalidData))
            .is_none()
    );
    assert!(matches!(state.panel, Panel::Loading));
    assert!(state.error.is_none());
    assert!(page.session.busy);
}

#[test]
fn refreshing_target_waits_for_the_current_page_before_marking_handled() {
    let mut state = adjudication();
    let mut page = page();
    state.set_text("Research".into());
    state.toggle_machine();
    let load = preview_load(&mut state, 100);
    let response = preview(current(&state));
    assert!(matches!(
        state.finish_preview(load, Ok(response)),
        Some(Effect::PreviewExpiry(_))
    ));
    page.data.chains.first_mut().expect("chain").pending.clear();
    page.data.snapshot.as_mut().expect("snapshot").version = wire::selfreg::SelfregVersion(9);
    assert!(matches!(state.refresh_target(&page), Effect::None));
    assert_eq!(
        current(&state).model.version(),
        wire::selfreg::SelfregVersion(9)
    );
    assert!(current(&state).model.preview().is_none());
    page.set_loaded_version(Some(wire::selfreg::SelfregVersion(9)));
    assert!(matches!(state.refresh_target(&page), Effect::CancelExpiry));
    assert!(matches!(state.panel, Panel::Handled));
}

#[test]
fn feedback_is_shown_once_and_copy_draft_is_cleared_on_close() {
    let mut state = adjudication();
    state.observe_toast_feedback(Some(wire::selfreg::ToastFeedback::Handled));
    assert_eq!(state.notice.take(), Some(Msg::AdjudicateHandled));
    state.observe_toast_feedback(Some(wire::selfreg::ToastFeedback::Handled));
    assert!(state.notice.is_none());
    state.observe_toast_feedback(Some(wire::selfreg::ToastFeedback::Expired));
    assert_eq!(state.notice, Some(Msg::AdjudicateExpired));
    let expected = format!("{}\nMy need\n", current(&state).report());
    assert_eq!(state.begin_copy("My need"), Some(expected.clone()));
    assert_eq!(state.copy_text.as_ref(), Some(&expected));
    state.copy_text = Some("Edited copy".into());
    state.close();
    assert!(state.copy_text.is_none());
    assert!(state.begin_copy("My need").is_none());
}

#[test]
fn preview_failure_restores_retry_and_submit_failure_invalidates_its_token() {
    let mut state = adjudication();
    let mut page = page();
    state.set_text("Research".into());
    state.toggle_machine();
    let load = preview_load(&mut state, 100);
    assert!(matches!(
        state.finish_preview(load, Err(LoadDataError::InvalidData)),
        Some(Effect::None)
    ));
    assert!(!current(&state).previewing);
    assert!(state.error.is_some());
    let load = preview_load(&mut state, 101);
    assert!(state.error.is_none());
    let response = preview(current(&state));
    assert!(matches!(
        state.finish_preview(load, Ok(response)),
        Some(Effect::PreviewExpiry(_))
    ));
    state.select_outcome(true);
    let Effect::SendWrite {
        generation,
        write: ReviewWrite::Allow(request),
    } = state.begin_submit(&mut page, uuid(9), 102, PageConnection::Available)
    else {
        panic!("allow effect");
    };
    assert!(request.preview_token.is_some());
    assert!(
        state
            .finish_write(&mut page, generation, Err(LoadDataError::InvalidData))
            .is_some()
    );
    assert!(current(&state).model.preview().is_none());
    assert!(!current(&state).can_allow(103));
}

#[test]
fn unavailable_connection_reports_an_error_and_allows_submission_retry() {
    for allow in [true, false] {
        let mut state = adjudication();
        let mut page = page();
        state.set_text("Research".into());
        state.select_outcome(allow);
        assert!(matches!(
            state.begin_submit(&mut page, uuid(9), 100, PageConnection::Unavailable),
            Effect::ReloadPage {
                cancel_expiry: false
            }
        ));
        assert_eq!(current(&state).model.submission, Submission::Editing);
        assert!(matches!(
            state.error,
            Some(LoadDataError::Request {
                source: crate::request::RequestCoreError::Disconnected
            })
        ));
        assert!(!page.session.busy);
        assert!(matches!(
            state.begin_submit(&mut page, uuid(9), 101, PageConnection::Available),
            Effect::SendWrite { .. }
        ));
        assert_eq!(current(&state).model.submission, Submission::Submitting);
        assert!(state.error.is_none());
        assert!(page.session.busy);
    }
}

#[test]
fn adjudication_debug_redacts_copy_text() {
    let mut state = Adjudication::default();
    assert!(format!("{state:?}").contains("copy_text: None"));
    state.copy_text = Some("private copied evidence and personal need".into());
    for debug in [format!("{state:?}"), format!("{state:#?}")] {
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains("private copied evidence"));
        assert!(!debug.contains("personal need"));
    }
}
