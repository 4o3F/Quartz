use super::{
    AppShell,
    selfreg::{self, Evaluation, Field, Form, PolicyForm, PolicyPanel, Write},
};
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{ButtonContent, RampExt as _, Segment, Widgets},
    },
    format::{Arg, Msg},
    model::FlatTreeRow,
};
use gpui_kit::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use quartz_protocol as wire;

#[derive(Debug, Clone, Copy)]
enum TreeAction {
    Settle,
    Extinguish,
    Edit,
    Parent,
}
impl TreeAction {
    fn element_id(self) -> &'static str {
        match self {
            Self::Settle => "policy-settle",
            Self::Extinguish => "policy-extinguish",
            Self::Edit => "policy-edit",
            Self::Parent => "policy-parent",
        }
    }
}
impl AppShell {
    pub(super) fn edit_policy(
        &mut self,
        object: Option<&wire::ProtocolObjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selfreg_visible() || self.selfreg_view.busy {
            return;
        }
        let form = if let Some(object) = object {
            let Some(policy) = self
                .selfreg_view
                .policies
                .library
                .iter()
                .chain(self.selfreg_view.policies.rows.iter().map(|r| &r.policy))
                .find(|p| &p.definition.id == object)
            else {
                return;
            };
            let Ok(definition) = selfreg::decode(&policy.definition) else {
                return;
            };
            PolicyForm::edit(definition)
        } else {
            let Some(id) = selfreg::object_uuid() else {
                return;
            };
            PolicyForm::new(id)
        };
        self.show_selfreg_form(Form::Policy(form), window, cx);
    }
    fn save_policy_form(&mut self, cx: &mut Context<Self>) {
        let Some(Form::Policy(form)) = &self.selfreg_view.form else {
            return;
        };
        let Some(request_uuid) = selfreg::request_uuid() else {
            return;
        };
        let Some(expected_version) = self.selfreg.snapshot.as_ref().map(|s| s.version) else {
            return;
        };
        match form.definition() {
            Ok(definition) => self.run_selfreg_write(
                if form.existing {
                    Write::PolicyUpdate(wire::PolicyUpdateRequest {
                        request_uuid,
                        expected_version,
                        definition,
                    })
                } else {
                    Write::PolicyCreate(wire::PolicyCreateRequest {
                        request_uuid,
                        expected_version: wire::SELFREG_CREATE_VERSION,
                        definition,
                    })
                },
                cx,
            ),
            Err(message) => {
                self.selfreg_view.validation = Some(message);
                cx.notify();
            }
        }
    }
    fn preview_extinguish(&mut self, object: wire::ProtocolObjectId, cx: &mut Context<Self>) {
        if !self.selfreg_write_ready() {
            return;
        }
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        let version = self.selfreg_view.policies.version;
        let instance = self.selfreg_view.instance.clone();
        self.close_policy_panel();
        self.selfreg_view.panel = Some(PolicyPanel::Extinguish(object.clone()));
        self.selfreg_view.busy = true;
        self.selfreg_view.error = None;
        let requested_at = selfreg::now();
        self.selfreg_view.policy_preview = Some(cx.spawn(async move |this, cx| {
            let result = link
                .policy_preview_extinguish(wire::PolicyPreviewExtinguishRequest {
                    object: object.clone(),
                    expected_version: version,
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.selfreg_view.instance != instance
                    || !matches!(&this.selfreg_view.panel,
                        Some(PolicyPanel::Extinguish(current)) if current == &object)
                {
                    return;
                }
                this.selfreg_view.policy_preview = None;
                this.selfreg_view.busy = false;
                if !this.selfreg_visible() {
                    return;
                }
                match result {
                    Ok(response) => {
                        if this
                            .selfreg
                            .snapshot
                            .as_ref()
                            .is_some_and(|s| s.version != response.version)
                            || !this.selfreg_view.policies.accept_preview(
                                object,
                                response,
                                requested_at,
                            )
                        {
                            this.selfreg_view.error = Some(crate::link::LoadDataError::Stale);
                        } else {
                            let delay =
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(
                                        u64::try_from(
                                            requested_at
                                                .saturating_add(600_000)
                                                .saturating_sub(selfreg::now())
                                                .max(0),
                                        )
                                        .unwrap_or(0),
                                    ));
                            this.selfreg_view.policy_expiry =
                                Some(cx.spawn(async move |this, cx| {
                                    delay.await;
                                    let _ = this.update(cx, |_, cx| cx.notify());
                                }));
                        }
                    }
                    Err(error) => this.selfreg_view.error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn evaluate_policies(&mut self, cx: &mut Context<Self>) {
        if self.selfreg_view.busy || !self.selfreg_visible() {
            return;
        }
        let Some(day) = self.selfreg_view.review_day.as_ref().map(selfreg::day) else {
            return;
        };
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        self.selfreg_view.busy = true;
        cx.spawn(async move |this, cx| {
            let result = async {
                let mut response = link
                    .policy_evaluate(wire::PolicyEvaluateRequest {
                        logical_day: day.clone(),
                        after: None,
                        limit: None,
                    })
                    .await?;
                while let Some(after) = response.next.take() {
                    let next = link
                        .policy_evaluate(wire::PolicyEvaluateRequest {
                            logical_day: day.clone(),
                            after: Some(after),
                            limit: None,
                        })
                        .await?;
                    if next.version != response.version {
                        return Err(crate::link::LoadDataError::Stale);
                    }
                    response.suggestions.extend(next.suggestions);
                    response.next = next.next;
                }
                Ok::<_, crate::link::LoadDataError>(response)
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.selfreg_view.busy = false;
                if !this.selfreg_visible() {
                    return;
                }
                match result {
                    Ok(response) => this.selfreg_view.policies.apply_suggestions(response),
                    Err(error) => this.selfreg_view.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn settle_policy(
        &mut self,
        object: wire::ProtocolObjectId,
        result: wire::PolicyCheckResult,
        cx: &mut Context<Self>,
    ) {
        if !self.selfreg_visible() {
            return;
        }
        let Some(request_uuid) = selfreg::request_uuid() else {
            return;
        };
        let Some(review_day) = &self.selfreg_view.review_day else {
            return;
        };
        let Some(snapshot) = &self.selfreg.snapshot else {
            return;
        };
        let timing = if review_day.date == snapshot.logical_day.date {
            wire::PolicySettlementTiming::ManualEarly
        } else {
            wire::PolicySettlementTiming::CompletedDay
        };
        self.run_selfreg_write(
            Write::Settle(wire::PolicySettleRequest {
                request_uuid,
                expected_version: snapshot.version,
                object,
                logical_day: selfreg::day(review_day),
                result,
                confirmation: wire::UserConfirmation::Confirmed,
                history_choice: None,
                timing,
                unmet_action: wire::PolicyUnmetAction::Keep,
                preview_token: None,
            }),
            cx,
        );
    }
    pub(super) fn render_policy_tree(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        let mut body = div()
            .flex()
            .flex_col()
            .w_full()
            .min_w(px(0.))
            .gap(space.m)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(space.s)
                    .child(
                        self.selfreg_button(ui, "new-policy", Msg::SelfregNewPolicy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.edit_policy(None, window, cx)
                            })),
                    )
                    .child(
                        self.selfreg_button(ui, "evaluate-policies", Msg::SelfregEvaluate)
                            .on_click(cx.listener(|this, _, _, cx| this.evaluate_policies(cx))),
                    ),
            );
        if self.selfreg_view.policies.lit_today {
            body = body.child(
                ui.card()
                    .p(space.m)
                    .child(self.formatter.text(Msg::SelfregDailyLimit)),
            );
        }
        let mut tree = ui
            .card()
            .flex()
            .flex_col()
            .w_full()
            .min_w(px(0.))
            .p(space.m)
            .gap(space.s)
            .child(
                div()
                    .ramp(ui, Ramp::Subtitle)
                    .child(self.formatter.text(Msg::SelfregTreeTitle)),
            );
        tree = tree.child(
            self.selfreg_button(ui, "selfreg-parent-root", Msg::SelfregRoot)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.selfreg_view.parent = None;
                    cx.notify();
                })),
        );
        if self.selfreg_view.policies.rows.is_empty() {
            tree = tree.child(self.formatter.text(Msg::SelfregEmptyPolicies));
        }
        for (index, item) in self.selfreg_view.policies.rows.iter().enumerate() {
            let row = FlatTreeRow {
                node: &item.policy,
                depth: usize::try_from(item.depth).unwrap_or(usize::MAX),
            };
            let selected = self.selfreg_view.tree_selected.as_ref()
                == Some(&row.node.definition.id)
                || self.selfreg_view.parent.as_ref() == Some(&row.node.definition.id);
            let mut line = div()
                .flex()
                .flex_col()
                .w_full()
                .min_w(px(0.))
                .pl(px(super::rules::tree_indent(row.depth)))
                .py(space.s)
                .gap(space.s)
                .border_b_1()
                .border_color(ui.palette.stroke_card);
            if self.selfreg_view.parent.as_ref() == Some(&row.node.definition.id) {
                line = line.child(self.formatter.text(Msg::SelfregParentSelected));
            }
            if selected {
                line = line.border_l_2().border_color(ui.palette.accent_fill);
            }
            line = line
                .child(
                    div()
                        .ramp(ui, Ramp::BodyStrong)
                        .whitespace_normal()
                        .child(row.node.definition.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(space.s)
                        .child(self.formatter.text(kind_msg(row.node.definition.kind)))
                        .child(
                            self.formatter
                                .text(evaluation_msg(&row.node.definition.evaluation)),
                        )
                        .child(self.formatter.text_with(
                            Msg::SelfregInternalized,
                            &[Arg::Count.with(&row.node.internalized_days.to_string())],
                        )),
                );
            if let Some(entry) = self.selfreg.review.as_ref().and_then(|r| {
                r.policies
                    .iter()
                    .find(|p| p.policy.definition.id == row.node.definition.id)
            }) {
                line = line.child(self.formatter.text(result_msg(entry.result)));
            }
            if let Some(suggestion) = self
                .selfreg_view
                .policies
                .suggestions
                .iter()
                .find(|s| s.policy == row.node.definition.id)
            {
                line = line.child(format!(
                    "{} · {}",
                    self.formatter.text(Msg::SelfregSuggestion),
                    self.formatter.text(result_msg(suggestion.result))
                ));
            }
            let mut actions = div().flex().flex_wrap().gap(space.xs);
            for (action, label) in [
                (TreeAction::Settle, Msg::SelfregSettle),
                (TreeAction::Extinguish, Msg::SelfregExtinguish),
                (TreeAction::Edit, Msg::SelfregEdit),
                (TreeAction::Parent, Msg::SelfregParent),
            ] {
                let id = row.node.definition.id.clone();
                let on_click = cx.listener(move |this: &mut Self, _, window, cx| match action {
                    TreeAction::Settle => {
                        this.close_policy_panel();
                        this.selfreg_view.panel = Some(PolicyPanel::Settle(id.clone()));
                        cx.notify();
                    }
                    TreeAction::Extinguish => this.preview_extinguish(id.clone(), cx),
                    TreeAction::Edit => this.edit_policy(Some(&id), window, cx),
                    TreeAction::Parent => {
                        this.selfreg_view.parent = Some(id.clone());
                        cx.notify();
                    }
                });
                let button = if matches!(action, TreeAction::Extinguish) {
                    self.selfreg_write_button(ui, (action.element_id(), index), label, on_click)
                } else {
                    self.selfreg_button(ui, (action.element_id(), index), label)
                        .on_click(on_click)
                };
                actions = actions.child(button);
            }
            tree = tree.child(line.child(actions));
        }
        body = body.child(tree);
        let mut library = ui
            .card()
            .flex()
            .flex_col()
            .w_full()
            .min_w(px(0.))
            .p(space.m)
            .gap(space.s)
            .child(
                div()
                    .ramp(ui, Ramp::Subtitle)
                    .child(self.formatter.text(Msg::SelfregLibrary)),
            );
        for (index, policy) in self
            .selfreg_view
            .policies
            .library
            .iter()
            .filter(|p| !p.lit && !p.archived)
            .enumerate()
        {
            let mut row = div()
                .flex()
                .flex_col()
                .min_w(px(0.))
                .gap(space.s)
                .py(space.s)
                .child(
                    div()
                        .whitespace_normal()
                        .child(policy.definition.name.clone()),
                )
                .child(self.formatter.text_with(
                    Msg::SelfregInternalized,
                    &[Arg::Count.with(&policy.internalized_days.to_string())],
                ));
            let content = ButtonContent::Label(self.formatter.text(Msg::SelfregJoinTree));
            let join = if self.selfreg_view.policies.can_light() && self.selfreg_write_ready() {
                let id = policy.definition.id.clone();
                ui.button(("policy-join", index), Density::Compact, content)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(write) = selfreg::request_uuid()
                            .and_then(|uuid| this.light_write(id.clone(), uuid))
                        {
                            this.run_selfreg_write(write, cx);
                        }
                    }))
            } else {
                ui.disabled_button(("policy-join", index), Density::Compact, content)
            };
            let id = policy.definition.id.clone();
            row = row.child(
                div().flex().flex_wrap().gap(space.s).child(join).child(
                    self.selfreg_button(ui, ("library-policy-edit", index), Msg::SelfregEdit)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.edit_policy(Some(&id), window, cx)
                        })),
                ),
            );
            library = library.child(row);
        }
        body.child(library)
    }
    pub(super) fn render_policy_form_options(
        &self,
        ui: &Widgets<'_>,
        form: &PolicyForm,
        cx: &Context<Self>,
    ) -> Div {
        let mut body = div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .gap(ui.metrics.space.m)
            .child(
                ui.segmented(
                    "policy-kind",
                    [
                        (
                            "policy-passive",
                            wire::PolicyKind::Passive,
                            Msg::SelfregPassive,
                        ),
                        (
                            "policy-semi",
                            wire::PolicyKind::SemiPassive,
                            Msg::SelfregSemiPassive,
                        ),
                        (
                            "policy-active",
                            wire::PolicyKind::Active,
                            Msg::SelfregActive,
                        ),
                    ]
                    .map(|(id, value, label)| Segment {
                        id,
                        value,
                        label: self.formatter.text(label),
                    }),
                    form.kind,
                    |kind| {
                        cx.listener(move |this, _, _, cx| {
                            if let Some(Form::Policy(form)) = &mut this.selfreg_view.form {
                                form.kind = kind;
                                this.selfreg_view.dirty = true;
                            }
                            cx.notify();
                        })
                    },
                ),
            )
            .child(
                ui.segmented(
                    "policy-evaluation",
                    [
                        ("policy-manual", Evaluation::Manual, Msg::SelfregManual),
                        ("policy-auto", Evaluation::Automatic, Msg::SelfregAutomatic),
                        (
                            "policy-suggestion",
                            Evaluation::Suggestion,
                            Msg::SelfregAutomaticSuggestion,
                        ),
                    ]
                    .map(|(id, value, label)| Segment {
                        id,
                        value,
                        label: self.formatter.text(label),
                    }),
                    form.evaluation,
                    |evaluation| {
                        cx.listener(move |this, _, _, cx| {
                            if let Some(Form::Policy(form)) = &mut this.selfreg_view.form {
                                form.evaluation = evaluation;
                                this.selfreg_view.dirty = true;
                            }
                            cx.notify();
                        })
                    },
                ),
            );
        if form.evaluation != Evaluation::Manual {
            body = body
                .child(self.form_input(ui, Field::RuleName, Msg::SelfregRuleName))
                .child(self.form_input(ui, Field::RuleVersion, Msg::SelfregRuleVersion));
        }
        body.child(self.selfreg_write_button(
            ui,
            "save-policy",
            Msg::SelfregSavePolicy,
            cx.listener(|this, _, _, cx| this.save_policy_form(cx)),
        ))
    }
    pub(super) fn render_policy_panel(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if self.page != super::Page::SelfReg || !self.selfreg_visible() {
            return None;
        }
        let panel = self.selfreg_view.panel.as_ref()?;
        let space = &ui.metrics.space;
        let mut content = div().flex().flex_col().min_w(px(0.)).gap(space.m);
        match panel {
            PolicyPanel::Extinguish(object) => {
                content = content
                    .child(
                        div()
                            .ramp(ui, Ramp::Subtitle)
                            .child(self.formatter.text(Msg::SelfregExtinguishTitle)),
                    )
                    .child(self.formatter.text(Msg::SelfregExtinguishExplanation));
                if let Some(preview) = self.selfreg_view.policies.preview_policies() {
                    for id in preview {
                        let name = self
                            .selfreg_view
                            .policies
                            .rows
                            .iter()
                            .find(|r| r.policy.definition.id == *id)
                            .map(|r| r.policy.definition.name.clone())
                            .unwrap_or_else(|| id.to_string());
                        content = content.child(
                            div()
                                .border_l_1()
                                .border_color(ui.palette.stroke_card)
                                .pl(space.s)
                                .whitespace_normal()
                                .child(name),
                        );
                    }
                }
                let valid = self.selfreg_write_ready()
                    && self
                        .selfreg_view
                        .policies
                        .can_extinguish(object, selfreg::now());
                let button = if valid {
                    ui.button(
                        "confirm-extinguish",
                        Density::Standard,
                        ButtonContent::Label(self.formatter.text(Msg::SelfregConfirm)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(write) = selfreg::request_uuid()
                            .and_then(|uuid| this.extinguish_write(uuid, selfreg::now()))
                        {
                            this.run_selfreg_write(write, cx);
                        }
                    }))
                } else {
                    ui.disabled_button(
                        "confirm-extinguish",
                        Density::Standard,
                        ButtonContent::Label(self.formatter.text(Msg::SelfregConfirm)),
                    )
                };
                content = content.child(button);
            }
            PolicyPanel::Settle(object) => {
                content = content
                    .child(
                        div()
                            .ramp(ui, Ramp::Subtitle)
                            .child(self.formatter.text(Msg::SelfregSettlementTitle)),
                    )
                    .child(self.formatter.text(Msg::SelfregExplicitConfirmation));
                if let Some(day) = &self.selfreg_view.review_day {
                    content = content.child(day.date.to_string());
                    if self
                        .selfreg
                        .snapshot
                        .as_ref()
                        .is_some_and(|s| s.logical_day.date == day.date)
                    {
                        content = content.child(self.formatter.text(Msg::SelfregEarlySettlement));
                    }
                }
                for suggestion in self
                    .selfreg_view
                    .policies
                    .suggestions
                    .iter()
                    .filter(|s| s.policy == *object)
                    .chain(
                        self.selfreg
                            .review
                            .iter()
                            .flat_map(|r| &r.policies)
                            .filter(|p| p.policy.definition.id == *object)
                            .flat_map(|p| &p.suggestions),
                    )
                {
                    content = content.child(format!(
                        "{} · {}",
                        self.formatter.text(Msg::SelfregSuggestion),
                        self.formatter.text(result_msg(suggestion.result))
                    ));
                    content =
                        content.child(self.formatter.text_with(
                            Msg::SelfregEvidenceDuration,
                            &[Arg::Duration.with(
                                &self.formatter.whole_minutes(
                                    suggestion.evidence.duration_ms.div_ceil(60_000),
                                ),
                            )],
                        ));
                    if !suggestion.unknown.is_empty() {
                        content = content.child(self.formatter.text(Msg::SelfregEvidenceUnknown));
                    }
                }
                for (result, label) in [
                    (wire::PolicyCheckResult::Satisfied, Msg::SelfregSatisfied),
                    (
                        wire::PolicyCheckResult::Unsatisfied,
                        Msg::SelfregUnsatisfied,
                    ),
                    (wire::PolicyCheckResult::Unknown, Msg::SelfregUnknown),
                ] {
                    let id = object.clone();
                    content = content.child(self.selfreg_write_button(
                        ui,
                        ("confirm-policy-result", result_id(result)),
                        label,
                        cx.listener(move |this, _, _, cx| {
                            this.settle_policy(id.clone(), result, cx)
                        }),
                    ));
                }
            }
        }
        if let Some(error) = &self.selfreg_view.error {
            content = content
                .child(self.formatter.text(Msg::SelfregPageError))
                .child(error.code().to_string());
        }
        content = content.child(
            self.selfreg_button(ui, "close-policy-panel", Msg::SelfregClose)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_policy_panel();
                    cx.notify();
                })),
        );
        Some(
            div()
                .id("selfreg-policy-overlay")
                .absolute()
                .top(ui.metrics.layout.title_bar_height)
                .left(px(0.))
                .right(px(0.))
                .bottom(px(0.))
                .occlude()
                .bg(ui.palette.fill_smoke)
                .on_any_mouse_down(cx.listener(|this, _, _, cx| {
                    if !this.selfreg_view.busy {
                        this.close_policy_panel();
                        cx.notify();
                    }
                }))
                .child(
                    div()
                        .id("selfreg-policy-panel")
                        .absolute()
                        .right(px(0.))
                        .top(px(0.))
                        .bottom(px(0.))
                        .w(px(360.))
                        .max_w_full()
                        .overflow_y_scroll()
                        .overflow_x_hidden()
                        .occlude()
                        .bg(ui.palette.bg_base)
                        .border_l_1()
                        .border_color(ui.palette.stroke_card)
                        .p(space.l)
                        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                        .child(content),
                )
                .into_any_element(),
        )
    }
}
pub(super) fn result_msg(result: wire::PolicyCheckResult) -> Msg {
    match result {
        wire::PolicyCheckResult::Satisfied => Msg::SelfregSatisfied,
        wire::PolicyCheckResult::Unsatisfied => Msg::SelfregUnsatisfied,
        wire::PolicyCheckResult::Unknown => Msg::SelfregUnknown,
    }
}
fn result_id(result: wire::PolicyCheckResult) -> usize {
    match result {
        wire::PolicyCheckResult::Satisfied => 0,
        wire::PolicyCheckResult::Unsatisfied => 1,
        wire::PolicyCheckResult::Unknown => 2,
    }
}
fn kind_msg(kind: wire::PolicyKind) -> Msg {
    match kind {
        wire::PolicyKind::Passive => Msg::SelfregPassive,
        wire::PolicyKind::SemiPassive => Msg::SelfregSemiPassive,
        wire::PolicyKind::Active => Msg::SelfregActive,
    }
}
fn evaluation_msg(mode: &wire::PolicyEvaluationModeView) -> Msg {
    match mode {
        wire::PolicyEvaluationModeView::Manual => Msg::SelfregManual,
        wire::PolicyEvaluationModeView::Automatic { .. } => Msg::SelfregAutomatic,
        wire::PolicyEvaluationModeView::AutomaticSuggestion { .. } => {
            Msg::SelfregAutomaticSuggestion
        }
    }
}
