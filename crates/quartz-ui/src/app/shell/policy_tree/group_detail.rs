use super::*;
use crate::app::{
    metrics::{Density, Ramp},
    widgets::{ButtonContent, ButtonStyle, ChipTone, ControlState, RampExt as _},
};
use gpui_kit::{
    AnyElement, IntoElement as _, ParentElement as _, Styled as _, assets::IconName, div,
    prelude::FluentBuilder as _, px,
};

impl AppShell {
    pub(super) fn render_policy_node_chevron(
        &self,
        ui: &Widgets<'_>,
        row: &wire::selfreg::PolicyTreeRow,
        cx: &Context<Self>,
    ) -> AnyElement {
        let policy = &row.policy;
        if policy.group.is_some() {
            let id = policy.definition.id.clone();
            let expanded = self
                .selfreg_screen
                .selfreg_view
                .group_expanded
                .contains(&id);
            return ui
                .icon_button(
                    format!("group-toggle-{id}"),
                    Density::Compact,
                    if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    },
                    self.formatter.text(if expanded {
                        Msg::PolicyGroupCollapse
                    } else {
                        Msg::PolicyGroupExpand
                    }),
                    ControlState::Rest,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.selfreg_screen.selfreg_view.group_expanded.remove(&id) {
                        this.selfreg_screen
                            .selfreg_view
                            .group_expanded
                            .insert(id.clone());
                    }
                    cx.stop_propagation();
                    cx.notify();
                }))
                .into_any_element();
        }
        div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(24.))
            .h(px(24.))
            .flex_shrink_0()
            .when(
                self.selfreg_screen
                    .selfreg_view
                    .policies
                    .rows
                    .iter()
                    .any(|r| r.policy.parent.as_ref() == Some(&policy.definition.id)),
                |d| {
                    d.child(ui.icon(
                        IconName::ChevronDown,
                        Density::Compact,
                        ui.palette.text_secondary,
                    ))
                },
            )
            .into_any_element()
    }
    pub(super) fn render_policy_group_detail(
        &self,
        ui: &Widgets<'_>,
        policy: &wire::selfreg::PolicyState,
        cx: &Context<Self>,
    ) -> AnyElement {
        let object = policy.definition.id.clone();
        let head =
            div()
                .flex()
                .items_start()
                .gap(ui.metrics.space.m)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(ui.metrics.space.xs)
                        .child(
                            div()
                                .ramp(ui, Ramp::Subtitle)
                                .child(policy.definition.name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(ui.metrics.space.s)
                                .child(ui.chip(
                                    ChipTone::Neutral,
                                    self.formatter.text(Msg::PolicyGroupType),
                                ))
                                .child(ui.chip(ChipTone::Neutral, self.group_caption(policy))),
                        ),
                )
                .child(
                    ui.button(
                        "group-extinguish",
                        Density::Standard,
                        ButtonContent::Label(self.formatter.text(Msg::PolicyExtinguish)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.preview_extinguish(object.clone(), cx)
                    })),
                );
        let mut card = ui
            .card()
            .flex()
            .flex_col()
            .gap(ui.metrics.rhythm.card_inner_gap)
            .p(ui.metrics.rhythm.card_padding)
            .child(head)
            .child(self.render_policy_stats(ui, policy))
            .child(self.render_group_detail_members(ui, policy, cx));
        if self.selfreg_screen.selfreg_view.is_policy_preview()
            || self.selfreg_screen.selfreg_view.policies.history.is_some()
        {
            card = card.child(self.render_policy_history(ui, policy));
        }
        card.into_any_element()
    }
    fn render_group_detail_members(
        &self,
        ui: &Widgets<'_>,
        policy: &wire::selfreg::PolicyState,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(group) = &policy.group else {
            return div().into_any_element();
        };
        let mut section = div().flex().flex_col().gap(ui.metrics.space.s).child(
            div()
                .ramp(ui, Ramp::BodyStrong)
                .child(self.formatter.text(Msg::PolicyGroupMemberTitle)),
        );
        for member in &group.members {
            section = section.child(self.render_group_detail_member(
                ui,
                &policy.definition.id,
                member,
                cx,
            ));
        }
        if self.selfreg_screen.selfreg_view.policies.lit_today
            && group.members.iter().any(|member| member.failed)
        {
            section = section.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::PolicyJoinReason)),
            );
        }
        section.into_any_element()
    }
    fn render_group_detail_member(
        &self,
        ui: &Widgets<'_>,
        group: &wire::selfreg::ProtocolObjectId,
        member: &wire::selfreg::PolicyState,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut row = div().flex().items_center().gap(ui.metrics.space.m).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .gap(ui.metrics.space.xxs)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(ui.metrics.space.s)
                        .child(member.definition.name.clone())
                        .child(self.group_member_status(ui, member)),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(self.formatter.text_with(
                            Msg::PolicyGroupDays,
                            &[Arg::Count.with(&member.internalized_days.to_string())],
                        )),
                ),
        );
        if member.failed {
            let group = group.clone();
            let member = member.definition.id.clone();
            let enabled = !self.selfreg_screen.selfreg_view.policies.lit_today
                && !self.selfreg_screen.selfreg_view.busy;
            row = row.child(
                ui.button_in_state(
                    format!("group-relight-{member}"),
                    Density::Compact,
                    ButtonContent::Label(self.formatter.text(Msg::PolicyGroupRelight)),
                    ButtonStyle::Standard,
                    if enabled {
                        ControlState::Rest
                    } else {
                        ControlState::Disabled
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if enabled {
                        this.relight_group_member(group.clone(), member.clone(), cx);
                    }
                })),
            );
        }
        row.into_any_element()
    }
    pub(super) fn render_group_return_member(
        &self,
        ui: &Widgets<'_>,
        member: &wire::selfreg::PolicyState,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(ui.metrics.space.m)
            .pl(px(28.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .child(member.definition.name.clone())
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(ui.palette.text_secondary)
                            .child(self.formatter.text(Msg::PolicyGroupReturn)),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text_with(
                        Msg::PolicyGroupDays,
                        &[Arg::Count.with(&member.internalized_days.to_string())],
                    )),
            )
            .into_any_element()
    }
}
