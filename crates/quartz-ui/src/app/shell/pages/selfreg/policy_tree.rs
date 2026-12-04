mod form;
mod group;
mod group_detail;
mod panel;
mod protection;
mod render;

use crate::{
    app::{
        shell::pages::selfreg::{
            SelfRegScreen,
            view::{Form, PolicyForm, PolicyPanel, Write},
        },
        widgets::Widgets,
    },
    format::{Arg, Msg},
    model::selfreg::policies::{self, Effect},
};
use gpui_kit::{Context, Window};
use quartz_protocol as wire;

impl SelfRegScreen {
    pub(in crate::app::shell) fn edit_policy(
        &mut self,
        object: Option<&wire::selfreg::ProtocolObjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selfreg_visible(cx) || self.selfreg.busy {
            return;
        }
        let Some(form) = self.selfreg.policy_form(
            object,
            if object.is_none() {
                crate::app::shell::pages::selfreg::view::object_uuid()
            } else {
                None
            },
        ) else {
            return;
        };
        self.close_policy_panel(cx);
        self.show_selfreg_form(Form::Policy(form), window, cx);
        self.load_policy_rule_choices(cx);
    }
    pub(in crate::app::shell) fn save_policy_form(&mut self, cx: &mut Context<Self>) {
        let Some(Form::Policy(form)) = &self.selfreg_view.form else {
            return;
        };
        let Some(request_uuid) = crate::app::shell::pages::selfreg::view::request_uuid() else {
            return;
        };
        let effect = self.selfreg.save_policy(form, request_uuid);
        self.run_policy_effect(effect, cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn preview_extinguish(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        cx: &mut Context<Self>,
    ) {
        let shell = self.context.read(cx).clone();

        if !self.selfreg_write_ready(cx) || shell.link.is_none() {
            return;
        }
        if shell.panel == Some(crate::app::shell::side_panel::SidePanel::PolicySettle) {
            self.set_panel(None, cx);
        }
        self.selfreg_view.policy_preview = None;
        self.selfreg_view.policy_expiry = None;
        let effect = self
            .selfreg
            .begin_policy_preview(object, crate::app::shell::pages::selfreg::view::now());
        self.run_policy_effect(effect, cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn evaluate_policies(&mut self, cx: &mut Context<Self>) {
        let shell = self.context.read(cx).clone();

        if self.selfreg.busy || !self.selfreg_visible(cx) || shell.link.is_none() {
            return;
        }
        let effect = self.selfreg.begin_policy_evaluation();
        self.run_policy_effect(effect, cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn run_policy_effect(
        &mut self,
        effect: Effect,
        cx: &mut Context<Self>,
    ) {
        let shell = self.context.read(cx).clone();

        match effect {
            Effect::None => {}
            Effect::SendWrite(write) => self.run_selfreg_write(Write::Policy(write), cx),
            Effect::Reload { close_panel, error } => {
                if close_panel {
                    self.close_policy_panel(cx);
                }
                self.open_selfreg_page(cx);
                self.selfreg.page_error = error;
            }
            Effect::PreviewExpiry(expires_at) => {
                let delay = cx
                    .background_executor()
                    .timer(std::time::Duration::from_millis(
                        u64::try_from(
                            expires_at
                                .saturating_sub(crate::app::shell::pages::selfreg::view::now())
                                .max(0),
                        )
                        .unwrap_or(0),
                    ));
                self.selfreg_view.policy_expiry = Some(cx.spawn(async move |this, cx| {
                    delay.await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                }));
            }
            Effect::Preview(load) => {
                let Some(link) = shell.link.clone() else {
                    return;
                };
                self.selfreg_view.policy_preview = Some(cx.spawn(async move |this, cx| {
                    let result = link.policy_preview_extinguish(load.request.clone()).await;
                    let _ = this.update(cx, |this, cx| {
                        if !this.selfreg.accept_policy_preview_completion(&load) {
                            return;
                        }
                        this.selfreg_view.policy_preview = None;
                        if !this.selfreg_visible(cx) {
                            return;
                        }
                        let effect = this.selfreg.finish_policy_preview(load, result);
                        this.run_policy_effect(effect, cx);
                        cx.notify();
                    });
                }));
            }
            Effect::Evaluate(day) => {
                let Some(link) = shell.link.clone() else {
                    return;
                };
                let instance = self.selfreg.instance.clone();
                cx.spawn(async move |this, cx| {
                    let result = async {
                        let mut response = link
                            .policy_evaluate(wire::selfreg::PolicyEvaluateRequest {
                                logical_day: day.clone(),
                                after: None,
                                limit: None,
                            })
                            .await?;
                        while let Some(after) = response.next.take() {
                            let next = link
                                .policy_evaluate(wire::selfreg::PolicyEvaluateRequest {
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
                        let visible = this.selfreg_visible(cx);
                        this.selfreg
                            .finish_policy_evaluation(&instance, result, visible);
                        if visible {
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Effect::Settle(batch) => {
                let Some(link) = shell.link.clone() else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let mut version = batch.version;
                    let mut failure = None;
                    let mut completed = Vec::new();
                    for mut request in batch.requests {
                        request.expected_version = version;
                        let object = request.object.clone();
                        match link.policy_settle(request).await {
                            Ok(receipt) => {
                                version = receipt.state_version;
                                completed.push(object);
                            }
                            Err(error) => {
                                failure = Some(error);
                                break;
                            }
                        }
                    }
                    let _ = this.update(cx, |this, cx| {
                        let effect = this.selfreg.finish_policy_settlement(
                            &batch.instance,
                            version,
                            completed,
                            batch.proposal,
                            failure,
                        );
                        if matches!(effect, Effect::None) {
                            return;
                        }
                        this.run_policy_effect(effect, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }
}
pub(in crate::app::shell) fn result_msg(result: wire::selfreg::PolicyCheckResult) -> Msg {
    match result {
        wire::selfreg::PolicyCheckResult::Satisfied => Msg::SelfregSatisfied,
        wire::selfreg::PolicyCheckResult::Unsatisfied => Msg::SelfregUnsatisfied,
        wire::selfreg::PolicyCheckResult::Unknown => Msg::SelfregUnknown,
    }
}
fn kind_msg(kind: wire::selfreg::PolicyKind) -> Msg {
    match kind {
        wire::selfreg::PolicyKind::Passive => Msg::SelfregPassive,
        wire::selfreg::PolicyKind::SemiPassive => Msg::SelfregSemiPassive,
        wire::selfreg::PolicyKind::Active => Msg::SelfregActive,
    }
}
fn evaluation_msg(mode: &wire::selfreg::PolicyEvaluationModeView) -> Msg {
    match mode {
        wire::selfreg::PolicyEvaluationModeView::Manual => Msg::SelfregManual,
        wire::selfreg::PolicyEvaluationModeView::Automatic { .. } => Msg::SelfregAutomatic,
        wire::selfreg::PolicyEvaluationModeView::AutomaticSuggestion { .. } => {
            Msg::SelfregAutomaticSuggestion
        }
    }
}
