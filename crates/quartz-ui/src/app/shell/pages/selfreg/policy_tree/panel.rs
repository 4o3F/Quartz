use super::*;
use crate::{
    app::{
        icons::DesignIcon,
        metrics::{Density, Ramp},
        widgets::{
            ButtonContent, ControlState, HeaderOptions, InfoBarOptions, InfoBarStyle, RampExt as _,
            Segment, SegmentOptions,
        },
    },
    layout::PanelPlacement,
};
use gpui_kit::{
    AnyElement, Div, InteractiveElement as _, IntoElement as _, ParentElement as _, Stateful,
    Styled as _, assets::IconName, div, prelude::FluentBuilder as _, px,
};

impl SelfRegScreen {
    pub(in crate::app::shell) fn open_policy_settlement(&mut self, cx: &mut Context<Self>) {
        if self.selfreg.busy || self.selfreg_view.form.is_some() {
            return;
        }
        let object = self
            .selfreg
            .settlement_policies()
            .first()
            .map(|p| p.definition.id.clone());
        if let Some(object) = object {
            self.close_policy_panel(cx);
            self.selfreg.policies.begin_settlement();
            if !self.show_policy_settlement(object, cx) {
                return;
            }
            self.evaluate_policies(cx);
            cx.notify();
        }
    }

    fn confirm_policy_settlement(&mut self, cx: &mut Context<Self>) {
        let shell = self.context.read(cx).clone();

        if !self.selfreg_write_ready(cx) {
            return;
        }
        if shell.link.is_none() {
            return;
        }
        let effect = self
            .selfreg
            .begin_policy_settlement(crate::app::shell::pages::selfreg::view::request_uuid);
        self.run_policy_effect(effect, cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn render_policy_panel(
        &self,
        ui: &Widgets<'_>,
        placement: PanelPlacement,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let shell = self.context.read(cx).clone();

        if !(shell.page == crate::app::shell::Page::SelfReg) || !self.selfreg_visible(cx) {
            return None;
        }
        let PolicyPanel::Settle(object) = self.selfreg.policies.panel.as_ref()? else {
            return None;
        };
        let early = self.selfreg.policy_early();
        let policies = self.selfreg.settlement_policies();
        if !policies
            .iter()
            .any(|policy| policy.definition.id == *object)
        {
            return None;
        }
        let date = self
            .selfreg
            .policies
            .review_day
            .as_ref()
            .map(|d| shell.formatter.month_day(d.date))
            .unwrap_or_default();
        let title = if early {
            shell.formatter.text(Msg::PolicyEarlyTitle)
        } else {
            shell
                .formatter
                .text_with(Msg::PolicySettleTitle, &[Arg::Value.with(&date)])
        };
        let subtitle = if early {
            shell.formatter.text_with(
                Msg::PolicyEarlySubtitle,
                &[
                    Arg::Value.with(&date),
                    Arg::Count.with(&policies.len().to_string()),
                ],
            )
        } else {
            shell.formatter.text_with(
                Msg::PolicySettleSubtitle,
                &[Arg::Count.with(&policies.len().to_string())],
            )
        };
        let mut content = ui.panel_content("policy-settle-scroll");
        if early {
            content = content.child(ui.info_bar(
                InfoBarOptions {
                    style: InfoBarStyle::Info,
                    title: None,
                    body: &shell.formatter.text(Msg::PolicyEarlyNotice),
                    code: None,
                    page: false,
                },
                None,
                None,
            ));
        }
        let mut first_unselected = None;
        for (index, policy) in policies.iter().enumerate() {
            if policy.group.is_none()
                && !policy.failed
                && !policy.frozen_on(
                    &self
                        .selfreg
                        .policies
                        .review_day
                        .as_ref()
                        .map(|day| day.date.to_string())
                        .unwrap_or_default(),
                )
                && !self
                    .selfreg
                    .policies
                    .settlement_results
                    .contains_key(&policy.definition.id)
                && first_unselected.is_none()
            {
                first_unselected = Some(policy.definition.name.as_str());
            }
            content = content.child(self.render_policy_settlement_row(ui, index, policy, cx));
        }
        if let Some(name) = first_unselected {
            content = content.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(
                        shell
                            .formatter
                            .text_with(Msg::PolicyUnselected, &[Arg::Name.with(name)]),
                    ),
            );
        }
        if let Some(error) = &self.selfreg.page_error {
            content = content.child(ui.info_bar(
                InfoBarOptions {
                    style: InfoBarStyle::Critical,
                    title: Some(&shell.formatter.text(Msg::SelfregPageError)),
                    body: &error.code().to_string(),
                    code: None,
                    page: false,
                },
                None,
                None,
            ));
        }
        let enabled = !self.selfreg.busy;
        let confirm = ui
            .button_in_state(
                "policy-confirm-settle",
                Density::Standard,
                ButtonContent::Label(shell.formatter.text(Msg::PolicyConfirmSettle)),
                crate::app::widgets::ButtonStyle::Accent,
                if enabled {
                    ControlState::Rest
                } else {
                    ControlState::Disabled
                },
            )
            .on_click(cx.listener(|this, _, _, cx| this.confirm_policy_settlement(cx)));
        let footer = div()
            .flex()
            .justify_end()
            .gap(ui.metrics.space.s)
            .child(
                ui.button(
                    "policy-settle-later",
                    Density::Standard,
                    ButtonContent::Label(shell.formatter.text(Msg::PolicyLater)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.selfreg.busy {
                        this.close_policy_panel(cx);
                        cx.notify();
                    }
                })),
            )
            .child(confirm)
            .into_any_element();
        let close = self.policy_panel_close(ui, cx);
        Some(
            ui.panel(
                "policy-settle-panel",
                placement,
                ui.panel_head(
                    HeaderOptions {
                        title: &title,
                        description: Some(&subtitle),
                        meta: None,
                    },
                    None,
                    None,
                    None,
                    close,
                ),
                content,
                Some(footer),
            )
            .track_focus(&self.panel_focus),
        )
    }
    fn render_policy_settlement_row(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        policy: &wire::selfreg::PolicyState,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell = self.context.read(cx).clone();

        if policy.group.is_some() {
            let id = policy.definition.id.clone();
            let mut header = div()
                .ramp(ui, Ramp::BodyStrong)
                .child(policy.definition.name.clone())
                .child(self.group_caption(policy, cx));
            if policy.group.as_ref().is_some_and(|g| {
                g.members
                    .iter()
                    .filter(|m| m.failed)
                    .fold(0_u64, |count, _| count + 1)
                    > g.tolerance
            }) {
                header = header.child(
                    ui.button(
                        ("group-over-preview", index),
                        Density::Compact,
                        ButtonContent::Label(shell.formatter.text(Msg::PolicyExtinguish)),
                    )
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.preview_extinguish(id.clone(), cx)),
                    ),
                );
            }
            return header.into_any_element();
        }
        if policy.failed {
            return div()
                .child(policy.definition.name.clone())
                .child(shell.formatter.text(Msg::PolicyGroupFailed))
                .into_any_element();
        }
        let mut row = div()
            .id(("policy-settlement-row", index))
            .flex()
            .flex_col()
            .gap(ui.metrics.space.s)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .ramp(ui, Ramp::BodyStrong)
                            .child(policy.definition.name.clone()),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(ui.palette.text_secondary)
                            .child(format!(
                                "{} · {}",
                                shell.formatter.text(kind_msg(policy.definition.kind)),
                                shell
                                    .formatter
                                    .text(evaluation_msg(&policy.definition.evaluation))
                            )),
                    ),
            );
        let date = self
            .selfreg
            .policies
            .review_day
            .as_ref()
            .map(|day| day.date.to_string())
            .unwrap_or_default();
        if policy.frozen_on(&date) {
            return row
                .child(shell.formatter.text(Msg::PolicyFreezeFrozen))
                .into_any_element();
        }
        if policy.thaw_on(&date) {
            row = row.child(shell.formatter.text(Msg::PolicyFreezeThaw));
        }
        let suggestion = self
            .selfreg
            .policies
            .suggestions
            .iter()
            .chain(
                self.selfreg
                    .review
                    .iter()
                    .flat_map(|r| &r.policies)
                    .flat_map(|p| &p.suggestions),
            )
            .find(|s| s.policy == policy.definition.id);
        if let Some(s) = suggestion {
            let unknown = s.result == wire::selfreg::PolicyCheckResult::Unknown;
            row = row.child(div().flex().child(self.policy_chip(
                ui,
                if unknown {
                    crate::app::widgets::ChipTone::Muted
                } else {
                    crate::app::widgets::ChipTone::Accent
                },
                shell.formatter.text(if unknown {
                    Msg::PolicySuggestUnknown
                } else {
                    Msg::PolicySuggestMet
                }),
                Some(if unknown {
                    DesignIcon::QuestionCircle
                } else {
                    DesignIcon::Lightbulb
                }),
            )));
            let evidence = if unknown {
                shell.formatter.text(Msg::PolicyEvidenceMissing)
            } else {
                shell.formatter.text_with(
                    self.selfreg_view
                        .suggestion_caption
                        .unwrap_or(Msg::SelfregEvidenceDuration),
                    &[Arg::Duration.with(
                        &shell
                            .formatter
                            .whole_minutes(s.evidence.duration_ms.div_ceil(60_000)),
                    )],
                )
            };
            row = row.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(evidence),
            );
        }
        let id = policy.definition.id.clone();
        let selected = self.selfreg.policies.settlement_results.get(&id).copied();
        if selected == Some(wire::selfreg::PolicyCheckResult::Unsatisfied)
            && policy.strength > 0
            && !policy.thaw_on(&date)
        {
            row = row.child(shell.formatter.text(Msg::PolicyStrengthenReset));
        }
        let control = ui.segmented_in_state(
            "policy-results",
            [
                wire::selfreg::PolicyCheckResult::Satisfied,
                wire::selfreg::PolicyCheckResult::Unsatisfied,
                wire::selfreg::PolicyCheckResult::Unknown,
            ]
            .map(|result| Segment {
                id: match result {
                    wire::selfreg::PolicyCheckResult::Satisfied => "policy-result-met",
                    wire::selfreg::PolicyCheckResult::Unsatisfied => "policy-result-unmet",
                    wire::selfreg::PolicyCheckResult::Unknown => "policy-result-unknown",
                },
                value: Some(result),
                label: shell.formatter.text(result_msg(result)),
            }),
            selected,
            SegmentOptions {
                state: if self.selfreg.busy
                    || self.selfreg.policies.settlement_completed.contains(&id)
                {
                    ControlState::Disabled
                } else {
                    ControlState::Rest
                },
                ..Default::default()
            },
            |result| {
                let id = id.clone();
                cx.listener(move |this, _, _, cx| {
                    if !this.selfreg.busy
                        && !this.selfreg.policies.settlement_completed.contains(&id)
                        && let Some(result) = result
                    {
                        this.selfreg.policies.select_result(id.clone(), result);
                        cx.notify();
                    }
                })
            },
        );
        row = row.child(control);
        if policy.member_of.is_none()
            && selected == Some(wire::selfreg::PolicyCheckResult::Unsatisfied)
            && (policy.strength == 0 || policy.thaw_on(&date))
        {
            let id = policy.definition.id.clone();
            row = row.child(
                ui.button(
                    "policy-settle-preview-extinguish",
                    Density::Standard,
                    ButtonContent::Label(shell.formatter.text(Msg::PolicyExtinguish)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.preview_extinguish(id.clone(), cx);
                    this.selfreg.policies.settlement_extinguish = true;
                })),
            );
        }
        row.into_any_element()
    }
    pub(in crate::app::shell) fn policy_panel_close(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> crate::app::widgets::Button {
        let shell = self.context.read(cx).clone();

        ui.icon_button(
            "close-policy-panel",
            Density::Standard,
            IconName::Close,
            shell.formatter.text(Msg::SelfregClose),
            ControlState::Rest,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if !this.selfreg.busy {
                if this.context.read(cx).panel
                    == Some(crate::app::shell::side_panel::SidePanel::SelfregForm)
                {
                    this.cancel_chain_form(cx);
                } else {
                    this.close_policy_panel(cx);
                    cx.notify();
                }
            }
        }))
    }
    pub(in crate::app::shell) fn render_policy_dialog(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let shell = self.context.read(cx).clone();

        if !(shell.page == crate::app::shell::Page::SelfReg) {
            return None;
        }
        if matches!(self.selfreg.policies.panel, Some(PolicyPanel::GroupCreate)) {
            return self.render_policy_group_dialog(ui, cx);
        }
        if matches!(self.selfreg.policies.panel, Some(PolicyPanel::Freeze(_))) {
            return self.render_policy_freeze_dialog(ui, cx);
        }
        let PolicyPanel::Extinguish(object) = self.selfreg.policies.panel.as_ref()? else {
            return None;
        };
        let valid = self
            .selfreg
            .policies
            .can_extinguish(object, crate::app::shell::pages::selfreg::view::now());
        let mut body = div().flex().flex_col().gap(ui.metrics.space.m).child(
            div()
                .text_color(ui.palette.text_secondary)
                .child(shell.formatter.text(Msg::PolicyExtinguishBody)),
        );
        let mut affected = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.xs)
            .p(ui.metrics.space.m)
            .rounded(ui.metrics.radius.control)
            .bg(ui.palette.fill_subtle_hover);
        let ids = self.selfreg.policies.preview_policies().unwrap_or_default();
        for (index, id) in ids.iter().enumerate() {
            if let Some(policy) = self
                .selfreg
                .policies
                .rows
                .iter()
                .find(|r| r.policy.definition.id == *id)
                .map(|r| &r.policy)
            {
                affected = affected.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(ui.metrics.space.s)
                        .pl(px(if index == 0 { 0. } else { 28. }))
                        .when(index == 0, |row| {
                            row.child(ui.design_icon(
                                DesignIcon::TreeDeciduous,
                                Density::Standard,
                                ui.palette.text_primary,
                            ))
                        })
                        .child(div().flex_1().child(policy.definition.name.clone()))
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_secondary)
                                .child(format!(
                                    "{} {}",
                                    policy.internalized_days,
                                    shell.formatter.text(Msg::PolicyDays)
                                )),
                        ),
                );
                if let Some(group) = &policy.group {
                    for member in &group.members {
                        affected = affected.child(self.render_group_return_member(ui, member, cx));
                    }
                }
            }
        }
        body = body.child(affected);
        if valid {
            let time = self
                .selfreg
                .policies
                .preview_requested_at()
                .map(|at| self.deadline_time(at, cx))
                .unwrap_or_default();
            body = body.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_tertiary)
                    .child(
                        shell
                            .formatter
                            .text_with(Msg::PolicyPreviewTime, &[Arg::Value.with(&time)]),
                    ),
            );
        } else if !self.selfreg.busy {
            body = body.child(ui.info_bar(
                InfoBarOptions {
                    style: InfoBarStyle::Caution,
                    title: None,
                    body: &shell.formatter.text(Msg::PolicyExpired),
                    code: None,
                    page: false,
                },
                None,
                None,
            ));
        }
        let object = object.clone();
        let label = if valid {
            shell.formatter.text_with(
                Msg::PolicyExtinguishCount,
                &[Arg::Count.with(&ids.len().to_string())],
            )
        } else {
            shell.formatter.text(Msg::AdjudicatePreviewAgain)
        };
        let primary = ui
            .accent_button(
                "policy-confirm-extinguish",
                Density::Standard,
                ButtonContent::Label(label),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if valid {
                    if let Some(write) = crate::app::shell::pages::selfreg::view::request_uuid()
                        .and_then(|uuid| {
                            this.extinguish_write(
                                uuid,
                                crate::app::shell::pages::selfreg::view::now(),
                                cx,
                            )
                        })
                    {
                        this.run_selfreg_write(write, cx);
                    }
                } else {
                    this.preview_extinguish(object.clone(), cx);
                }
            }));
        let actions = vec![
            ui.button(
                "policy-cancel-extinguish",
                Density::Standard,
                ButtonContent::Label(shell.formatter.text(Msg::SelfregCancel)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.selfreg.busy {
                    this.close_policy_panel(cx);
                    cx.notify();
                }
            })),
            primary,
        ];
        Some(
            ui.dialog_smoke(ui.dialog(
                &shell.formatter.text(Msg::PolicyExtinguishTitle),
                body,
                actions,
            ))
            .into_any_element(),
        )
    }
}
