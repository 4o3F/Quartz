use crate::model::selfreg::policies::PolicyForm;
use crate::{
    app::{
        preview::{FocusPreviewState as Focus, RulingPreviewState as Ruling},
        shell::{pages::selfreg::view::Form, preview::*},
    },
    model::selfreg::{
        LadderEvidence, Submission, adjudication as ruling,
        adjudication::{Evidence, Loaded, Source},
        chains::{self, ChainForm, ReservationMode, TaskMode},
    },
};

impl SelfRegScreen {
    pub(in crate::app::shell) fn configure_focus_preview(
        &mut self,
        state: PreviewState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.context.read(cx).clone();

        let focus = match state {
            PreviewState::Selfreg(state) => state,
            PreviewState::Ruling(_) => Focus::Normal,
            _ => return,
        };
        self.selfreg_view.time_pattern = Some("%H:%M".into());
        self.selfreg.set_display_at(75_780_000);

        self.selfreg
            .set_loaded_version(Some(wire::selfreg::SelfregVersion(1)));
        self.selfreg
            .set_instance(Some(wire::InstanceId("preview".into())));
        if let Ok(chains) = fixture_focus_chains(
            shell.formatter,
            self.selfreg.display_at(),
            focus == Focus::Cards,
        ) {
            self.selfreg.set_chains(chains);
        }
        if focus == Focus::Cards {
            for state in self.selfreg.chains() {
                self.selfreg_view
                    .task_times
                    .insert(chains::object_id(state).clone(), 76_620_000);
            }
        }
        for (index, state) in self.selfreg.chains().iter().enumerate() {
            self.selfreg_view.pending_labels.insert(
                chains::object_id(state).clone(),
                shell.formatter.text(if index == 0 {
                    crate::format::preview::Msg::FocusMonitorActivity.into()
                } else {
                    crate::format::preview::Msg::FocusReportedActivity.into()
                }),
            );
        }
        self.selfreg_view.review_timeline =
            Some(crate::app::shell::pages::selfreg::view::ReviewTimeline {
                settlement: shell
                    .formatter
                    .text(crate::format::preview::Msg::SampleFocusReviewSettled.into()),
                entries: [
                    (
                        "19:12",
                        Msg::SelfregHistoryComplete,
                        crate::format::preview::Msg::SampleFocusReviewNode,
                        crate::format::preview::Msg::SampleFocusReviewTimer,
                    ),
                    (
                        "17:40",
                        Msg::SelfregHistoryJudgment,
                        crate::format::preview::Msg::SampleFocusReviewRuling,
                        crate::format::preview::Msg::SampleFocusReviewUser,
                    ),
                    (
                        "08:12",
                        Msg::SelfregHistoryRecord,
                        crate::format::preview::Msg::SampleFocusReviewProtocol,
                        crate::format::preview::Msg::SampleFocusPhoneSource,
                    ),
                ]
                .into_iter()
                .map(|(time, kind, text, source)| {
                    crate::app::shell::pages::selfreg::view::ReviewEntry {
                        time: time.into(),
                        kind,
                        text: shell.formatter.text(text.into()),
                        source: shell.formatter.text(source.into()),
                    }
                })
                .collect(),
            });
        let focus_summaries = self.selfreg.chains().iter().map(|s| serde_json::from_value(serde_json::json!({"object":chains::object_id(s),"generation":s.generation,"node_number":s.node_number,"deadline":null,"pending_count":s.pending.len()}))).filter_map(Result::ok).collect();
        if let Some(snapshot) = self.selfreg.snapshot_mut() {
            snapshot.focus = focus_summaries;
        }

        match focus {
            Focus::Empty => self.selfreg.set_chains(Vec::new()),
            Focus::Loading => {
                self.selfreg.set_page_loading(true);
                self.selfreg.set_loaded_version(None);
            }
            Focus::LoadFailed => self
                .selfreg
                .set_page_error(Some(LoadDataError::InvalidData)),
            Focus::Conflict => self.selfreg.set_conflicted(true),
            Focus::Missing => {
                if let Some(s) = self.selfreg.chains_mut().first_mut() {
                    s.history_complete = false;
                }
            }
            Focus::Start => {
                if let Some(id) = self
                    .selfreg
                    .chains()
                    .get(2)
                    .map(|s| chains::object_id(s).clone())
                {
                    self.selfreg_view.start_flyout = Some(id.clone());
                    self.sync_selfreg_inputs(window, cx);
                    if let Some(input) = self.selfreg_view.goals.get(&id) {
                        input.update(cx, |input, cx| {
                            input.set_value(
                                shell.formatter.text(
                                    crate::format::preview::Msg::SampleAdjudicateReviewGoal.into(),
                                ),
                                window,
                                cx,
                            );
                            input.focus(window, cx);
                        });
                    }
                }
            }
            Focus::ChainForm | Focus::ChainFormError | Focus::Leave => {
                if let Some(chain) = self.selfreg.chains().first()
                    && let wire::selfreg::FocusDefinitionView::Chain { definition } =
                        &chain.definition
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
                    form.unit_type = shell
                        .formatter
                        .text(crate::format::preview::Msg::SampleFocusAssaultTask.into());
                    form.reservation = ReservationMode::Single;
                    self.show_selfreg_form(Form::Chain(Box::new(form)), window, cx);
                    if focus == Focus::ChainFormError {
                        self.selfreg
                            .set_validation(Some(Msg::SelfregFormDurationError));
                    }
                    if focus == Focus::Leave {
                        self.selfreg_view.form = None;
                        self.set_panel(None, cx);
                        self.selfreg_view.leave = Some(crate::app::Page::SelfReg);
                        self.selfreg_view.dirty = true;
                    }
                }
            }
            _ => {}
        }
        if !matches!(focus, Focus::Cards | Focus::Loading | Focus::Empty) {
            self.selfreg.refresh_pending_notice();
        }
        if let PreviewState::Ruling(state) = state {
            self.configure_ruling_fixture(state, window, cx);
        }
    }
    pub(in crate::app::shell) fn configure_ruling_fixture(
        &mut self,
        state: Ruling,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.context.read(cx).clone();

        let Some(chain) = self.selfreg.chains().first().cloned() else {
            return;
        };
        let Some(pending) = chain.pending.first().cloned() else {
            return;
        };
        let Ok(id) = "00000000-0000-4000-8000-000000000080".parse() else {
            return;
        };
        self.categories.update(cx, |store, cx| {
            store.load_preview(fixture_categories_response(), cx);
        });
        let mut ready = ruling::Ready::new(
            Loaded {
                state: chain,
                pending,
                version: wire::selfreg::SelfregVersion(1),
                evidence: Evidence {
                    application: Some("Microsoft Edge".into()),
                    domain: Some("bilibili.com".into()),
                    duration_ms: 135_000,
                    source: Source::Monitor,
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
        ready.summary = Some(wire::selfreg::FocusEventSummary {
            task_elapsed_minute: Some(31),
            trigger: Some(wire::selfreg::FocusEventTrigger::Domain {
                host: "bilibili.com".into(),
            }),
            observed_ms: Some(135_000),
            grace_ms: Some(15_000),
        });
        ready.outcome = match state {
            Ruling::Allow | Ruling::Preview | Ruling::Expired | Ruling::Brief => Some(true),
            Ruling::Fail | Ruling::Submitting => Some(false),
            _ => None,
        };
        ready.evidence_loading = state == Ruling::EvLoading;
        ready.new_text = shell
            .formatter
            .text(crate::format::preview::Msg::SampleAdjudicateTalkPrecedent.into());
        ready
            .model
            .write_new(ready.new_id.clone(), ready.new_text.clone());
        if matches!(state, Ruling::Preview | Ruling::Expired) {
            ready.activity_rows = shell
                .formatter
                .text(crate::format::preview::Msg::SampleAdjudicateActivityList.into())
                .lines()
                .map(|row| {
                    let mut parts = row.split(" · ");
                    ruling::ActivityRow {
                        date: parts.next().unwrap_or_default().into(),
                        title: parts.next().unwrap_or_default().into(),
                        duration: parts.next().unwrap_or_default().into(),
                    }
                })
                .collect();
            ready.activity_summary = Some(
                shell
                    .formatter
                    .text(crate::format::preview::Msg::SampleAdjudicateOtherApplications.into()),
            );
            ready.machine = true;
            ready.continuous = "20".into();
            ready
                .model
                .set_machine_scope(wire::selfreg::PrecedentScope::Title);
            ready.model.set_caps(Some(wire::selfreg::PrecedentCaps {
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
                    crate::app::shell::pages::selfreg::view::now()
                        - if state == Ruling::Expired { 600_001 } else { 0 },
                );
            }
        }
        if state == Ruling::Submitting {
            ready.model.submission = Submission::Submitting;
        }
        self.set_panel(
            Some(crate::app::shell::side_panel::SidePanel::Adjudication),
            cx,
        );
        self.adjudication.state.panel = match state {
            Ruling::Handled => ruling::Panel::Handled,
            Ruling::LoadFailed => ruling::Panel::Failed,
            _ => ruling::Panel::Ready(Box::new(ready)),
        };
        if state == Ruling::Failed {
            self.adjudication.state.error = Some(LoadDataError::InvalidData);
        }
        self.sync_adjudication(window, cx);
        if let ruling::Panel::Ready(ready) = &self.adjudication.state.panel {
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
            let text = shell
                .formatter
                .text(crate::format::preview::Msg::SampleAdjudicateBriefBody.into());
            self.adjudication.state.copy_text = Some(text.clone());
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
pub(in crate::app::shell) fn fixture_focus_chains(
    formatter: Formatter,
    at: i64,
    cards: bool,
) -> Result<Vec<wire::selfreg::FocusObjectState>, serde_json::Error> {
    let mut chains = Vec::new();
    for (index, name, marker, node, generation, duration) in [
        (
            1,
            formatter.text(Msg::SampleFocusDeepWork),
            formatter.text(crate::format::preview::Msg::SampleFocusDeepWorkRitual.into()),
            12,
            3,
            "45",
        ),
        (
            2,
            formatter.text(crate::format::preview::Msg::SampleFocusRunning.into()),
            formatter.text(crate::format::preview::Msg::SampleFocusRunningRitual.into()),
            5,
            1,
            "",
        ),
        (
            3,
            formatter.text(crate::format::preview::Msg::SampleFocusVocabulary.into()),
            formatter.text(crate::format::preview::Msg::SampleFocusVocabularyRitual.into()),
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
            form.observability = wire::selfreg::FocusObservability::OffComputer;
        }
        let definition = form.definition().map_err(|_| {
            <serde_json::Error as serde::de::Error>::custom("focus fixture definition")
        })?;
        let mut state: wire::selfreg::FocusObjectState = serde_json::from_value(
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
                {"id":"00000000-0000-4000-8000-000000000071","text":formatter.text(crate::format::preview::Msg::SampleFocusDocumentationPrecedent.into()),"machine_condition":null,"reuse_count":4,"generation":generation},
                {"id":"00000000-0000-4000-8000-000000000072","text":formatter.text(crate::format::preview::Msg::SampleFocusAdvisorPrecedent.into()),"machine_condition":null,"reuse_count":1,"generation":generation}
            ]))?;
            if cards {
                state.pending.clear();
            }
            if index == 1 {
                let deadline = if cards { 78_000_000 } else { at + 1_380_000 };
                state.phase = serde_json::from_value(
                    serde_json::json!({"kind":"running","task":{"session_uuid":"00000000-0000-4000-8000-000000000050","started_at":deadline-2700000,"deadline":deadline,"goal":formatter.text(crate::format::preview::Msg::SampleFocusTimelineGoal.into()),"unit_type":formatter.text(crate::format::preview::Msg::SampleFocusAssaultTask.into()),"task":{"kind":"fixed","duration_ms":2700000}}}),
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
        wire::selfreg::FocusDefinitionView::Chain { definition } => definition.id.to_string(),
        wire::selfreg::FocusDefinitionView::Reservation { .. } => "z".into(),
    });
    if cards && let Some(mut pending) = chains.get(1).cloned() {
        pending.pending = serde_json::from_value(
            serde_json::json!([{"target":{"object":chains::object_id(&pending),"generation":1,"event_id":2},"evidence":{"kind":"none"},"at":at-1380000}]),
        )?;
        chains.insert(3, pending);
    }
    Ok(chains)
}

impl SelfRegScreen {
    pub(in crate::app::shell) fn configure_policy_preview(
        &mut self,
        state: PreviewState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.context.read(cx).clone();

        use crate::app::{
            preview::PolicyPreviewState as Policy,
            shell::pages::selfreg::view::{Evaluation, PolicyPanel, Tab},
        };
        let PreviewState::Policy(state) = state else {
            return;
        };
        self.selfreg_view.tab = Tab::Policies;
        self.selfreg_view.time_pattern = Some("%H:%M".into());
        self.tree
            .set_suggestion_caption(Some(crate::format::preview::Msg::PolicyEvidence.into()));
        self.selfreg
            .set_loaded_version(Some(wire::selfreg::SelfregVersion(1)));
        self.selfreg
            .set_instance(Some(wire::InstanceId("preview".into())));
        self.selfreg.set_chains(Vec::new());
        let Ok(today) = serde_json::from_value::<wire::selfreg::SelfregLogicalDayView>(
            serde_json::json!({"date":"2026-11-16","start_utc_ms":86400000,"end_utc_ms":172800000}),
        ) else {
            return;
        };
        let Ok(yesterday) = serde_json::from_value::<wire::selfreg::SelfregLogicalDayView>(
            serde_json::json!({"date":"2026-11-15","start_utc_ms":0,"end_utc_ms":86400000}),
        ) else {
            return;
        };
        if let Some(snapshot) = self.selfreg.snapshot_mut() {
            snapshot.logical_day = today.clone();
        }
        self.selfreg
            .policies_mut()
            .set_review_day(Some(if state == Policy::SettleEarly {
                today.clone()
            } else {
                yesterday.clone()
            }));
        let Ok(mut policies) = fixture_policy_states(shell.formatter) else {
            return;
        };
        if matches!(state, Policy::Strengthen | Policy::Frozen)
            && let Some(p) = policies.first_mut()
        {
            p.definition.strengthenable = Some(
                if shell.formatter.text(Msg::PolicyStrengthenEnabled) == "可强化" {
                    "每级提前 15 分钟"
                } else {
                    "15 minutes earlier per level"
                }
                .into(),
            );
            p.strength = 2;
            p.latest_satisfied = true;
            if state == Policy::Frozen {
                p.frozen_ranges.push(wire::selfreg::PolicyFrozenRange {
                    generation: p.generation,
                    from: "2026-11-16".into(),
                    until: "2026-11-20".into(),
                    reason: "Travel".into(),
                    ended_early: false,
                });
            }
        }
        if matches!(
            state,
            Policy::Group | Policy::GroupOver | Policy::GroupCreate
        ) {
            let Ok(group_policies) = fixture_group_policies(shell.formatter, state) else {
                return;
            };
            policies = group_policies;
            if let Some(group) = policies.first() {
                self.selfreg
                    .policies_mut()
                    .toggle_group_expanded(&group.definition.id.clone());
            }
        }
        self.selfreg
            .policies_mut()
            .set_version(wire::selfreg::SelfregVersion(1));
        self.selfreg.policies_mut().set_lit_today(!matches!(
            state,
            Policy::NotLit | Policy::Empty | Policy::GroupCreate
        ));
        self.selfreg.policies_mut().set_library(policies.clone());
        if let Some(policy) = self.selfreg.policies_mut().preview_library_mut().last_mut() {
            policy.definition.evaluation = wire::selfreg::PolicyEvaluationModeView::Manual;
        }
        if !matches!(state, Policy::Empty | Policy::GroupCreate) {
            self.selfreg.policies_mut().set_rows(
                policies
                    .iter()
                    .filter(|policy| policy.lit)
                    .take(3)
                    .enumerate()
                    .map(|(index, p)| wire::selfreg::PolicyTreeRow {
                        policy: p.clone(),
                        depth: u32::try_from(index).unwrap_or(0),
                    })
                    .collect(),
            );
        }
        self.selfreg
            .policies_mut()
            .set_parent(policies.first().map(|p| p.definition.id.clone()));
        let selected = self.selfreg.policies().parent().clone();
        self.selfreg.policies_mut().set_tree_selected(selected);
        let suggestions: Vec<wire::selfreg::PolicySuggestion> = policies.iter().skip(2).filter_map(|p| serde_json::from_value(serde_json::json!({"policy":p.definition.id,"configuration_version":1,"check":null,"logical_day":today,"result":if p.internalized_days==7 {"satisfied"} else {"unknown"},"evidence":{"first_fact":null,"last_fact":null,"duration_ms":0,"active_time":null},"unknown":if p.internalized_days==3 {vec!["missing"]} else {vec![]}})).ok()).collect();
        self.selfreg.policies_mut().set_suggestions(suggestions);
        self.selfreg
            .set_review(Some(wire::selfreg::PolicyReviewResponse {
                logical_day: yesterday,
                policies: policies
                    .iter()
                    .enumerate()
                    .map(|(index, p)| wire::selfreg::PolicyReviewEntry {
                        strength_reset: false,
                        policy: p.clone(),
                        result: if index == 1 {
                            wire::selfreg::PolicyCheckResult::Satisfied
                        } else {
                            wire::selfreg::PolicyCheckResult::Unknown
                        },
                        suggestions: vec![],
                    })
                    .collect(),
                version: wire::selfreg::SelfregVersion(1),
                history_complete: true,
            }));
        match state {
            Policy::Settle | Policy::SettleEarly => {
                if let Some(p) = policies.first() {
                    self.show_policy_settlement(p.definition.id.clone(), cx);
                }
                for p in policies.iter().skip(1) {
                    self.selfreg.policies_mut().select_result(
                        p.definition.id.clone(),
                        if p.internalized_days == 3 {
                            wire::selfreg::PolicyCheckResult::Unknown
                        } else {
                            wire::selfreg::PolicyCheckResult::Satisfied
                        },
                    );
                }
            }
            Policy::GroupCreate => {
                self.selfreg.policies_mut().set_parent(None);
                self.open_policy_group(window, cx);
                self.selfreg.policies_mut().set_group_name(
                    shell
                        .formatter
                        .text(crate::format::preview::Msg::SamplePolicyGroupEveningRoutine.into()),
                );
                self.selfreg.policies_mut().set_group_members(
                    policies
                        .iter()
                        .take(3)
                        .map(|p| p.definition.id.clone())
                        .collect(),
                );
                self.selfreg.policies_mut().set_group_tolerance(1);
                if let Some(input) = self.tree.group_name_input().clone() {
                    input.update(cx, |input, cx| {
                        input.set_value(self.selfreg.policies().group_name().to_owned(), window, cx)
                    });
                }
            }
            Policy::GroupOver => {
                if let Some(p) = policies.first() {
                    self.selfreg
                        .policies_mut()
                        .set_panel(Some(PolicyPanel::Extinguish(p.definition.id.clone())));
                    self.selfreg.policies_mut().accept_preview(
                        p.definition.id.clone(),
                        wire::selfreg::PolicyPreviewExtinguishResponse {
                            token: wire::selfreg::SelfregPreviewToken("preview".into()),
                            policies: policies
                                .iter()
                                .take(3)
                                .map(|p| p.definition.id.clone())
                                .collect(),
                            version: wire::selfreg::SelfregVersion(1),
                        },
                        crate::app::shell::pages::selfreg::view::now(),
                    );
                }
            }
            Policy::Extinguish | Policy::ExtinguishExpired => {
                if let Some(p) = policies.get(1) {
                    self.selfreg
                        .policies_mut()
                        .set_panel(Some(PolicyPanel::Extinguish(p.definition.id.clone())));
                    self.selfreg.policies_mut().accept_preview(
                        p.definition.id.clone(),
                        wire::selfreg::PolicyPreviewExtinguishResponse {
                            token: wire::selfreg::SelfregPreviewToken("preview".into()),
                            policies: policies
                                .iter()
                                .skip(1)
                                .take(2)
                                .map(|p| p.definition.id.clone())
                                .collect(),
                            version: wire::selfreg::SelfregVersion(1),
                        },
                        crate::app::shell::pages::selfreg::view::now()
                            - if state == Policy::ExtinguishExpired {
                                600_000
                            } else {
                                0
                            },
                    );
                }
            }
            Policy::Form => {
                if let Some(p) = policies.get(2) {
                    let mut form = PolicyForm::new(p.definition.id.clone());
                    form.name = shell
                        .formatter
                        .text(crate::format::preview::Msg::SamplePolicyWorkVideoRestriction.into());
                    form.description = shell.formatter.text(
                        crate::format::preview::Msg::SamplePolicyWorkVideoRestrictionDescription
                            .into(),
                    );
                    form.evaluation = Evaluation::Suggestion;
                    form.rule_name = "user.study-sites/study-video-portals".into();
                    form.rule_version = "3".into();
                    self.selfreg.policies_mut().set_rule_choices(vec![(
                        "Study video portals · Study sites v3".into(),
                        form.rule_name.clone(),
                        3,
                    )]);
                    self.show_selfreg_form(Form::Policy(form), window, cx);
                }
            }
            _ => {}
        }
    }
}

pub(in crate::app::shell) fn fixture_policy_states(
    formatter: Formatter,
) -> Result<Vec<wire::selfreg::PolicyState>, serde_json::Error> {
    let fixtures = [
        (
            crate::format::preview::Msg::SamplePolicyBedtime.into(),
            crate::format::preview::Msg::SamplePolicyBedtimeDescription.into(),
            "passive",
            41,
        ),
        (
            crate::format::preview::Msg::SamplePolicyShower.into(),
            crate::format::preview::Msg::SamplePolicyShower.into(),
            "semi_passive",
            12,
        ),
        (
            crate::format::preview::Msg::SamplePolicyWorkVideoRestriction.into(),
            crate::format::preview::Msg::SamplePolicyWorkVideoRestrictionDescription.into(),
            "passive",
            7,
        ),
        (
            crate::format::preview::Msg::SamplePolicyDailyReading.into(),
            crate::format::preview::Msg::SamplePolicyDailyReading.into(),
            "active",
            3,
        ),
    ];
    let mut policies = Vec::new();
    for (index, (name, description, kind, days)) in fixtures.into_iter().enumerate() {
        let id = format!("00000000-0000-4000-8000-{:012}", index + 101);
        let evaluation = if index >= 2 {
            serde_json::json!({"kind":"automatic_suggestion","check":{"full_name":"user.study-sites/study-video-portals","version":3}})
        } else {
            serde_json::json!({"kind":"manual"})
        };
        let policy = serde_json::from_value::<wire::selfreg::PolicyState>(
            serde_json::json!({"definition":{"version":1,"id":id,"name":formatter.text(name),"description":formatter.text(description),"kind":kind,"evaluation":evaluation},"configuration_version":1,"generation":1,"parent":if index > 0 && index < 3 { Some(format!("00000000-0000-4000-8000-{:012}",index+100)) } else {None},"lit":index<3,"archived":false,"internalized_days":days}),
        );
        let policy = policy?;
        policies.push(policy);
    }
    Ok(policies)
}

pub(in crate::app::shell) fn fixture_group_policies(
    formatter: Formatter,
    state: crate::app::preview::PolicyPreviewState,
) -> Result<Vec<wire::selfreg::PolicyState>, serde_json::Error> {
    use crate::app::preview::PolicyPreviewState as Policy;
    let mut policies = fixture_policy_states(formatter)?;
    let mut members: Vec<_> = policies.drain(..3).collect();
    for (index, (member, name)) in members
        .iter_mut()
        .zip([
            crate::format::preview::Msg::SamplePolicyGroupBedtime.into(),
            crate::format::preview::Msg::SamplePolicyGroupShower.into(),
            crate::format::preview::Msg::SamplePolicyGroupPhoneRestriction.into(),
        ])
        .enumerate()
    {
        member.definition.name = formatter.text(name);
        member.definition.description.clear();
        member.definition.evaluation = wire::selfreg::PolicyEvaluationModeView::Manual;
        member.parent = None;
        member.lit = state != Policy::GroupCreate;
        member.failed = state != Policy::GroupCreate
            && (index == 1 || state == Policy::GroupOver && index == 0);
        member.latest_satisfied = index == 0 && !member.failed;
    }
    if state == Policy::GroupCreate {
        members.extend(policies);
        return Ok(members);
    }
    let mut group: wire::selfreg::PolicyState = serde_json::from_value(serde_json::json!({
        "definition": { "version":1, "id":"00000000-0000-4000-8000-000000000105", "name":formatter.text(crate::format::preview::Msg::SamplePolicyGroupEveningRoutine.into()), "description":"", "kind":"active", "evaluation":{"kind":"manual"}},
        "configuration_version":1, "generation":1, "parent":null, "lit":true, "archived":false, "internalized_days":41
    }))?;
    for member in &mut members {
        member.member_of = Some(group.definition.id.clone());
    }
    if let Some(child) = policies.first_mut() {
        child.parent = Some(group.definition.id.clone());
        child.lit = true;
    }
    group.group = Some(wire::selfreg::PolicyGroupView {
        tolerance: 1,
        members,
    });
    if let Some(child) = policies.first() {
        let mut library = child.clone();
        library.definition.id =
            serde_json::from_value(serde_json::json!("00000000-0000-4000-8000-000000000106"))?;
        library.definition.name =
            formatter.text(crate::format::preview::Msg::SamplePolicyWorkVideoRestriction.into());
        library.definition.description = formatter
            .text(crate::format::preview::Msg::SamplePolicyWorkVideoRestrictionDescription.into());
        library.parent = None;
        library.lit = false;
        policies.push(library);
    }
    policies.insert(0, group);
    Ok(policies)
}

impl SelfRegScreen {
    pub(in crate::app::shell) fn prepare_preview(
        &mut self,
        state: PreviewState,
        window: &mut Window,
        preview_scroll: Option<gpui_kit::ScrollHandle>,
        cx: &mut Context<Self>,
    ) {
        self.preview_scroll = preview_scroll;

        self.selfreg.set_pending_notice(None);
        self.selfreg_view.time_pattern = None;
        self.selfreg_view.time_labels.clear();
        self.selfreg_view.task_times.clear();
        self.selfreg_view.pending_labels.clear();
        self.selfreg_view.review_timeline = None;
        self.tree.set_policy_cards(BTreeMap::new());
        self.tree.set_suggestion_caption(None);
        self.configure_focus_preview(state, window, cx);
        self.configure_policy_preview(state, window, cx);
        if matches!(state, PreviewState::Policy(_)) {
            let today = self
                .selfreg
                .snapshot()
                .as_ref()
                .map(|snapshot| snapshot.logical_day.date);
            let last = self
                .selfreg
                .policies()
                .rows()
                .last()
                .map(|row| row.policy.definition.id.clone());
            for policy in self
                .selfreg
                .policies()
                .rows()
                .iter()
                .map(|row| &row.policy)
                .chain(self.selfreg.policies().library().iter())
            {
                let result = self
                    .selfreg
                    .review()
                    .as_ref()
                    .and_then(|review| {
                        review
                            .policies
                            .iter()
                            .find(|entry| entry.policy.definition.id == policy.definition.id)
                    })
                    .map(|entry| entry.result);
                let suggestion = self
                    .selfreg
                    .policies()
                    .suggestions()
                    .iter()
                    .any(|suggestion| suggestion.policy == policy.definition.id);
                self.tree.insert_card(
                    policy.definition.id.clone(),
                    crate::app::shell::pages::selfreg::view::PolicyCard {
                        activation_date: Some("2026-09-28".into()),
                        lit_on: (self.selfreg.policies().lit_today()
                            && last.as_ref() == Some(&policy.definition.id))
                        .then_some(today)
                        .flatten(),
                        recent_results: vec![0, 0, 0, 1, 0, 0, 0, 0, 2, 0, 0, 0, 0, 3],
                        today_result: if result == Some(wire::selfreg::PolicyCheckResult::Unknown)
                            && !suggestion
                        {
                            None
                        } else {
                            result
                        },
                    },
                );
            }
            let members = self
                .selfreg
                .policies()
                .rows()
                .iter()
                .filter_map(|row| row.policy.group.as_ref())
                .flat_map(|group| group.members.iter())
                .map(|member| wire::selfreg::PolicyReviewEntry {
                    policy: member.clone(),
                    result: if member.latest_satisfied {
                        wire::selfreg::PolicyCheckResult::Satisfied
                    } else {
                        wire::selfreg::PolicyCheckResult::Unknown
                    },
                    suggestions: Vec::new(),
                    strength_reset: false,
                })
                .collect::<Vec<_>>();
            if let Some(review) = self.selfreg.review_mut() {
                review.policies.extend(members);
            }
            if let Some(at) = self.selfreg.policies().preview_requested_at() {
                self.selfreg_view.time_labels.insert(at, "21:14".into());
            }
        }
        cx.notify();
    }
}

impl SelfRegScreen {
    pub(in crate::app::shell) fn preview_snapshot(&mut self, cx: &mut Context<Self>) {
        self.selfreg.set_snapshot(fixture_selfreg_snapshot().ok());
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    pub(in crate::app::shell) fn group_fixtures_separate_members_tree_children_and_available_creation_members()
     {
        use crate::app::preview::PolicyPreviewState as Policy;
        for language in [
            quartz_i18n::Language::SimplifiedChinese,
            quartz_i18n::Language::English,
        ] {
            let formatter = Formatter::new(language);
            for state in [Policy::Group, Policy::GroupOver] {
                let policies = fixture_group_policies(formatter, state).expect("group fixtures");
                let group = policies.first().expect("group root");
                assert_eq!(
                    group.definition.name,
                    formatter
                        .text(crate::format::preview::Msg::SamplePolicyGroupEveningRoutine.into())
                );
                assert!(group.definition.description.is_empty());
                let members = &group.group.as_ref().expect("group members").members;
                assert_eq!(members.len(), 3);
                assert_eq!(
                    members.iter().filter(|m| m.failed).count(),
                    if state == Policy::Group { 1 } else { 2 }
                );
                assert!(
                    members
                        .iter()
                        .all(|m| m.member_of.as_ref() == Some(&group.definition.id))
                );
                assert_eq!(policies.iter().filter(|p| p.lit).count(), 2);
                assert_eq!(policies.iter().filter(|p| !p.lit).count(), 1);
            }
            let policies =
                fixture_group_policies(formatter, Policy::GroupCreate).expect("creation members");
            assert!(
                policies
                    .iter()
                    .take(3)
                    .all(|m| !m.lit && m.member_of.is_none() && m.group.is_none())
            );
        }
    }
    #[test]
    pub(in crate::app::shell) fn policy_fixtures_preserve_tree_library_counts_and_rule_versions() {
        for language in [
            quartz_i18n::Language::SimplifiedChinese,
            quartz_i18n::Language::English,
        ] {
            let policies =
                fixture_policy_states(Formatter::new(language)).expect("valid policy fixtures");
            let [root, shower, video, reading] = policies.as_slice() else {
                panic!("four policy fixtures");
            };
            assert_eq!(
                policies
                    .iter()
                    .map(|p| p.internalized_days)
                    .collect::<Vec<_>>(),
                [41, 12, 7, 3]
            );
            assert_eq!(policies.iter().filter(|p| p.lit).count(), 3);
            assert_eq!(shower.parent.as_ref(), Some(&root.definition.id));
            assert_eq!(video.parent.as_ref(), Some(&shower.definition.id));
            assert!(!reading.lit);
            let wire::selfreg::PolicyEvaluationModeView::AutomaticSuggestion { check } =
                &video.definition.evaluation
            else {
                panic!("automatic suggestion fixture");
            };
            assert_eq!(check.full_name, "user.study-sites/study-video-portals");
            assert_eq!(check.version.get(), 3);
        }
    }
    #[test]
    pub(in crate::app::shell) fn policy_scenarios_parse_into_distinct_fixture_states() {
        use crate::app::preview::PolicyPreviewState as Policy;
        let cases = [
            ("policy", Policy::Normal),
            ("policy-not-lit", Policy::NotLit),
            ("policy-settle", Policy::Settle),
            ("policy-settle-early", Policy::SettleEarly),
            ("policy-extinguish", Policy::Extinguish),
            ("policy-extinguish-expired", Policy::ExtinguishExpired),
            ("policy-form", Policy::Form),
            ("policy-empty", Policy::Empty),
        ];
        for (name, state) in cases {
            let parsed = name.parse::<PreviewState>().expect("policy scenario");
            assert_eq!(parsed, PreviewState::Policy(state));
        }
    }
    #[test]
    pub(in crate::app::shell) fn focus_fixtures_keep_reservations_attached_and_pending_targets_valid()
     {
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
                    wire::selfreg::FocusDefinitionView::Chain { definition } => {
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
                    assert_eq!(&pending.target.object, chains::object_id(state));
                    assert_eq!(pending.target.generation, state.generation);
                }
                if let wire::selfreg::FocusDefinitionView::Reservation { definition } =
                    &state.definition
                {
                    assert!(
                        chains
                            .iter()
                            .any(|s| chains::object_id(s) == &definition.target_chain)
                    );
                }
            }
        }
    }
    #[test]
    pub(in crate::app::shell) fn cards_fixture_has_running_reserved_idle_and_pending_tasks() {
        let chains = fixture_focus_chains(
            Formatter::new(quartz_i18n::Language::English),
            75_780_000,
            true,
        )
        .expect("cards fixture");
        assert!(
            chains
                .iter()
                .any(|s| matches!(s.phase, wire::selfreg::FocusPhase::Running { .. }))
        );
        assert!(
            chains
                .iter()
                .any(|s| matches!(s.phase, wire::selfreg::FocusPhase::Waiting { .. }))
        );
        assert!(chains.iter().any(|s| matches!(
            s.definition,
            wire::selfreg::FocusDefinitionView::Chain { .. }
        ) && matches!(s.phase, wire::selfreg::FocusPhase::Ready)
            && s.pending.is_empty()));
        assert_eq!(chains.iter().map(|s| s.pending.len()).sum::<usize>(), 1);
    }
    #[test]
    pub(in crate::app::shell) fn all_focus_and_ruling_scenarios_parse() {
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
