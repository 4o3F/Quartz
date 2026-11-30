use super::*;
use crate::app::preview::{FocusPreviewState as Focus, RulingPreviewState as Ruling};
use crate::app::shell::{
    adjudicate_panel::{self as ruling, evidence},
    selfreg::{self, ChainForm, Form, ReservationMode, TaskMode},
};
use crate::model::selfreg::{LadderEvidence, Submission};

impl AppShell {
    pub(super) fn configure_focus_preview(
        &mut self,
        state: PreviewState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = match state {
            PreviewState::Selfreg(state) => state,
            PreviewState::Ruling(_) => Focus::Normal,
            _ => return,
        };
        self.selfreg_view.preview = Some(focus);
        self.selfreg_view.display_at = 75_780_000;
        self.selfreg_view.preview_task_at = (focus == Focus::Cards).then_some(76_620_000);
        self.selfreg_view.loaded_version = Some(wire::SelfregVersion(1));
        self.selfreg_view.instance = Some(wire::InstanceId("preview".into()));
        if let Ok(chains) = fixture_focus_chains(
            self.formatter,
            self.selfreg_view.display_at,
            focus == Focus::Cards,
        ) {
            self.selfreg.chains = chains;
        }
        if let Some(snapshot) = &mut self.selfreg.snapshot {
            snapshot.focus = self.selfreg.chains.iter().map(|s| serde_json::from_value(serde_json::json!({"object":selfreg::object_id(s),"generation":s.generation,"node_number":s.node_number,"deadline":null,"pending_count":s.pending.len()}))).filter_map(Result::ok).collect();
        }
        match focus {
            Focus::Empty => self.selfreg.chains.clear(),
            Focus::Loading => {
                self.selfreg_view.loading = true;
                self.selfreg_view.loaded_version = None;
            }
            Focus::LoadFailed => self.selfreg_view.error = Some(LoadDataError::InvalidData),
            Focus::Conflict => self.selfreg.conflicted = true,
            Focus::Missing => {
                if let Some(s) = self.selfreg.chains.first_mut() {
                    s.history_complete = false;
                }
            }
            Focus::Start => {
                if let Some(id) = self
                    .selfreg
                    .chains
                    .get(2)
                    .map(|s| selfreg::object_id(s).clone())
                {
                    self.selfreg_view.start_flyout = Some(id.clone());
                    self.sync_selfreg_inputs(window, cx);
                    if let Some(input) = self.selfreg_view.goals.get(&id) {
                        input.update(cx, |input, cx| {
                            input.set_value(self.formatter.text(Msg::R6GoalFixture), window, cx);
                            input.focus(window, cx);
                        });
                    }
                }
            }
            Focus::ChainForm | Focus::ChainFormError | Focus::Leave => {
                if let Some(chain) = self.selfreg.chains.first()
                    && let wire::FocusDefinitionView::Chain { definition } = &chain.definition
                    && let (Ok(id), Ok(reservation_id)) = (
                        "00000000-0000-4000-8000-000000000090".parse(),
                        "00000000-0000-4000-8000-000000000091".parse(),
                    )
                {
                    let mut form = ChainForm::new(id, reservation_id);
                    form.name = definition.name.clone();
                    form.marker = definition.marker.clone();
                    form.duration = if focus == Focus::ChainFormError {
                        "45:75"
                    } else {
                        "45"
                    }
                    .into();
                    form.arities = if focus == Focus::ChainFormError {
                        "3,0"
                    } else {
                        "3,3"
                    }
                    .into();
                    form.unit_type = self.formatter.text(Msg::R6Assault);
                    form.reservation = ReservationMode::Single;
                    self.show_selfreg_form(Form::Chain(Box::new(form)), window, cx);
                    if focus == Focus::ChainFormError {
                        self.selfreg_view.validation = Some(Msg::SelfregFormDurationError);
                    }
                    if focus == Focus::Leave {
                        self.selfreg_view.form = None;
                        self.selfreg_view.leave = Some(crate::app::Page::SelfReg);
                        self.selfreg_view.dirty = true;
                    }
                }
            }
            _ => {}
        }
        if let PreviewState::Ruling(state) = state {
            self.configure_ruling_fixture(state, window, cx);
        }
    }
    fn configure_ruling_fixture(
        &mut self,
        state: Ruling,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chain) = self.selfreg.chains.first().cloned() else {
            return;
        };
        let Some(pending) = chain.pending.first().cloned() else {
            return;
        };
        let Ok(id) = "00000000-0000-4000-8000-000000000080".parse() else {
            return;
        };
        let mut ready = ruling::Ready::new(
            evidence::Loaded {
                state: chain,
                pending,
                version: wire::SelfregVersion(1),
                evidence: evidence::Evidence {
                    application: Some("Microsoft Edge".into()),
                    domain: Some("bilibili.com".into()),
                    duration_ms: 135_000,
                    source: evidence::Source::Monitor,
                    deleted: state == Ruling::EvDeleted,
                    incomplete: state == Ruling::EvPartial,
                    fields: LadderEvidence {
                        title: (state != Ruling::EvPartial)
                            .then(|| "【中字】Rust 异步运行时原理 - 哔哩哔哩".into()),
                        document: Some("https://www.bilibili.com/video/BV1rust".into()),
                        domain: Some("bilibili.com".into()),
                        application: Some("app:edge".into()),
                        category: CAT_ENTERTAIN_UUID.parse().ok(),
                    },
                },
            },
            id,
        );
        ready.outcome = match state {
            Ruling::Allow | Ruling::Preview | Ruling::Expired | Ruling::Brief => Some(true),
            Ruling::Fail | Ruling::Submitting => Some(false),
            _ => None,
        };
        ready.evidence_loading = state == Ruling::EvLoading;
        ready.new_text = self.formatter.text(Msg::R6PrecedentFixture);
        ready
            .model
            .write_new(ready.new_id.clone(), ready.new_text.clone());
        if matches!(state, Ruling::Preview | Ruling::Expired) {
            ready.machine = true;
            ready.continuous = "20".into();
            ready.model.set_machine_scope(wire::PrecedentScope::Title);
            ready.model.set_caps(Some(wire::PrecedentCaps {
                continuous_ms: std::num::NonZeroU64::new(1_200_000),
                cumulative_ms: None,
            }));
            if let Some(request) = ready.model.preview_request()
                && let Ok(response) = serde_json::from_value(
                    serde_json::json!({"token":"preview-focus","version":1,"generation":3,"text":ready.new_text,"scope":"title","days":30,"matched_duration_ms":12000000u64,"capped_duration_ms":2400000,"matched_tasks":14,"matched_segments":14,"missing_facts":0,"applications":["Microsoft Edge"],"domains":["bilibili.com"],"samples":[],"truncated":false}),
                )
            {
                ready.model.accept_preview(
                    request,
                    response,
                    selfreg::now() - if state == Ruling::Expired { 600_001 } else { 0 },
                );
            }
        }
        if state == Ruling::Submitting {
            ready.model.submission = Submission::Submitting;
        }
        self.adjudication.panel = match state {
            Ruling::Handled => ruling::Panel::Handled,
            Ruling::LoadFailed => ruling::Panel::Failed,
            _ => ruling::Panel::Ready(Box::new(ready)),
        };
        if state == Ruling::Failed {
            self.adjudication.error = Some(LoadDataError::InvalidData);
        }
        self.sync_adjudication(window, cx);
        if let ruling::Panel::Ready(ready) = &self.adjudication.panel {
            if let Some(input) = &self.adjudication.text {
                input.update(cx, |input, cx| {
                    input.set_value(ready.new_text.clone(), window, cx)
                });
            }
            if let Some(input) = &self.adjudication.continuous {
                input.update(cx, |input, cx| {
                    input.set_value(ready.continuous.clone(), window, cx)
                });
            }
        }
        if state == Ruling::Brief {
            self.preview_review_copy(window, cx);
            let text = self.formatter.text(Msg::R6BriefBody);
            self.adjudication.copy_text = Some(text.clone());
            if let Some(input) = &self.adjudication.copy {
                input.update(cx, |input, cx| {
                    let line = u32::try_from(text.bytes().filter(|byte| *byte == b'\n').count())
                        .unwrap_or(u32::MAX);
                    input.set_value(text, window, cx);
                    input.set_cursor_position(
                        gpui_kit::component::input::Position::new(line, 0),
                        window,
                        cx,
                    );
                });
            }
        }
    }
}
fn fixture_focus_chains(
    formatter: Formatter,
    at: i64,
    cards: bool,
) -> Result<Vec<wire::FocusObjectState>, serde_json::Error> {
    let mut chains = Vec::new();
    for (index, name, marker, node, generation, duration) in [
        (
            1,
            formatter.text(Msg::PreviewSelfregDeepWork),
            formatter.text(Msg::R6DeepRitual),
            12,
            3,
            "45",
        ),
        (
            2,
            formatter.text(Msg::PreviewSelfregRun),
            formatter.text(Msg::R6RunRitual),
            5,
            1,
            "",
        ),
        (
            3,
            formatter.text(Msg::R6Vocabulary),
            formatter.text(Msg::R6WordsRitual),
            31,
            1,
            "20",
        ),
    ] {
        let id = format!("00000000-0000-4000-8000-{index:012}");
        let mut form = ChainForm::new(
            serde_json::from_value(serde_json::json!(id))?,
            serde_json::from_value(serde_json::json!(format!(
                "00000000-0000-4000-8000-{:012}",
                index + 10
            )))?,
        );
        form.name = name;
        form.marker = marker;
        form.duration = duration.into();
        form.arities = if index == 1 { "3,3" } else { "" }.into();
        if index == 2 {
            form.task = TaskMode::Open;
            form.observability = wire::FocusObservability::OffComputer;
        }
        let definition = form.definition().map_err(|_| {
            <serde_json::Error as serde::de::Error>::custom("focus fixture definition")
        })?;
        let mut state: wire::FocusObjectState = serde_json::from_value(
            serde_json::json!({ "definition":{"kind":"chain","definition":definition},"generation":generation,"node_number":node,"phase":{"kind":"ready"},"archived":false,"pending":[],"precedents":[],"hierarchy":[],"history_complete":true }),
        )?;
        if index == 1 {
            state.hierarchy = serde_json::from_value(
                serde_json::json!([{"level":1,"group":4,"position":2,"arity":3,"requirements":[]}]),
            )?;
        }
        if index <= 2 {
            state.pending = serde_json::from_value(
                serde_json::json!([{"target":{"object":id,"generation":generation,"event_id":index},"evidence":{"kind":"none"},"at":at - if index == 1 { 60000 } else { 1380000 }}]),
            )?;
            state.precedents = serde_json::from_value(serde_json::json!([
                {"id":"00000000-0000-4000-8000-000000000071","text":formatter.text(Msg::R6MdnPrecedent),"machine_condition":null,"reuse_count":4,"generation":generation},
                {"id":"00000000-0000-4000-8000-000000000072","text":formatter.text(Msg::R6AdvisorPrecedent),"machine_condition":null,"reuse_count":1,"generation":generation}
            ]))?;
            if cards {
                state.pending.clear();
            }
            if index == 1 {
                let deadline = if cards { 78_000_000 } else { at + 1_380_000 };
                state.phase = serde_json::from_value(
                    serde_json::json!({"kind":"running","task":{"session_uuid":"00000000-0000-4000-8000-000000000050","started_at":deadline-2700000,"deadline":deadline,"goal":formatter.text(Msg::R6FocusGoal),"unit_type":formatter.text(Msg::R6Assault),"task":{"kind":"fixed","duration_ms":2700000}}}),
                )?;
            }
        }
        chains.push(state);
        if index <= 2 {
            form.reservation = if index == 1 {
                ReservationMode::Single
            } else {
                ReservationMode::Two
            };
            form.stage_one = if index == 1 { "15" } else { "5" }.into();
            form.stage_two = "5".into();
            if index == 2 {
                form.per_count = "5".into();
            }
            let reservation = form.reservation_definition().map_err(|_| {
                <serde_json::Error as serde::de::Error>::custom("reservation fixture")
            })?;
            let phase = if cards && index == 2 {
                serde_json::json!({"kind":"waiting","reservation":{"issued_by":"00000000-0000-4000-8000-000000000051","generation":1,"stage":0,"deadline":at+720000,"count":null}})
            } else {
                serde_json::json!({"kind":"ready"})
            };
            let state = serde_json::from_value(
                serde_json::json!({"definition":{"kind":"reservation","definition":reservation},"generation":1,"node_number":if index==1 {4} else {2},"phase":phase,"archived":false,"pending":[],"precedents":[],"hierarchy":[],"history_complete":true}),
            )?;
            // Reservation definitions are attached to their task cards, not rendered separately.
            chains.push(state);
        }
    }
    chains.sort_by_key(|s| match &s.definition {
        wire::FocusDefinitionView::Chain { definition } => definition.id.to_string(),
        wire::FocusDefinitionView::Reservation { .. } => "z".into(),
    });
    if cards && let Some(mut pending) = chains.get(1).cloned() {
        pending.pending = serde_json::from_value(
            serde_json::json!([{"target":{"object":selfreg::object_id(&pending),"generation":1,"event_id":2},"evidence":{"kind":"none"},"at":at-1380000}]),
        )?;
        chains.insert(3, pending);
    }
    Ok(chains)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_fixtures_keep_reservations_attached_and_pending_targets_valid() {
        for language in [
            quartz_i18n::Language::SimplifiedChinese,
            quartz_i18n::Language::English,
        ] {
            let chains = fixture_focus_chains(Formatter::new(language), 75_780_000, false)
                .expect("valid focus fixture");
            assert_eq!(chains.len(), 5);
            assert_eq!(chains.iter().map(|s| s.pending.len()).sum::<usize>(), 2);
            let names = chains
                .iter()
                .filter_map(|s| match &s.definition {
                    wire::FocusDefinitionView::Chain { definition } => {
                        Some((definition.name.as_str(), s.node_number))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(
                names.iter().map(|(_, node)| *node).collect::<Vec<_>>(),
                [12, 5, 31]
            );
            for state in &chains {
                for pending in &state.pending {
                    assert_eq!(&pending.target.object, selfreg::object_id(state));
                    assert_eq!(pending.target.generation, state.generation);
                }
                if let wire::FocusDefinitionView::Reservation { definition } = &state.definition {
                    assert!(
                        chains
                            .iter()
                            .any(|s| selfreg::object_id(s) == &definition.target_chain)
                    );
                }
            }
        }
    }
    #[test]
    fn cards_fixture_has_running_reserved_idle_and_pending_tasks() {
        let chains = fixture_focus_chains(
            Formatter::new(quartz_i18n::Language::English),
            75_780_000,
            true,
        )
        .expect("cards fixture");
        assert!(
            chains
                .iter()
                .any(|s| matches!(s.phase, wire::FocusPhase::Running { .. }))
        );
        assert!(
            chains
                .iter()
                .any(|s| matches!(s.phase, wire::FocusPhase::Waiting { .. }))
        );
        assert!(chains.iter().any(|s| matches!(
            s.definition,
            wire::FocusDefinitionView::Chain { .. }
        ) && matches!(s.phase, wire::FocusPhase::Ready)
            && s.pending.is_empty()));
        assert_eq!(chains.iter().map(|s| s.pending.len()).sum::<usize>(), 1);
    }
    #[test]
    fn all_focus_and_ruling_scenarios_parse() {
        for name in [
            "selfreg",
            "selfreg-start",
            "selfreg-chain-form",
            "selfreg-chain-form-error",
            "selfreg-leave",
            "selfreg-cards",
            "selfreg-loading",
            "selfreg-empty",
            "selfreg-load-failed",
            "selfreg-conflict",
            "selfreg-missing",
            "ruling-choose",
            "ruling-brief",
            "ruling-allow",
            "ruling-fail",
            "ruling-preview",
            "ruling-expired",
            "ruling-submitting",
            "ruling-failed",
            "ruling-ev-loading",
            "ruling-ev-partial",
            "ruling-ev-deleted",
            "ruling-handled",
            "ruling-load-failed",
        ] {
            assert!(
                matches!(
                    name.parse::<PreviewState>(),
                    Ok(PreviewState::Selfreg(_) | PreviewState::Ruling(_))
                ),
                "scenario {name}"
            );
        }
    }
}
