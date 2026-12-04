//! Integrates policy-tree actions with page loading, transport and shell panels.
use super::{
    SelfRegScreen,
    view::{Form, Write},
};
use crate::model::selfreg::policies::{self, Effect};
use gpui_kit::{
    AppContext as _, Context, Window,
    component::input::{InputEvent, InputState},
};
use quartz_schema as wire;

impl SelfRegScreen {
    pub(in crate::app::shell) fn edit_policy(
        &mut self,
        object: Option<&wire::selfreg::ProtocolObjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selfreg_visible(cx) || self.selfreg.busy() {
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
        let shell_link = self.context.env.read(cx).link.clone();
        let shell_panel = self.context.nav.read(cx).panel;

        if !self.selfreg_write_ready(cx) || shell_link.is_none() {
            return;
        }
        if shell_panel == Some(crate::app::shell::side_panel::SidePanel::PolicySettle) {
            self.set_panel(None, cx);
        }
        self.tree.cancel_preview();
        let effect = self
            .selfreg
            .begin_policy_preview(object, crate::app::shell::pages::selfreg::view::now());
        self.run_policy_effect(effect, cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn evaluate_policies(&mut self, cx: &mut Context<Self>) {
        let shell_link = self.context.env.read(cx).link.clone();

        if self.selfreg.busy() || !self.selfreg_visible(cx) || shell_link.is_none() {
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
        let shell_link = self.context.env.read(cx).link.clone();

        match effect {
            Effect::None => {}
            Effect::SendWrite(write) => self.run_selfreg_write(Write::Policy(write), cx),
            Effect::Reload { close_panel, error } => {
                if close_panel {
                    self.close_policy_panel(cx);
                }
                self.open_selfreg_page(cx);
                self.selfreg.set_page_error(error);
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
                self.tree
                    .set_policy_expiry(Some(cx.spawn(async move |this, cx| {
                        delay.await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    })));
            }
            Effect::Preview(load) => {
                let Some(link) = shell_link.clone() else {
                    return;
                };
                self.tree
                    .set_policy_preview(Some(cx.spawn(async move |this, cx| {
                        let result = link.policy_preview_extinguish(load.request.clone()).await;
                        let _ = this.update(cx, |this, cx| {
                            if !this.selfreg.accept_policy_preview_completion(&load) {
                                return;
                            }
                            this.tree.set_policy_preview(None);
                            if !this.selfreg_visible(cx) {
                                return;
                            }
                            let effect = this.selfreg.finish_policy_preview(load, result);
                            this.run_policy_effect(effect, cx);
                            cx.notify();
                        });
                    })));
            }
            Effect::Evaluate(day) => {
                let Some(link) = shell_link.clone() else {
                    return;
                };
                let instance = self.selfreg.instance().clone();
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
                let Some(link) = shell_link.clone() else {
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

impl SelfRegScreen {
    pub(super) fn load_policy_rule_choices(&mut self, cx: &mut Context<Self>) {
        let shell_link = self.context.env.read(cx).link.clone();
        let shell_formatter = self.context.env.read(cx).formatter;

        let Some(link) = shell_link.clone() else {
            return;
        };
        let Some(Form::Policy(form)) = &self.selfreg_view.form else {
            return;
        };
        let object = form.id.clone();
        let instance = self.selfreg.instance().clone();
        let formatter = shell_formatter;
        self.selfreg.policies_mut().begin_rule_choices();
        cx.spawn(async move |this, cx| {
            let result = async {
                let tree = link.request(wire::rules::RuleSetsTreeRequest { kind: wire::rules::RuleKind::PolicyCheck }).await?;
                let mut choices = Vec::new();
                for node in tree.nodes.into_iter().filter(|node| node.enabled) {
                    let response = link.get_rule_set(node.key, wire::rules::RuleView::Own).await?;
                    let detail = crate::model::RuleSetDetail::from_protocol(response);
                    choices.extend(policies::rule_choices(&detail, formatter));
                }
                Ok::<_, crate::link::LoadDataError>(choices)
            }.await;
            let _ = this.update(cx, |this, cx| {
                if this.selfreg.instance() != &instance || !matches!(&this.selfreg_view.form, Some(Form::Policy(form)) if form.id == object) {
                    return;
                }
                this.selfreg.finish_rule_choices(result);
                cx.notify();
            });
        }).detach();
    }
}

impl SelfRegScreen {
    pub(super) fn relight_group_member(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        member: wire::selfreg::ProtocolObjectId,
        cx: &mut Context<Self>,
    ) {
        if let Some(request_uuid) = crate::app::shell::pages::selfreg::view::request_uuid() {
            let effect = self
                .selfreg
                .apply_group_relight(object, member, request_uuid);
            self.run_policy_effect(effect, cx);
        }
    }
}

impl SelfRegScreen {
    pub(super) fn open_policy_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selfreg.busy() {
            return;
        }
        self.close_policy_panel(cx);
        self.selfreg.policies_mut().open_group();
        let input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.selfreg
                    .policies_mut()
                    .set_group_name(input.read(cx).value().to_string());
                cx.notify();
            }
        })
        .detach();
        self.tree.set_group_name_input(Some(input));
        cx.notify();
    }
}

impl SelfRegScreen {
    pub(super) fn create_policy_group(&mut self, cx: &mut Context<Self>) {
        if let Some(request_uuid) = crate::app::shell::pages::selfreg::view::request_uuid()
            && let Some(object) = crate::app::shell::pages::selfreg::view::object_uuid()
        {
            let effect = self.selfreg.apply_group_create(object, request_uuid);
            self.run_policy_effect(effect, cx);
        }
    }
}

impl SelfRegScreen {
    pub(super) fn open_policy_settlement(&mut self, cx: &mut Context<Self>) {
        if self.selfreg.busy() || self.selfreg_view.form.is_some() {
            return;
        }
        let object = self
            .selfreg
            .settlement_policies()
            .first()
            .map(|p| p.definition.id.clone());
        if let Some(object) = object {
            self.close_policy_panel(cx);
            self.selfreg.policies_mut().begin_settlement();
            if !self.show_policy_settlement(object, cx) {
                return;
            }
            self.evaluate_policies(cx);
            cx.notify();
        }
    }
}

impl SelfRegScreen {
    pub(super) fn confirm_policy_settlement(&mut self, cx: &mut Context<Self>) {
        let shell_link = self.context.env.read(cx).link.clone();

        if !self.selfreg_write_ready(cx) {
            return;
        }
        if shell_link.is_none() {
            return;
        }
        let effect = self
            .selfreg
            .begin_policy_settlement(crate::app::shell::pages::selfreg::view::request_uuid);
        self.run_policy_effect(effect, cx);
        cx.notify();
    }
}

impl SelfRegScreen {
    pub(super) fn strengthen_policy(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        cx: &mut Context<Self>,
    ) {
        if let Some(request_uuid) = crate::app::shell::pages::selfreg::view::request_uuid() {
            let effect = self.selfreg.apply_strengthen(object, request_uuid);
            self.run_policy_effect(effect, cx);
        }
    }
}

impl SelfRegScreen {
    pub(super) fn unfreeze_policy(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        cx: &mut Context<Self>,
    ) {
        if let Some(request_uuid) = crate::app::shell::pages::selfreg::view::request_uuid() {
            let effect = self.selfreg.apply_unfreeze(object, request_uuid);
            self.run_policy_effect(effect, cx);
        }
    }
}

impl SelfRegScreen {
    pub(super) fn open_policy_freeze(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg.busy() {
            return;
        }
        self.close_policy_panel(cx);
        self.selfreg.open_freeze(object);
        for reason in [false, true] {
            let input = cx.new(|cx| InputState::new(window, cx));
            if !reason {
                input.update(cx, |input, cx| {
                    input.set_value(
                        self.selfreg.policies().freeze_until().to_owned(),
                        window,
                        cx,
                    )
                });
            }
            cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if reason {
                        this.selfreg.policies_mut().set_freeze_reason(value);
                    } else {
                        this.selfreg.policies_mut().set_freeze_until(value);
                    }
                    cx.notify();
                }
            })
            .detach();
            if reason {
                self.tree.set_freeze_reason_input(Some(input));
            } else {
                self.tree.set_freeze_until_input(Some(input));
            }
        }
        cx.notify();
    }
}
