mod form;
mod group;
mod group_detail;
mod panel;
mod protection;
mod render;

use super::{
    AppShell,
    selfreg::{self, Form, PolicyForm, PolicyPanel, Write},
};
use crate::{
    app::widgets::Widgets,
    format::{Arg, Msg},
};
use gpui_kit::{Context, Window};
use quartz_protocol as wire;

impl AppShell {
    pub(super) fn edit_policy(
        &mut self,
        object: Option<&wire::selfreg::ProtocolObjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selfreg_visible() || self.selfreg_screen.selfreg_view.busy {
            return;
        }
        let Some(form) = self.selfreg_screen.policy_form(object) else {
            return;
        };
        self.selfreg_screen.close_policy_panel();
        self.show_selfreg_form(Form::Policy(form), window, cx);
        self.load_policy_rule_choices(cx);
    }
    pub(super) fn save_policy_form(&mut self, cx: &mut Context<Self>) {
        let Some(Form::Policy(form)) = &self.selfreg_screen.selfreg_view.form else {
            return;
        };
        let Some(request_uuid) = selfreg::request_uuid() else {
            return;
        };
        let Some(expected_version) = self
            .selfreg_screen
            .selfreg
            .snapshot
            .as_ref()
            .map(|s| s.version)
        else {
            return;
        };
        match form.definition() {
            Ok(definition) => self.run_selfreg_write(
                if form.existing {
                    Write::PolicyUpdate(wire::selfreg::PolicyUpdateRequest {
                        request_uuid,
                        expected_version,
                        definition,
                    })
                } else {
                    Write::PolicyCreate(wire::selfreg::PolicyCreateRequest {
                        request_uuid,
                        expected_version: wire::selfreg::SELFREG_CREATE_VERSION,
                        definition,
                    })
                },
                cx,
            ),
            Err(message) => {
                self.selfreg_screen.selfreg_view.validation = Some(message);
                cx.notify();
            }
        }
    }
    pub(super) fn preview_extinguish(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        cx: &mut Context<Self>,
    ) {
        if !self.selfreg_write_ready() {
            return;
        }
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        let version = self.selfreg_screen.selfreg_view.policies.version;
        let instance = self.selfreg_screen.selfreg_view.instance.clone();
        let settlement_extinguish = self.selfreg_screen.selfreg_view.settlement_extinguish;
        self.selfreg_screen.close_policy_panel();
        self.selfreg_screen.selfreg_view.settlement_extinguish = settlement_extinguish;
        self.selfreg_screen.selfreg_view.panel = Some(PolicyPanel::Extinguish(object.clone()));
        self.selfreg_screen.selfreg_view.busy = true;
        self.selfreg_screen.selfreg_view.error = None;
        let requested_at = selfreg::now();
        self.selfreg_screen.selfreg_view.policy_preview = Some(cx.spawn(async move |this, cx| {
            let result = link
                .policy_preview_extinguish(wire::selfreg::PolicyPreviewExtinguishRequest {
                    object: object.clone(),
                    expected_version: version,
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.selfreg_screen.selfreg_view.instance != instance
                    || !matches!(&this.selfreg_screen.selfreg_view.panel,
                        Some(PolicyPanel::Extinguish(current)) if current == &object)
                {
                    return;
                }
                this.selfreg_screen.selfreg_view.policy_preview = None;
                this.selfreg_screen.selfreg_view.busy = false;
                if !this.selfreg_visible() {
                    return;
                }
                match result {
                    Ok(response) => {
                        if this
                            .selfreg_screen
                            .selfreg
                            .snapshot
                            .as_ref()
                            .is_some_and(|s| s.version != response.version)
                            || !this.selfreg_screen.selfreg_view.policies.accept_preview(
                                object,
                                response,
                                requested_at,
                            )
                        {
                            this.selfreg_screen.selfreg_view.error =
                                Some(crate::link::LoadDataError::Stale);
                        } else {
                            let delay =
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(
                                        u64::try_from(
                                            requested_at
                                                .saturating_add(300_000)
                                                .saturating_sub(selfreg::now())
                                                .max(0),
                                        )
                                        .unwrap_or(0),
                                    ));
                            this.selfreg_screen.selfreg_view.policy_expiry =
                                Some(cx.spawn(async move |this, cx| {
                                    delay.await;
                                    let _ = this.update(cx, |_, cx| cx.notify());
                                }));
                        }
                    }
                    Err(error) => this.selfreg_screen.selfreg_view.error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    pub(super) fn evaluate_policies(&mut self, cx: &mut Context<Self>) {
        if self.selfreg_screen.selfreg_view.busy || !self.selfreg_visible() {
            return;
        }
        let Some(day) = self
            .selfreg_screen
            .selfreg_view
            .review_day
            .as_ref()
            .map(selfreg::day)
        else {
            return;
        };
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        self.selfreg_screen.selfreg_view.busy = true;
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
                this.selfreg_screen.selfreg_view.busy = false;
                if !this.selfreg_visible() {
                    return;
                }
                match result {
                    Ok(response) => this
                        .selfreg_screen
                        .selfreg_view
                        .policies
                        .apply_suggestions(response),
                    Err(error) => this.selfreg_screen.selfreg_view.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
pub(super) fn result_msg(result: wire::selfreg::PolicyCheckResult) -> Msg {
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
