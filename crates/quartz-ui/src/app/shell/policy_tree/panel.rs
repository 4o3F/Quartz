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

impl AppShell {
    pub(super) fn open_policy_settlement(&mut self, cx: &mut Context<Self>) {
        if self.selfreg_screen.selfreg.busy || self.selfreg_screen.selfreg_view.form.is_some() {
            return;
        }
        let object = self
            .selfreg_screen
            .selfreg
            .settlement_policies()
            .first()
            .map(|p| p.definition.id.clone());
        if let Some(object) = object {
            self.close_policy_panel();
            self.selfreg_screen.selfreg.policies.begin_settlement();
            if !self.show_policy_settlement(object) {
                return;
            }
            self.evaluate_policies(cx);
            cx.notify();
        }
    }

    fn confirm_policy_settlement(&mut self, cx: &mut Context<Self>) {
        if !self.selfreg_write_ready() {
            return;
        }
        if self.live.is_none() {
            return;
        }
        let effect = self
            .selfreg_screen
            .selfreg
            .begin_policy_settlement(selfreg::request_uuid);
        self.run_policy_effect(effect, cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn render_policy_panel(
        &self,
        ui: &Widgets<'_>,
        placement: PanelPlacement,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if self.page != super::super::Page::SelfReg || !self.selfreg_visible() {
            return None;
        }
        let PolicyPanel::Settle(object) = self.selfreg_screen.selfreg.policies.panel.as_ref()?
        else {
            return None;
        };
        let early = self.selfreg_screen.selfreg.policy_early();
        let policies = self.selfreg_screen.selfreg.settlement_policies();
        if !policies
            .iter()
            .any(|policy| policy.definition.id == *object)
        {
            return None;
        }
        let date = self
            .selfreg_screen
            .selfreg
            .policies
            .review_day
            .as_ref()
            .map(|d| self.formatter.month_day(d.date))
            .unwrap_or_default();
        let title = if early {
            self.formatter.text(Msg::PolicyEarlyTitle)
        } else {
            self.formatter
                .text_with(Msg::PolicySettleTitle, &[Arg::Value.with(&date)])
        };
        let subtitle = if early {
            self.formatter.text_with(
                Msg::PolicyEarlySubtitle,
                &[
                    Arg::Value.with(&date),
                    Arg::Count.with(&policies.len().to_string()),
                ],
            )
        } else {
            self.formatter.text_with(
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
                    body: &self.formatter.text(Msg::PolicyEarlyNotice),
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
                        .selfreg_screen
                        .selfreg
                        .policies
                        .review_day
                        .as_ref()
                        .map(|day| day.date.to_string())
                        .unwrap_or_default(),
                )
                && !self
                    .selfreg_screen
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
                        self.formatter
                            .text_with(Msg::PolicyUnselected, &[Arg::Name.with(name)]),
                    ),
            );
        }
        if let Some(error) = &self.selfreg_screen.selfreg.page_error {
            content = content.child(ui.info_bar(
                InfoBarOptions {
                    style: InfoBarStyle::Critical,
                    title: Some(&self.formatter.text(Msg::SelfregPageError)),
                    body: &error.code().to_string(),
                    code: None,
                    page: false,
                },
                None,
                None,
            ));
        }
        let enabled = !self.selfreg_screen.selfreg.busy;
        let confirm = ui
            .button_in_state(
                "policy-confirm-settle",
                Density::Standard,
                ButtonContent::Label(self.formatter.text(Msg::PolicyConfirmSettle)),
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
                    ButtonContent::Label(self.formatter.text(Msg::PolicyLater)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.selfreg_screen.selfreg.busy {
                        this.close_policy_panel();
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
        if policy.group.is_some() {
            let id = policy.definition.id.clone();
            let mut header = div()
                .ramp(ui, Ramp::BodyStrong)
                .child(policy.definition.name.clone())
                .child(self.group_caption(policy));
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
                        ButtonContent::Label(self.formatter.text(Msg::PolicyExtinguish)),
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
                .child(self.formatter.text(Msg::PolicyGroupFailed))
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
                                self.formatter.text(kind_msg(policy.definition.kind)),
                                self.formatter
                                    .text(evaluation_msg(&policy.definition.evaluation))
                            )),
                    ),
            );
        let date = self
            .selfreg_screen
            .selfreg
            .policies
            .review_day
            .as_ref()
            .map(|day| day.date.to_string())
            .unwrap_or_default();
        if policy.frozen_on(&date) {
            return row
                .child(self.formatter.text(Msg::PolicyFreezeFrozen))
                .into_any_element();
        }
        if policy.thaw_on(&date) {
            row = row.child(self.formatter.text(Msg::PolicyFreezeThaw));
        }
        let suggestion = self
            .selfreg_screen
            .selfreg
            .policies
            .suggestions
            .iter()
            .chain(
                self.selfreg_screen
                    .selfreg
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
                self.formatter.text(if unknown {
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
                self.formatter.text(Msg::PolicyEvidenceMissing)
            } else {
                self.formatter.text_with(
                    if self.selfreg_screen.selfreg_view.is_policy_preview() {
                        Msg::PolicyEvidence
                    } else {
                        Msg::SelfregEvidenceDuration
                    },
                    &[Arg::Duration.with(
                        &self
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
        let selected = self
            .selfreg_screen
            .selfreg
            .policies
            .settlement_results
            .get(&id)
            .copied();
        if selected == Some(wire::selfreg::PolicyCheckResult::Unsatisfied)
            && policy.strength > 0
            && !policy.thaw_on(&date)
        {
            row = row.child(self.formatter.text(Msg::PolicyStrengthenReset));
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
                label: self.formatter.text(result_msg(result)),
            }),
            selected,
            SegmentOptions {
                state: if self.selfreg_screen.selfreg.busy
                    || self
                        .selfreg_screen
                        .selfreg
                        .policies
                        .settlement_completed
                        .contains(&id)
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
                    if !this.selfreg_screen.selfreg.busy
                        && !this
                            .selfreg_screen
                            .selfreg
                            .policies
                            .settlement_completed
                            .contains(&id)
                        && let Some(result) = result
                    {
                        this.selfreg_screen
                            .selfreg
                            .policies
                            .select_result(id.clone(), result);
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
                    ButtonContent::Label(self.formatter.text(Msg::PolicyExtinguish)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.preview_extinguish(id.clone(), cx);
                    this.selfreg_screen.selfreg.policies.settlement_extinguish = true;
                })),
            );
        }
        row.into_any_element()
    }
    pub(super) fn policy_panel_close(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> crate::app::widgets::Button {
        ui.icon_button(
            "close-policy-panel",
            Density::Standard,
            IconName::Close,
            self.formatter.text(Msg::SelfregClose),
            ControlState::Rest,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if !this.selfreg_screen.selfreg.busy {
                if this.side_panel == Some(super::super::side_panel::SidePanel::SelfregForm) {
                    this.cancel_chain_form(cx);
                } else {
                    this.close_policy_panel();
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
        if self.page != super::super::Page::SelfReg {
            return None;
        }
        if matches!(
            self.selfreg_screen.selfreg.policies.panel,
            Some(PolicyPanel::GroupCreate)
        ) {
            return self.render_policy_group_dialog(ui, cx);
        }
        if matches!(
            self.selfreg_screen.selfreg.policies.panel,
            Some(PolicyPanel::Freeze(_))
        ) {
            return self.render_policy_freeze_dialog(ui, cx);
        }
        let PolicyPanel::Extinguish(object) =
            self.selfreg_screen.selfreg.policies.panel.as_ref()?
        else {
            return None;
        };
        let valid = self
            .selfreg_screen
            .selfreg
            .policies
            .can_extinguish(object, selfreg::now());
        let mut body = div().flex().flex_col().gap(ui.metrics.space.m).child(
            div()
                .text_color(ui.palette.text_secondary)
                .child(self.formatter.text(Msg::PolicyExtinguishBody)),
        );
        let mut affected = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.xs)
            .p(ui.metrics.space.m)
            .rounded(ui.metrics.radius.control)
            .bg(ui.palette.fill_subtle_hover);
        let ids = self
            .selfreg_screen
            .selfreg
            .policies
            .preview_policies()
            .unwrap_or_default();
        for (index, id) in ids.iter().enumerate() {
            if let Some(policy) = self
                .selfreg_screen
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
                                    self.formatter.text(Msg::PolicyDays)
                                )),
                        ),
                );
                if let Some(group) = &policy.group {
                    for member in &group.members {
                        affected = affected.child(self.render_group_return_member(ui, member));
                    }
                }
            }
        }
        body = body.child(affected);
        if valid {
            let time = self
                .selfreg_screen
                .selfreg
                .policies
                .preview_requested_at()
                .map(|at| self.deadline_time(at))
                .unwrap_or_default();
            #[cfg(feature = "preview")]
            let time = if self.selfreg_screen.selfreg_view.is_policy_preview() {
                "21:14".to_owned()
            } else {
                time
            };
            body = body.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_tertiary)
                    .child(
                        self.formatter
                            .text_with(Msg::PolicyPreviewTime, &[Arg::Value.with(&time)]),
                    ),
            );
        } else if !self.selfreg_screen.selfreg.busy {
            body = body.child(ui.info_bar(
                InfoBarOptions {
                    style: InfoBarStyle::Caution,
                    title: None,
                    body: &self.formatter.text(Msg::PolicyExpired),
                    code: None,
                    page: false,
                },
                None,
                None,
            ));
        }
        let object = object.clone();
        let label = if valid {
            self.formatter.text_with(
                Msg::PolicyExtinguishCount,
                &[Arg::Count.with(&ids.len().to_string())],
            )
        } else {
            self.formatter.text(Msg::AdjudicatePreviewAgain)
        };
        let primary = ui
            .accent_button(
                "policy-confirm-extinguish",
                Density::Standard,
                ButtonContent::Label(label),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if valid {
                    if let Some(write) = selfreg::request_uuid()
                        .and_then(|uuid| this.extinguish_write(uuid, selfreg::now()))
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
                ButtonContent::Label(self.formatter.text(Msg::SelfregCancel)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.selfreg_screen.selfreg.busy {
                    this.close_policy_panel();
                    cx.notify();
                }
            })),
            primary,
        ];
        Some(
            ui.dialog_smoke(ui.dialog(
                &self.formatter.text(Msg::PolicyExtinguishTitle),
                body,
                actions,
            ))
            .into_any_element(),
        )
    }
}
