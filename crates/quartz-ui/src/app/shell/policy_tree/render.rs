use super::*;
use crate::app::icons::DesignIcon;
use crate::app::shell::Frame;
use crate::app::widgets::CompactPane;
use crate::app::{
    metrics::{Density, Ramp},
    widgets::{
        ButtonContent, CardOptions, ChipTone, ControlState, EmptyOptions, InfoBarOptions,
        InfoBarStyle, RampExt as _,
    },
};
use gpui_kit::{
    AnyElement, Div, InteractiveElement as _, IntoElement as _, MouseButton, ParentElement as _,
    PathBuilder, StatefulInteractiveElement as _, Styled as _, assets::IconName, canvas, div,
    point, prelude::FluentBuilder as _, px,
};

impl AppShell {
    pub(in crate::app::shell) fn render_policy_page(
        &self,
        ui: &Widgets<'_>,
        head: AnyElement,
        frame: &Frame<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut banners = div().flex().flex_col().gap(ui.metrics.space.s);
        let mut has_banners = false;
        if self.selfreg_screen.selfreg_view.error.is_some()
            || self.selfreg_screen.selfreg.conflicted
        {
            has_banners = true;
            let title = self
                .formatter
                .text(if self.selfreg_screen.selfreg.conflicted {
                    Msg::FocusStateChanged
                } else {
                    Msg::FocusLoadFailure
                });
            banners = banners.child(
                ui.info_bar(
                    InfoBarOptions {
                        style: if self.selfreg_screen.selfreg.conflicted {
                            InfoBarStyle::Caution
                        } else {
                            InfoBarStyle::Critical
                        },
                        title: Some(&title),
                        body: &self.formatter.text(Msg::SettingsLoadFailedMessage),
                        code: None,
                        page: true,
                    },
                    Some(
                        self.selfreg_button(ui, "policy-retry", Msg::SelfregRetry)
                            .on_click(cx.listener(|this, _, _, cx| this.open_selfreg_page(cx)))
                            .into_any_element(),
                    ),
                    None,
                ),
            );
        }
        if !self.selfreg_screen.selfreg_view.policies.rows.is_empty() {
            has_banners = true;
            banners = banners.child(self.render_policy_banner(ui));
        }
        let mut page = ui.dashboard_page(head, has_banners.then(|| banners.into_any_element()));
        if !self.selfreg_visible() {
            page = page.child(self.formatter.text(Msg::SelfregPageDisabled));
        } else if self.selfreg_screen.selfreg_view.loading
            && self.selfreg_screen.selfreg_view.loaded_version.is_none()
        {
            page = page.child(
                ui.card()
                    .p(ui.metrics.rhythm.card_padding)
                    .child(ui.skeleton(px(240.), px(120.))),
            );
        } else {
            page = page.child(self.render_policy_tree(ui, frame, cx));
        }
        div()
            .id("policy-scroll")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .overflow_y_scroll()
            .overflow_x_hidden()
            .child(page)
            .into_any_element()
    }
    pub(in crate::app::shell) fn render_policy_head_action(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Div {
        div().child(
            ui.accent_button(
                "policy-open-settle",
                Density::Standard,
                ButtonContent::Label(self.formatter.text(if self.selfreg_screen.policy_early() {
                    Msg::PolicyEarlySettle
                } else {
                    Msg::SelfregSettle
                })),
            )
            .on_click(cx.listener(|this, _, _, cx| this.open_policy_settlement(cx))),
        )
    }
    pub(in crate::app::shell) fn render_policy_banner(&self, ui: &Widgets<'_>) -> Div {
        let lit = self.selfreg_screen.selfreg_view.policies.lit_today;
        let live_lit = self
            .selfreg_screen
            .selfreg
            .snapshot
            .as_ref()
            .and_then(|snapshot| {
                self.selfreg_screen
                    .selfreg_view
                    .policies
                    .rows
                    .iter()
                    .map(|row| &row.policy)
                    .chain(self.selfreg_screen.selfreg_view.policies.library.iter())
                    .find(|policy| {
                        self.selfreg_screen
                            .selfreg_view
                            .policies
                            .latest_activation(&policy.definition.id)
                            .is_some_and(|event| {
                                event.logical_day.date == snapshot.logical_day.date
                            })
                    })
            });
        let name = if lit && !self.selfreg_screen.selfreg_view.is_policy_preview() {
            live_lit.map(|policy| policy.definition.name.as_str())
        } else if lit {
            self.selfreg_screen
                .selfreg_view
                .policies
                .rows
                .last()
                .map(|r| r.policy.definition.name.as_str())
        } else {
            self.selfreg_screen
                .policy_parent()
                .map(|p| p.definition.name.as_str())
        }
        .unwrap_or("");
        div().child(ui.info_bar(
            InfoBarOptions {
                style: if lit {
                    InfoBarStyle::Neutral
                } else {
                    InfoBarStyle::Info
                },
                title: Some(&self.formatter.text(if lit {
                    Msg::PolicyLitTitle
                } else {
                    Msg::PolicyNotLitTitle
                })),
                body: &if lit && name.is_empty() {
                    self.formatter.text(Msg::PolicyLitBodyUnknown)
                } else if !lit && self.selfreg_screen.policy_parent().is_none() {
                    self.formatter.text(Msg::PolicyNotLitRootBody)
                } else {
                    self.formatter.text_with(
                        if lit {
                            Msg::PolicyLitBody
                        } else {
                            Msg::PolicyNotLitBody
                        },
                        &[Arg::Name.with(name)],
                    )
                },
                code: None,
                page: true,
            },
            None,
            None,
        ))
    }

    pub(in crate::app::shell) fn render_policy_tree(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        cx: &Context<Self>,
    ) -> Div {
        let library = self.render_policy_library(ui, cx);
        if self.selfreg_screen.selfreg_view.policies.rows.is_empty() {
            let empty = ui.card().p(ui.metrics.rhythm.card_padding).child(ui.empty(
                EmptyOptions {
                    title: &self.formatter.text(Msg::PolicyEmptyTitle),
                    description: Some(&self.formatter.text(Msg::PolicyEmptyBody)),
                    compact: true,
                },
                ui.design_icon(
                    DesignIcon::TreeDeciduous,
                    Density::Standard,
                    ui.palette.text_secondary,
                ),
                None,
            ));
            return div()
                .flex()
                .flex_col()
                .gap(ui.metrics.rhythm.card_gap)
                .child(empty)
                .child(library);
        }
        ui.master_detail_region_with_width(
            380.,
            frame.arrangement,
            CompactPane::Master,
            div()
                .flex()
                .flex_col()
                .gap(ui.metrics.rhythm.card_gap)
                .child(self.render_lit_policies(ui, cx))
                .child(library),
            self.render_policy_detail(ui, cx),
        )
    }
    fn policy_metadata(&self, policy: &wire::selfreg::PolicyState) -> String {
        if let Some(group) = &policy.group {
            return self.formatter.text_with(
                Msg::PolicyGroupMeta,
                &[
                    Arg::Count.with(&group.members.len().to_string()),
                    Arg::Value.with(&policy.internalized_days.to_string()),
                ],
            );
        }
        self.formatter.text_with(
            Msg::PolicyMeta,
            &[
                Arg::Value.with(&format!(
                    "{} · {}",
                    self.formatter.text(kind_msg(policy.definition.kind)),
                    self.formatter.text(match policy.definition.evaluation {
                        wire::selfreg::PolicyEvaluationModeView::Manual => Msg::SelfregManual,
                        _ => Msg::SelfregAutomatic,
                    })
                )),
                Arg::Count.with(&policy.internalized_days.to_string()),
            ],
        )
    }
    fn render_lit_policies(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> AnyElement {
        let count = self
            .selfreg_screen
            .selfreg_view
            .policies
            .rows
            .len()
            .to_string();
        let description = if let Some(parent) = self.selfreg_screen.policy_parent() {
            self.formatter.text_with(
                Msg::PolicyTreeSummary,
                &[
                    Arg::Count.with(&count),
                    Arg::Name.with(&parent.definition.name),
                ],
            )
        } else {
            self.formatter
                .text_with(Msg::PolicyTreeRootSummary, &[Arg::Count.with(&count)])
        };
        let mut list = div()
            .flex()
            .flex_col()
            .px(ui.metrics.space.s)
            .pb(ui.metrics.space.s);
        for (index, row) in self
            .selfreg_screen
            .selfreg_view
            .policies
            .rows
            .iter()
            .enumerate()
        {
            list = list.child(self.render_policy_node(ui, index, row, cx));
            if row.policy.group.is_some() {
                list = list.child(self.render_group_tree_members(ui, row));
            }
        }
        ui.card_with(
            "policy-lit-card",
            CardOptions {
                title: Some(&self.formatter.text(Msg::PolicyLit)),
                description: Some(&description),
                list: true,
                ..Default::default()
            },
            None,
        )
        .child(list)
        .into_any_element()
    }
    fn render_policy_node(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        row: &wire::selfreg::PolicyTreeRow,
        cx: &Context<Self>,
    ) -> AnyElement {
        let policy = &row.policy;
        let selected = self
            .selfreg_screen
            .selfreg_view
            .tree_selected
            .as_ref()
            .or(self.selfreg_screen.selfreg_view.parent.as_ref())
            == Some(&policy.definition.id);
        let parent =
            self.selfreg_screen.selfreg_view.parent.as_ref() == Some(&policy.definition.id);
        let mut title = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(ui.metrics.space.s)
            .when(policy.group.is_some(), |title| {
                title.child(ui.design_icon(
                    DesignIcon::Branch,
                    Density::Compact,
                    ui.palette.text_secondary,
                ))
            })
            .child(policy.definition.name.clone());
        if parent {
            title = title.child(self.policy_chip(
                ui,
                ChipTone::Neutral,
                self.formatter.text(Msg::PolicyParent),
                Some(DesignIcon::Branch),
            ));
        }
        let lit_today = self
            .selfreg_screen
            .selfreg_view
            .policies
            .latest_activation(&policy.definition.id)
            .zip(self.selfreg_screen.selfreg.snapshot.as_ref())
            .is_some_and(|(event, snapshot)| event.logical_day.date == snapshot.logical_day.date);
        if self.selfreg_screen.selfreg_view.policies.lit_today
            && (lit_today
                || self.selfreg_screen.selfreg_view.is_policy_preview()
                    && index + 1 == self.selfreg_screen.selfreg_view.policies.rows.len())
        {
            title =
                title.child(ui.chip(ChipTone::Accent, self.formatter.text(Msg::PolicyTodayLit)));
        }
        title = title.child(self.policy_protection_chips(ui, policy));
        let today = self.policy_today_chip(ui, policy);
        let text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .gap(ui.metrics.space.xxs)
            .child(title)
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.policy_metadata(policy)),
            )
            .when(policy.group.is_none(), |text| {
                text.child(div().flex().child(today))
            });
        let id = policy.definition.id.clone();
        let menu_id = id.clone();
        div()
            .id(("policy-node", index))
            .relative()
            .flex()
            .items_start()
            .w_full()
            .min_w(px(0.))
            .gap(ui.metrics.space.s)
            .pl(px(4.
                + f32::from(u16::try_from(row.depth.min(20)).unwrap_or(20))
                    * 20.))
            .pr(ui.metrics.space.s)
            .py(px(6.))
            .rounded(ui.metrics.radius.control)
            .cursor_pointer()
            .hover(|s| s.bg(ui.palette.fill_subtle_hover))
            .when(selected, |node| {
                node.bg(ui.palette.fill_subtle_hover).child(
                    div()
                        .absolute()
                        .left_0()
                        .top_1_2()
                        .mt(px(-8.))
                        .w(px(3.))
                        .h(px(16.))
                        .rounded(px(2.))
                        .bg(ui.palette.accent_fill),
                )
            })
            .child(self.render_policy_node_chevron(ui, row, cx))
            .child(text.into_any_element())
            .children(
                (self.selfreg_screen.selfreg_view.menu.as_ref() == Some(&policy.definition.id))
                    .then(|| self.render_policy_node_menu(ui, &policy.definition.id, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| {
                    this.selfreg_screen.selfreg_view.menu = Some(menu_id.clone());
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selfreg_screen.selfreg_view.tree_selected = Some(id.clone());
                this.selfreg_screen.selfreg_view.menu = None;
                cx.notify();
            }))
            .into_any_element()
    }
    fn render_policy_node_menu(
        &self,
        ui: &Widgets<'_>,
        object: &wire::selfreg::ProtocolObjectId,
        cx: &Context<Self>,
    ) -> AnyElement {
        let edit = object.clone();
        let parent = object.clone();
        div()
            .absolute()
            .top(px(32.))
            .right(ui.metrics.space.s)
            .w(px(200.))
            .p(ui.metrics.space.xs)
            .flex()
            .flex_col()
            .bg(ui.palette.bg_flyout)
            .rounded(ui.metrics.radius.overlay)
            .border_1()
            .border_color(ui.palette.stroke_surface)
            .shadow(ui.shadows(&ui.metrics.shadow.overlay))
            .child(
                self.selfreg_button(ui, "policy-menu-edit", Msg::SelfregEdit)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.selfreg_screen.selfreg_view.menu = None;
                        this.edit_policy(Some(&edit), window, cx);
                    })),
            )
            .child(
                self.selfreg_button(ui, "policy-menu-parent", Msg::SelfregParent)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selfreg_screen.selfreg_view.parent = Some(parent.clone());
                        this.selfreg_screen.selfreg_view.menu = None;
                        cx.notify();
                    })),
            )
            .child(
                self.selfreg_button(ui, "policy-menu-root", Msg::PolicyRoot)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selfreg_screen.selfreg_view.parent = None;
                        this.selfreg_screen.selfreg_view.menu = None;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
    fn policy_today_chip(
        &self,
        ui: &Widgets<'_>,
        policy: &wire::selfreg::PolicyState,
    ) -> AnyElement {
        if let Some(day) = &self.selfreg_screen.selfreg_view.review_day {
            if policy.frozen_on(&day.date.to_string()) {
                return ui
                    .chip(
                        ChipTone::Muted,
                        self.formatter.text(Msg::PolicyFreezeFrozen),
                    )
                    .into_any_element();
            }
            if self
                .selfreg_screen
                .selfreg
                .review
                .as_ref()
                .is_some_and(|r| {
                    r.policies
                        .iter()
                        .any(|p| p.policy.definition.id == policy.definition.id && p.strength_reset)
                })
                || self
                    .selfreg_screen
                    .selfreg_view
                    .policies
                    .history
                    .as_ref()
                    .is_some_and(|h| {
                        h.events.iter().any(|e| {
                            e.object == policy.definition.id
                                && e.payload.kind()
                                    == wire::selfreg::SelfregEventKind::PolicyStrengthReset
                                && e.logical_day.date == day.date
                        })
                    })
            {
                return ui
                    .chip(
                        ChipTone::Neutral,
                        self.formatter.text(Msg::PolicyStrengthenReset),
                    )
                    .into_any_element();
            }
        }
        let review_result = self
            .selfreg_screen
            .selfreg
            .review
            .as_ref()
            .and_then(|r| {
                r.policies
                    .iter()
                    .find(|p| p.policy.definition.id == policy.definition.id)
            })
            .map(|p| p.result);
        let result = if self.selfreg_screen.selfreg_view.policies.history.is_some() {
            self.selfreg_screen
                .selfreg
                .snapshot
                .as_ref()
                .and_then(|snapshot| {
                    self.selfreg_screen
                        .selfreg_view
                        .policies
                        .result_on(&policy.definition.id, snapshot.logical_day.date)
                })
        } else {
            review_result
        };
        let suggestion = self
            .selfreg_screen
            .selfreg_view
            .policies
            .suggestions
            .iter()
            .find(|s| s.policy == policy.definition.id);
        let (tone, label, icon) = if suggestion
            .is_some_and(|s| s.result == wire::selfreg::PolicyCheckResult::Satisfied)
        {
            (
                ChipTone::Accent,
                Msg::PolicyTodaySuggest,
                DesignIcon::Lightbulb,
            )
        } else {
            match result {
                Some(wire::selfreg::PolicyCheckResult::Satisfied) => {
                    (ChipTone::Neutral, Msg::PolicyTodayMet, DesignIcon::Circle)
                }
                Some(wire::selfreg::PolicyCheckResult::Unknown)
                    if suggestion.is_some()
                        || !self.selfreg_screen.selfreg_view.is_policy_preview() =>
                {
                    (
                        ChipTone::Muted,
                        Msg::SelfregUnknown,
                        DesignIcon::QuestionCircle,
                    )
                }
                Some(wire::selfreg::PolicyCheckResult::Unsatisfied) => (
                    ChipTone::Outline,
                    Msg::SelfregUnsatisfied,
                    DesignIcon::Circle,
                ),
                None | Some(wire::selfreg::PolicyCheckResult::Unknown) => (
                    ChipTone::Outline,
                    Msg::PolicyTodayPending,
                    DesignIcon::Circle,
                ),
            }
        };
        if label == Msg::PolicyTodayMet {
            ui.chip(tone, "")
                .child(
                    ui.icon(
                        IconName::CircleCheck,
                        Density::Compact,
                        ui.palette.text_secondary,
                    )
                    .size(px(12.)),
                )
                .child(self.formatter.text(label))
                .into_any_element()
        } else {
            self.policy_chip(ui, tone, self.formatter.text(label), Some(icon))
                .into_any_element()
        }
    }
    fn render_policy_library(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> AnyElement {
        let new = ui
            .button(
                "new-policy",
                Density::Compact,
                ButtonContent::IconLabel(
                    IconName::Plus,
                    self.formatter.text(Msg::SelfregNewPolicy),
                ),
            )
            .on_click(cx.listener(|this, _, window, cx| this.edit_policy(None, window, cx)));
        let mut list = div()
            .flex()
            .flex_col()
            .px(ui.metrics.space.s)
            .pb(ui.metrics.space.s);
        for (index, policy) in self
            .selfreg_screen
            .selfreg_view
            .policies
            .library
            .iter()
            .filter(|p| !p.lit && !p.archived)
            .enumerate()
        {
            let content = ButtonContent::Label(String::new());
            let enabled = self.selfreg_screen.selfreg_view.policies.can_light()
                && (self.selfreg_write_ready()
                    || self.selfreg_screen.selfreg_view.is_policy_preview());
            let join = if enabled {
                ui.accent_button(("policy-join", index), Density::Compact, content)
            } else {
                ui.disabled_button(("policy-join", index), Density::Compact, content)
            };
            let id = policy.definition.id.clone();
            let join = join
                .child(ui.design_icon(
                    DesignIcon::ArrowRight,
                    Density::Compact,
                    if enabled {
                        ui.palette.text_on_accent
                    } else {
                        ui.palette.text_disabled
                    },
                ))
                .child(self.formatter.text(Msg::SelfregJoinTree))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(write) =
                        selfreg::request_uuid().and_then(|uuid| this.light_write(id.clone(), uuid))
                    {
                        this.run_selfreg_write(write, cx);
                    }
                }));
            let edit_id = policy.definition.id.clone();
            let row = div()
                .flex()
                .items_start()
                .gap(ui.metrics.space.s)
                .px(ui.metrics.space.xs)
                .py(ui.metrics.space.s)
                .child(
                    div()
                        .id(("policy-library-name", index))
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .cursor_pointer()
                        .child(policy.definition.name.clone())
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_secondary)
                                .child(self.policy_metadata(policy)),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.edit_policy(Some(&edit_id), window, cx)
                        })),
                )
                .child(join);
            list = list.child(row.into_any_element());
        }
        if self.selfreg_screen.selfreg_view.policies.lit_today {
            list = list.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .px(ui.metrics.space.xs)
                    .pb(ui.metrics.space.s)
                    .child(self.formatter.text(Msg::PolicyJoinReason)),
            );
        }
        ui.card_with(
            "policy-library",
            CardOptions {
                title: Some(&self.formatter.text(Msg::SelfregLibrary)),
                description: None,
                list: true,
                ..Default::default()
            },
            Some(new.into_any_element()),
        )
        .child(
            div()
                .ramp(ui, Ramp::Caption)
                .truncate()
                .text_color(ui.palette.text_secondary)
                .px(ui.metrics.rhythm.card_padding)
                .pb(ui.metrics.space.s)
                .child(self.formatter.text(Msg::PolicyLibraryHelp)),
        )
        .child(list)
        .child(
            div().px(ui.metrics.space.s).pb(ui.metrics.space.s).child(
                ui.button_in_state(
                    "new-policy-group",
                    Density::Compact,
                    ButtonContent::Label(self.formatter.text(Msg::PolicyGroupNew)),
                    crate::app::widgets::ButtonStyle::Subtle,
                    ControlState::Rest,
                )
                .on_click(cx.listener(|this, _, window, cx| this.open_policy_group(window, cx))),
            ),
        )
        .into_any_element()
    }
    fn render_policy_detail(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> AnyElement {
        let Some(policy) = self
            .selfreg_screen
            .selfreg_view
            .policies
            .rows
            .iter()
            .find(|r| {
                Some(&r.policy.definition.id)
                    == self.selfreg_screen.selfreg_view.tree_selected.as_ref()
            })
            .or_else(|| self.selfreg_screen.selfreg_view.policies.rows.first())
            .map(|r| &r.policy)
        else {
            return div().into_any_element();
        };
        if policy.group.is_some() {
            return self.render_policy_group_detail(ui, policy, cx);
        }
        let parent =
            self.selfreg_screen.selfreg_view.parent.as_ref() == Some(&policy.definition.id);
        let mut chips = div()
            .flex()
            .flex_wrap()
            .gap(ui.metrics.space.s)
            .child(ui.chip(
                ChipTone::Neutral,
                self.formatter.text(kind_msg(policy.definition.kind)),
            ))
            .child(ui.chip(
                ChipTone::Neutral,
                self.formatter.text(match policy.definition.evaluation {
                    wire::selfreg::PolicyEvaluationModeView::Manual => Msg::PolicyManualCheck,
                    _ => evaluation_msg(&policy.definition.evaluation),
                }),
            ));
        if parent {
            chips = chips.child(self.policy_chip(
                ui,
                ChipTone::Neutral,
                self.formatter.text(Msg::PolicyParent),
                Some(DesignIcon::Branch),
            ));
        }
        chips = chips.child(self.policy_protection_chips(ui, policy));
        let parent_id = policy.definition.id.clone();
        let button = ui
            .button_in_state(
                "policy-select-parent",
                Density::Standard,
                ButtonContent::Label(String::new()),
                crate::app::widgets::ButtonStyle::Standard,
                if parent {
                    ControlState::Disabled
                } else {
                    ControlState::Rest
                },
            )
            .child(ui.design_icon(
                DesignIcon::Branch,
                Density::Standard,
                if parent {
                    ui.palette.text_disabled
                } else {
                    ui.palette.text_primary
                },
            ))
            .child(self.formatter.text(if parent {
                Msg::PolicyParentSet
            } else {
                Msg::SelfregParent
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selfreg_screen.selfreg_view.parent = Some(parent_id.clone());
                cx.notify();
            }));
        let extinguish_id = policy.definition.id.clone();
        let buttons = div()
            .flex()
            .flex_wrap()
            .items_start()
            .justify_end()
            .gap(ui.metrics.space.s)
            .w_full()
            .child(button)
            .children(self.policy_protection_actions(ui, policy, cx))
            .child(
                ui.button(
                    "policy-extinguish",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::PolicyExtinguish)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.preview_extinguish(extinguish_id.clone(), cx)
                })),
            );
        let mut actions = div()
            .flex()
            .flex_col()
            .items_end()
            .flex_shrink_1()
            .min_w(px(0.))
            .gap(ui.metrics.space.xs)
            .child(buttons);
        if policy.definition.strengthenable.is_some()
            && let Some(reason) = self.selfreg_screen.policy_strength_disabled_reason(policy)
        {
            actions = actions.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .text_right()
                    .child(self.formatter.text(reason)),
            );
        }
        let edit_id = policy.definition.id.clone();
        let head = div()
            .flex()
            .items_start()
            .gap(ui.metrics.space.m)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(150.))
                    .gap(ui.metrics.space.xxs)
                    .child(
                        div()
                            .id("policy-edit")
                            .ramp(ui, Ramp::Subtitle)
                            .cursor_pointer()
                            .child(policy.definition.name.clone())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_policy(Some(&edit_id), window, cx)
                            })),
                    )
                    .child(chips)
                    .when_some(
                        policy.definition.strengthenable.as_ref(),
                        |title, description| {
                            title.child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .text_color(ui.palette.text_secondary)
                                    .child(format!(
                                        "{} · {description}",
                                        self.formatter.text_with(
                                            Msg::PolicyStrengthenLevel,
                                            &[Arg::Count.with(&policy.strength.to_string())]
                                        )
                                    )),
                            )
                        },
                    ),
            )
            .child(actions.into_any_element());
        let stats = self.render_policy_stats(ui, policy);
        let mut card = ui
            .card()
            .flex()
            .flex_col()
            .gap(ui.metrics.rhythm.card_inner_gap)
            .p(ui.metrics.rhythm.card_padding)
            .child(head.into_any_element())
            .child(
                div()
                    .text_color(ui.palette.text_secondary)
                    .child(policy.definition.description.clone()),
            )
            .child(stats);
        if self.selfreg_screen.selfreg_view.is_policy_preview()
            || self.selfreg_screen.selfreg_view.policies.history.is_some()
        {
            card = card.child(self.render_policy_history(ui, policy));
        }
        card.into_any_element()
    }
    pub(super) fn render_policy_stats(
        &self,
        ui: &Widgets<'_>,
        policy: &wire::selfreg::PolicyState,
    ) -> AnyElement {
        let rows = &self.selfreg_screen.selfreg_view.policies.rows;
        let children = rows
            .iter()
            .position(|row| row.policy.definition.id == policy.definition.id)
            .map_or(0, |index| {
                rows.iter()
                    .skip(index + 1)
                    .take_while(|row| {
                        row.depth > rows.get(index).map_or(0, |selected| selected.depth)
                    })
                    .count()
            });
        let days = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::PolicyAccumulated)),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(ui.metrics.space.xxs)
                    .child(
                        div()
                            .ramp(ui, Ramp::Title)
                            .child(policy.internalized_days.to_string()),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::BodyLarge)
                            .text_color(ui.palette.text_secondary)
                            .child(self.formatter.text(Msg::PolicyDays)),
                    ),
            );
        let mut stats = div()
            .flex()
            .flex_wrap()
            .gap_x(px(32.))
            .gap_y(ui.metrics.space.s)
            .child(days.into_any_element());
        let activation = self
            .selfreg_screen
            .selfreg_view
            .policies
            .latest_activation(&policy.definition.id);
        let activation_date = activation.map(|event| event.logical_day.date.to_string());
        #[cfg(feature = "preview")]
        let activation_date = if self.selfreg_screen.selfreg_view.is_policy_preview() {
            Some("2026-09-28".to_owned())
        } else {
            activation_date
        };
        if let Some(date) = activation_date {
            let parent = policy
                .parent
                .as_ref()
                .and_then(|id| {
                    self.selfreg_screen
                        .selfreg_view
                        .policies
                        .rows
                        .iter()
                        .find(|row| row.policy.definition.id == *id)
                })
                .map(|row| row.policy.definition.name.clone())
                .unwrap_or_else(|| self.formatter.text(Msg::PolicyRoot));
            stats = stats.child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(ui.palette.text_secondary)
                            .child(self.formatter.text(Msg::PolicyLitOn)),
                    )
                    .child(format!("{date} · {parent}")),
            );
        }
        stats = stats.child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(self.formatter.text(Msg::PolicyChildren)),
                )
                .child(self.formatter.text_with(
                    Msg::PolicyChildCount,
                    &[Arg::Count.with(&children.to_string())],
                )),
        );
        if let Some(group) = &policy.group {
            stats = stats.child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(ui.palette.text_secondary)
                            .child(self.formatter.text(Msg::PolicyGroupMemberTitle)),
                    )
                    .child(self.formatter.text_with(
                        Msg::PolicyChildCount,
                        &[Arg::Count.with(&group.members.len().to_string())],
                    )),
            );
        }
        stats.into_any_element()
    }
    pub(super) fn render_policy_history(
        &self,
        ui: &Widgets<'_>,
        policy: &wire::selfreg::PolicyState,
    ) -> AnyElement {
        let mut strip = div().flex().gap(px(2.));
        let states = self
            .selfreg_screen
            .selfreg
            .snapshot
            .as_ref()
            .map(|snapshot| {
                self.selfreg_screen
                    .selfreg_view
                    .policies
                    .recent_results(&policy.definition.id, snapshot.logical_day.date)
            })
            .unwrap_or_default();
        #[cfg(feature = "preview")]
        let states = if self.selfreg_screen.selfreg_view.is_policy_preview() {
            vec![0, 0, 0, 1, 0, 0, 0, 0, 2, 0, 0, 0, 0, 3]
        } else {
            states
        };
        for state in states {
            strip = strip.child(self.policy_history_cell(ui, state));
        }
        let mut legend = div()
            .flex()
            .flex_wrap()
            .gap(ui.metrics.space.m)
            .ramp(ui, Ramp::Caption)
            .text_color(ui.palette.text_secondary);
        for (state, label) in [
            (0, Msg::SelfregSatisfied),
            (1, Msg::SelfregUnsatisfied),
            (2, Msg::SelfregUnknown),
            (3, Msg::PolicyPending),
        ] {
            legend = legend.child(
                div()
                    .flex()
                    .items_center()
                    .gap(ui.metrics.space.xs)
                    .child(self.policy_history_cell(ui, state))
                    .child(self.formatter.text(label)),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.xs)
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::PolicyRecent)),
            )
            .child(strip)
            .child(legend.into_any_element())
            .into_any_element()
    }
    fn policy_history_cell(&self, ui: &Widgets<'_>, state: u8) -> Div {
        let color = ui.palette.text_tertiary;
        div()
            .w(px(12.))
            .h(px(12.))
            .flex_shrink_0()
            .rounded(px(2.))
            .when(state == 0, |d| d.bg(ui.palette.text_secondary))
            .when(state == 1 || state == 2, |d| {
                d.border_1().border_color(ui.palette.text_secondary)
            })
            .when(state == 2, |d| {
                d.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            for offset in [-8.0_f32, -4., 0., 4., 8.] {
                                let mut path = PathBuilder::stroke(px(1.));
                                path.move_to(
                                    bounds.origin
                                        + point(px(offset.max(0.)), px((-offset).max(0.))),
                                );
                                path.line_to(
                                    bounds.origin
                                        + point(
                                            px((12. + offset).min(12.)),
                                            px((12. - offset).min(12.)),
                                        ),
                                );
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, color);
                                }
                            }
                        },
                    )
                    .size_full(),
                )
            })
            .when(state == 3, |d| d.bg(ui.palette.stroke_control))
    }
    pub(super) fn policy_chip(
        &self,
        ui: &Widgets<'_>,
        tone: ChipTone,
        label: String,
        icon: Option<DesignIcon>,
    ) -> Div {
        ui.chip(tone, "")
            .children(icon.map(|icon| {
                ui.design_icon(
                    icon,
                    Density::Compact,
                    if matches!(tone, ChipTone::Accent) {
                        ui.palette.accent_text
                    } else {
                        ui.palette.text_secondary
                    },
                )
                .size(px(12.))
            }))
            .child(label)
    }
}
