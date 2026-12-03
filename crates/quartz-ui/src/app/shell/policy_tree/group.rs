use super::*;
use crate::app::{
    metrics::{Density, Ramp},
    widgets::{
        ButtonContent, ButtonStyle, ChipTone, ChoiceOptions, ControlState, InputOptions,
        RampExt as _,
    },
};
use gpui_kit::{
    AnyElement, AppContext as _, IntoElement as _, ParentElement as _, Styled as _,
    component::input::{Input, InputEvent, InputState},
    div,
};

impl AppShell {
    pub(super) fn group_caption(&self, policy: &wire::selfreg::PolicyState) -> String {
        policy
            .group
            .as_ref()
            .map(|group| {
                self.formatter.text_with(
                    Msg::PolicyGroupCaption,
                    &[
                        Arg::Count.with(
                            &group
                                .members
                                .iter()
                                .filter(|m| m.failed)
                                .count()
                                .to_string(),
                        ),
                        Arg::Value.with(&group.tolerance.to_string()),
                    ],
                )
            })
            .unwrap_or_default()
    }
    pub(super) fn render_group_tree_members(
        &self,
        ui: &Widgets<'_>,
        row: &wire::selfreg::PolicyTreeRow,
    ) -> AnyElement {
        let policy = &row.policy;
        let mut list = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.xxs)
            .pl(gpui_kit::px(
                76. + f32::from(u16::try_from(row.depth.min(20)).unwrap_or(20)) * 20.,
            ));
        if self
            .selfreg_screen
            .selfreg
            .policies
            .group_expanded
            .contains(&policy.definition.id)
            && let Some(group) = &policy.group
        {
            for member in &group.members {
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(ui.metrics.space.s)
                        .py(ui.metrics.space.xxs)
                        .child(member.definition.name.clone())
                        .child(self.group_member_status(ui, member)),
                );
            }
        }
        list.into_any_element()
    }
    pub(super) fn group_member_status(
        &self,
        ui: &Widgets<'_>,
        member: &wire::selfreg::PolicyState,
    ) -> AnyElement {
        let date = self.selfreg_screen.selfreg.policy_date();
        let (tone, label) = if member.failed {
            (
                ChipTone::Outline,
                self.formatter.text(Msg::PolicyGroupFailed),
            )
        } else if member.frozen_on(&date) {
            (
                ChipTone::Muted,
                self.formatter.text(Msg::PolicyFreezeFrozen),
            )
        } else if member.strength > 0 {
            (
                ChipTone::Neutral,
                self.formatter.text_with(
                    Msg::PolicyStrengthenLevel,
                    &[Arg::Count.with(&member.strength.to_string())],
                ),
            )
        } else {
            let satisfied = self.selfreg_screen.selfreg.group_member_satisfied(
                member,
                self.selfreg_screen.selfreg_view.is_policy_preview(),
            );
            (
                ChipTone::Neutral,
                self.formatter.text(if satisfied {
                    Msg::SelfregSatisfied
                } else {
                    Msg::PolicyTodayPending
                }),
            )
        };
        ui.chip(tone, label).into_any_element()
    }
    pub(super) fn relight_group_member(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        member: wire::selfreg::ProtocolObjectId,
        cx: &mut Context<Self>,
    ) {
        if let Some(request_uuid) = selfreg::request_uuid() {
            let effect =
                self.selfreg_screen
                    .selfreg
                    .apply_group_relight(object, member, request_uuid);
            self.run_policy_effect(effect, cx);
        }
    }
    pub(in crate::app::shell) fn open_policy_group(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg_screen.selfreg.busy {
            return;
        }
        self.close_policy_panel();
        self.selfreg_screen.selfreg.policies.open_group();
        let input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.selfreg_screen.selfreg.policies.group_name =
                    input.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        self.selfreg_screen.selfreg_view.group_name_input = Some(input);
        cx.notify();
    }
    fn create_policy_group(&mut self, cx: &mut Context<Self>) {
        if let Some(request_uuid) = selfreg::request_uuid()
            && let Some(object) = selfreg::object_uuid()
        {
            let effect = self
                .selfreg_screen
                .selfreg
                .apply_group_create(object, request_uuid);
            self.run_policy_effect(effect, cx);
        }
    }
    pub(super) fn render_policy_group_dialog(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let input = self.selfreg_screen.selfreg_view.group_name_input.as_ref()?;
        let valid = self.selfreg_screen.selfreg.policies.group_valid();
        let enabled = valid
            && !self.selfreg_screen.selfreg.busy
            && !self.selfreg_screen.selfreg.policies.lit_today;
        let mut body = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.s)
            .child(self.formatter.text(Msg::PolicyGroupName))
            .child(
                ui.input(
                    "group-name",
                    InputOptions::default(),
                    Input::new(input)
                        .appearance(false)
                        .bordered(false)
                        .p_0()
                        .disabled(self.selfreg_screen.selfreg.busy),
                ),
            )
            .child(self.formatter.text(Msg::PolicyGroupMembers));
        body = body.child(self.render_group_member_picker(ui, cx));
        body = body.child(self.group_tolerance_stepper(ui, cx));
        if self.selfreg_screen.selfreg.policies.lit_today || !valid {
            body = body.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(
                        if self.selfreg_screen.selfreg.policies.lit_today {
                            Msg::PolicyJoinReason
                        } else {
                            Msg::PolicyGroupValid
                        },
                    )),
            );
        }
        if let Some(error) = &self.selfreg_screen.selfreg.page_error {
            body = body.child(error.code().to_string());
        }
        let actions = vec![
            ui.button(
                "group-cancel",
                Density::Standard,
                ButtonContent::Label(self.formatter.text(Msg::SelfregCancel)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.selfreg_screen.selfreg.busy {
                    this.close_policy_panel();
                    cx.notify();
                }
            })),
            ui.button_in_state(
                "group-create",
                Density::Standard,
                ButtonContent::Label(self.formatter.text(Msg::PolicyGroupCreate)),
                ButtonStyle::Accent,
                if enabled {
                    ControlState::Rest
                } else {
                    ControlState::Disabled
                },
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if enabled {
                    this.create_policy_group(cx);
                }
            })),
        ];
        Some(
            ui.dialog_smoke(ui.dialog(
                &self.formatter.text(Msg::PolicyGroupDialogTitle),
                body,
                actions,
            ))
            .into_any_element(),
        )
    }
    fn render_group_member_picker(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> gpui_kit::Div {
        let mut list = div().flex().flex_col().gap(ui.metrics.space.xs);
        for policy in self.selfreg_screen.selfreg.policies.group_candidates() {
            let id = policy.definition.id.clone();
            let checked = self
                .selfreg_screen
                .selfreg
                .policies
                .group_members
                .contains(&id);
            list = list.child(
                ui.check(
                    format!("group-member-{id}"),
                    ChoiceOptions {
                        on: checked,
                        state: if self.selfreg_screen.selfreg.busy {
                            ControlState::Disabled
                        } else {
                            ControlState::Rest
                        },
                        label: Some(&policy.definition.name),
                        ..Default::default()
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.selfreg_screen.selfreg.busy {
                        return;
                    }
                    this.selfreg_screen
                        .selfreg
                        .policies
                        .toggle_group_member(&id);
                    cx.notify();
                })),
            );
        }
        list
    }
    fn group_tolerance_stepper(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> gpui_kit::Div {
        let mut row = div().flex().items_center().gap(ui.metrics.space.s).child(
            self.formatter.text_with(
                Msg::PolicyGroupTolerance,
                &[Arg::Count.with(
                    &self
                        .selfreg_screen
                        .selfreg
                        .policies
                        .group_tolerance
                        .to_string(),
                )],
            ),
        );
        for increase in [false, true] {
            let enabled = !self.selfreg_screen.selfreg.busy
                && self
                    .selfreg_screen
                    .selfreg
                    .policies
                    .tolerance_available(increase);
            row = row.child(
                ui.button_in_state(
                    if increase {
                        "tolerance-plus"
                    } else {
                        "tolerance-minus"
                    },
                    Density::Compact,
                    ButtonContent::Label(if increase { "+" } else { "−" }.into()),
                    ButtonStyle::Standard,
                    if enabled {
                        ControlState::Rest
                    } else {
                        ControlState::Disabled
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if enabled {
                        this.selfreg_screen
                            .selfreg
                            .policies
                            .change_tolerance(increase);
                        cx.notify();
                    }
                })),
            );
        }
        row
    }
}
