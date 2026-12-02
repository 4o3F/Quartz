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

impl AppShell {
    pub(super) fn policy_protection_chips(
        &self,
        ui: &Widgets<'_>,
        policy: &wire::selfreg::PolicyState,
    ) -> AnyElement {
        let mut chips = div().flex().flex_wrap().gap(ui.metrics.space.xs);
        if policy.definition.strengthenable.is_some() {
            chips = chips.child(ui.chip(
                ChipTone::Neutral,
                self.formatter.text_with(
                    Msg::PolicyStrengthenLevel,
                    &[Arg::Count.with(&policy.strength.to_string())],
                ),
            ));
        }
        if policy.group.is_some() {
            chips = chips.child(ui.chip(ChipTone::Neutral, self.group_caption(policy)));
        }
        let date = self.selfreg_screen.policy_date();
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
                .map(|date| self.formatter.month_day(date))
                .unwrap_or_else(|| range.until.clone());
            chips = chips.child(
                ui.chip(
                    ChipTone::Muted,
                    self.formatter
                        .text_with(Msg::PolicyFreezeFrozenUntil, &[Arg::Value.with(&until)]),
                ),
            );
        }
        if policy.thaw_on(&date) {
            chips =
                chips.child(ui.chip(ChipTone::Accent, self.formatter.text(Msg::PolicyFreezeThaw)));
        }
        chips.into_any_element()
    }

    pub(super) fn policy_protection_actions(
        &self,
        ui: &Widgets<'_>,
        policy: &wire::selfreg::PolicyState,
        cx: &Context<Self>,
    ) -> Vec<crate::app::widgets::Button> {
        let mut actions = Vec::new();
        if policy.group.is_some() {
            return actions;
        }
        if policy.definition.strengthenable.is_some() {
            let reason = self.selfreg_screen.policy_strength_disabled_reason(policy);
            let id = policy.definition.id.clone();
            actions.push(
                ui.button_in_state(
                    "policy-strengthen",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::PolicyStrengthenAction)),
                    ButtonStyle::Standard,
                    if reason.is_some() || self.selfreg_screen.selfreg_view.busy {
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
        let date = self.selfreg_screen.policy_date();
        let frozen = policy.frozen_on(&date);
        let ended = policy
            .frozen_ranges
            .iter()
            .any(|r| r.from <= date && date <= r.until && r.ended_early);
        let id = policy.definition.id.clone();
        ui.button_in_state(
            "policy-freeze",
            Density::Standard,
            ButtonContent::Label(self.formatter.text(if ended {
                Msg::PolicyFreezeUnfreezePending
            } else if frozen {
                Msg::PolicyFreezeUnfreeze
            } else {
                Msg::PolicyFreezeAction
            })),
            ButtonStyle::Standard,
            if ended || self.selfreg_screen.selfreg_view.busy {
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
        if let Some(request_uuid) = selfreg::request_uuid()
            && let Some(expected_version) = self
                .selfreg_screen
                .selfreg
                .snapshot
                .as_ref()
                .map(|s| s.version)
        {
            self.run_selfreg_write(
                Write::Strengthen(wire::selfreg::PolicyStrengthenRequest {
                    request_uuid,
                    expected_version,
                    object,
                }),
                cx,
            );
        }
    }
    fn unfreeze_policy(&mut self, object: wire::selfreg::ProtocolObjectId, cx: &mut Context<Self>) {
        if let Some(request_uuid) = selfreg::request_uuid()
            && let Some(expected_version) = self
                .selfreg_screen
                .selfreg
                .snapshot
                .as_ref()
                .map(|s| s.version)
        {
            self.run_selfreg_write(
                Write::Unfreeze(wire::selfreg::PolicyUnfreezeRequest {
                    request_uuid,
                    expected_version,
                    object,
                }),
                cx,
            );
        }
    }
    fn open_policy_freeze(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg_screen.selfreg_view.busy {
            return;
        }
        self.selfreg_screen.close_policy_panel();
        self.selfreg_screen.selfreg_view.freeze_until = self.selfreg_screen.policy_date();
        self.selfreg_screen.selfreg_view.freeze_reason.clear();
        for reason in [false, true] {
            let input = cx.new(|cx| InputState::new(window, cx));
            if !reason {
                input.update(cx, |input, cx| {
                    input.set_value(
                        self.selfreg_screen.selfreg_view.freeze_until.clone(),
                        window,
                        cx,
                    )
                });
            }
            cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if reason {
                        this.selfreg_screen.selfreg_view.freeze_reason = value;
                    } else {
                        this.selfreg_screen.selfreg_view.freeze_until = value;
                    }
                    cx.notify();
                }
            })
            .detach();
            if reason {
                self.selfreg_screen.selfreg_view.freeze_reason_input = Some(input);
            } else {
                self.selfreg_screen.selfreg_view.freeze_until_input = Some(input);
            }
        }
        self.selfreg_screen.selfreg_view.panel = Some(PolicyPanel::Freeze(object));
        cx.notify();
    }
    pub(super) fn render_policy_freeze_dialog(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let PolicyPanel::Freeze(object) = self.selfreg_screen.selfreg_view.panel.as_ref()? else {
            return None;
        };
        let from = self.selfreg_screen.policy_date();
        let valid = self
            .selfreg_screen
            .selfreg_view
            .freeze_until
            .parse::<wire::topic::LocalDate>()
            .is_ok()
            && self.selfreg_screen.selfreg_view.freeze_until >= from
            && !self
                .selfreg_screen
                .selfreg_view
                .freeze_reason
                .trim()
                .is_empty()
            && !self.selfreg_screen.selfreg_view.busy;
        let body = self.policy_freeze_body(ui, &from);
        let actions = self.policy_freeze_actions(ui, object.clone(), valid, cx);
        Some(
            ui.dialog_smoke(ui.dialog(&self.formatter.text(Msg::PolicyFreezeTitle), body, actions))
                .into_any_element(),
        )
    }
    fn policy_freeze_body(&self, ui: &Widgets<'_>, from: &str) -> gpui_kit::Div {
        let mut body = div().flex().flex_col().gap(ui.metrics.space.m).child(
            self.formatter
                .text_with(Msg::PolicyFreezeFrom, &[Arg::Value.with(from)]),
        );
        for (input, label) in [
            (
                &self.selfreg_screen.selfreg_view.freeze_until_input,
                Msg::PolicyFreezeUntil,
            ),
            (
                &self.selfreg_screen.selfreg_view.freeze_reason_input,
                Msg::PolicyFreezeReason,
            ),
        ] {
            if let Some(input) = input {
                body = body.child(
                    ui.field(
                        FieldOptions {
                            label: Some(&self.formatter.text(label)),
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
                                .disabled(self.selfreg_screen.selfreg_view.busy),
                        ),
                    ),
                );
            }
        }
        body = body.child(
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_secondary)
                .child(self.formatter.text(Msg::PolicyFreezeHelp)),
        );
        if let Some(error) = &self.selfreg_screen.selfreg_view.error {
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
        vec![
            ui.button(
                "policy-freeze-cancel",
                Density::Standard,
                ButtonContent::Label(self.formatter.text(Msg::SelfregCancel)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.selfreg_screen.selfreg_view.busy {
                    this.selfreg_screen.close_policy_panel();
                    cx.notify();
                }
            })),
            ui.button_in_state(
                "policy-freeze-confirm",
                Density::Standard,
                ButtonContent::Label(self.formatter.text(Msg::PolicyFreezeConfirm)),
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
                if let Some(request_uuid) = selfreg::request_uuid()
                    && let Some(snapshot) = &this.selfreg_screen.selfreg.snapshot
                    && let Ok(until) = this.selfreg_screen.selfreg_view.freeze_until.parse()
                {
                    this.run_selfreg_write(
                        Write::Freeze(wire::selfreg::PolicyFreezeRequest {
                            request_uuid,
                            expected_version: snapshot.version,
                            object: object.clone(),
                            from: snapshot.logical_day.date,
                            until,
                            reason: this
                                .selfreg_screen
                                .selfreg_view
                                .freeze_reason
                                .trim()
                                .to_owned(),
                        }),
                        cx,
                    );
                }
            })),
        ]
    }
}
