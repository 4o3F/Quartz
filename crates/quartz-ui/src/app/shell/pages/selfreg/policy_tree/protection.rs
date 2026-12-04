use super::*;
use crate::app::{
    metrics::{Density, Ramp},
    widgets::{
        ButtonContent, ButtonStyle, ChipTone, ControlState, FieldOptions, InputOptions,
        RampExt as _,
    },
};
use gpui_kit::{
    AnyElement, AppContext as _, IntoElement as _, ParentElement as _, Styled as _,
    component::input::{Input, InputEvent, InputState},
    div,
};

impl SelfRegScreen {
    pub(in crate::app::shell) fn policy_protection_chips(
        &self,
        ui: &Widgets<'_>,
        policy: &wire::selfreg::PolicyState,
        cx: &gpui_kit::App,
    ) -> AnyElement {
        let shell = self.context.read(cx).clone();

        let mut chips = div().flex().flex_wrap().gap(ui.metrics.space.xs);
        if policy.definition.strengthenable.is_some() {
            chips = chips.child(ui.chip(
                ChipTone::Neutral,
                shell.formatter.text_with(
                    Msg::PolicyStrengthenLevel,
                    &[Arg::Count.with(&policy.strength.to_string())],
                ),
            ));
        }
        if policy.group.is_some() {
            chips = chips.child(ui.chip(ChipTone::Neutral, self.group_caption(policy, cx)));
        }
        let date = self.selfreg.policy_date();
        if let Some(range) = policy
            .frozen_ranges
            .iter()
            .rev()
            .find(|r| r.from <= date && date <= r.until)
        {
            let until = range
                .until
                .parse::<wire::topic::LocalDate>()
                .ok()
                .map(|date| shell.formatter.month_day(date))
                .unwrap_or_else(|| range.until.clone());
            chips = chips.child(
                ui.chip(
                    ChipTone::Muted,
                    shell
                        .formatter
                        .text_with(Msg::PolicyFreezeFrozenUntil, &[Arg::Value.with(&until)]),
                ),
            );
        }
        if policy.thaw_on(&date) {
            chips = chips.child(ui.chip(
                ChipTone::Accent,
                shell.formatter.text(Msg::PolicyFreezeThaw),
            ));
        }
        chips.into_any_element()
    }

    pub(in crate::app::shell) fn policy_protection_actions(
        &self,
        ui: &Widgets<'_>,
        policy: &wire::selfreg::PolicyState,
        cx: &Context<Self>,
    ) -> Vec<crate::app::widgets::Button> {
        let shell = self.context.read(cx).clone();

        let mut actions = Vec::new();
        if policy.group.is_some() {
            return actions;
        }
        if policy.definition.strengthenable.is_some() {
            let reason = self.selfreg.policy_strength_disabled_reason(policy);
            let id = policy.definition.id.clone();
            actions.push(
                ui.button_in_state(
                    "policy-strengthen",
                    Density::Standard,
                    ButtonContent::Label(shell.formatter.text(Msg::PolicyStrengthenAction)),
                    ButtonStyle::Standard,
                    if reason.is_some() || self.selfreg.busy {
                        ControlState::Disabled
                    } else {
                        ControlState::Rest
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if reason.is_none() {
                        this.strengthen_policy(id.clone(), cx);
                    }
                })),
            );
        }
        actions.push(self.policy_freeze_button(ui, policy, cx));
        actions
    }
    fn policy_freeze_button(
        &self,
        ui: &Widgets<'_>,
        policy: &wire::selfreg::PolicyState,
        cx: &Context<Self>,
    ) -> crate::app::widgets::Button {
        let shell = self.context.read(cx).clone();

        let date = self.selfreg.policy_date();
        let frozen = policy.frozen_on(&date);
        let ended = policy
            .frozen_ranges
            .iter()
            .any(|r| r.from <= date && date <= r.until && r.ended_early);
        let id = policy.definition.id.clone();
        ui.button_in_state(
            "policy-freeze",
            Density::Standard,
            ButtonContent::Label(shell.formatter.text(if ended {
                Msg::PolicyFreezeUnfreezePending
            } else if frozen {
                Msg::PolicyFreezeUnfreeze
            } else {
                Msg::PolicyFreezeAction
            })),
            ButtonStyle::Standard,
            if ended || self.selfreg.busy {
                ControlState::Disabled
            } else {
                ControlState::Rest
            },
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            if ended {
                return;
            }
            if frozen {
                this.unfreeze_policy(id.clone(), cx);
            } else {
                this.open_policy_freeze(id.clone(), window, cx);
            }
        }))
    }
    fn strengthen_policy(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        cx: &mut Context<Self>,
    ) {
        if let Some(request_uuid) = crate::app::shell::pages::selfreg::view::request_uuid() {
            let effect = self.selfreg.apply_strengthen(object, request_uuid);
            self.run_policy_effect(effect, cx);
        }
    }
    fn unfreeze_policy(&mut self, object: wire::selfreg::ProtocolObjectId, cx: &mut Context<Self>) {
        if let Some(request_uuid) = crate::app::shell::pages::selfreg::view::request_uuid() {
            let effect = self.selfreg.apply_unfreeze(object, request_uuid);
            self.run_policy_effect(effect, cx);
        }
    }
    fn open_policy_freeze(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg.busy {
            return;
        }
        self.close_policy_panel(cx);
        self.selfreg.open_freeze(object);
        for reason in [false, true] {
            let input = cx.new(|cx| InputState::new(window, cx));
            if !reason {
                input.update(cx, |input, cx| {
                    input.set_value(self.selfreg.policies.freeze_until.clone(), window, cx)
                });
            }
            cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if reason {
                        this.selfreg.policies.freeze_reason = value;
                    } else {
                        this.selfreg.policies.freeze_until = value;
                    }
                    cx.notify();
                }
            })
            .detach();
            if reason {
                self.selfreg_view.freeze_reason_input = Some(input);
            } else {
                self.selfreg_view.freeze_until_input = Some(input);
            }
        }
        cx.notify();
    }
    pub(in crate::app::shell) fn render_policy_freeze_dialog(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let shell = self.context.read(cx).clone();

        let PolicyPanel::Freeze(object) = self.selfreg.policies.panel.as_ref()? else {
            return None;
        };
        let from = self.selfreg.policy_date();
        let valid = self.selfreg.freeze_valid();
        let body = self.policy_freeze_body(ui, &from, cx);
        let actions = self.policy_freeze_actions(ui, object.clone(), valid, cx);
        Some(
            ui.dialog_smoke(ui.dialog(
                &shell.formatter.text(Msg::PolicyFreezeTitle),
                body,
                actions,
            ))
            .into_any_element(),
        )
    }
    fn policy_freeze_body(
        &self,
        ui: &Widgets<'_>,
        from: &str,
        cx: &gpui_kit::App,
    ) -> gpui_kit::Div {
        let shell = self.context.read(cx).clone();

        let mut body = div().flex().flex_col().gap(ui.metrics.space.m).child(
            shell
                .formatter
                .text_with(Msg::PolicyFreezeFrom, &[Arg::Value.with(from)]),
        );
        for (input, label) in [
            (
                &self.selfreg_view.freeze_until_input,
                Msg::PolicyFreezeUntil,
            ),
            (
                &self.selfreg_view.freeze_reason_input,
                Msg::PolicyFreezeReason,
            ),
        ] {
            if let Some(input) = input {
                body = body.child(
                    ui.field(
                        FieldOptions {
                            label: Some(&shell.formatter.text(label)),
                            required: true,
                            ..Default::default()
                        },
                        ui.input(
                            format!("policy-freeze-{label:?}"),
                            InputOptions::default(),
                            Input::new(input)
                                .appearance(false)
                                .bordered(false)
                                .p_0()
                                .disabled(self.selfreg.busy),
                        ),
                    ),
                );
            }
        }
        body = body.child(
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_secondary)
                .child(shell.formatter.text(Msg::PolicyFreezeHelp)),
        );
        if let Some(error) = &self.selfreg.page_error {
            body = body.child(
                div()
                    .text_color(ui.palette.status_critical)
                    .child(error.code().to_string()),
            );
        }
        body
    }
    fn policy_freeze_actions(
        &self,
        ui: &Widgets<'_>,
        object: wire::selfreg::ProtocolObjectId,
        valid: bool,
        cx: &Context<Self>,
    ) -> Vec<crate::app::widgets::Button> {
        let shell = self.context.read(cx).clone();

        vec![
            ui.button(
                "policy-freeze-cancel",
                Density::Standard,
                ButtonContent::Label(shell.formatter.text(Msg::SelfregCancel)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.selfreg.busy {
                    this.close_policy_panel(cx);
                    cx.notify();
                }
            })),
            ui.button_in_state(
                "policy-freeze-confirm",
                Density::Standard,
                ButtonContent::Label(shell.formatter.text(Msg::PolicyFreezeConfirm)),
                ButtonStyle::Accent,
                if valid {
                    ControlState::Rest
                } else {
                    ControlState::Disabled
                },
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !valid {
                    return;
                }
                if let Some(request_uuid) = crate::app::shell::pages::selfreg::view::request_uuid()
                {
                    let effect = this.selfreg.apply_freeze(object.clone(), request_uuid);
                    this.run_policy_effect(effect, cx);
                }
            })),
        ]
    }
}
