//! Chain cards are boxed at each rendered region so debug builds keep stack frames small.
use super::{AppShell, FocusAction, focus_available, object_id, reservation_activity};
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{ButtonContent, ChipTone, ProgressWeight, RampExt as _, Widgets},
    },
    format::{Arg, Msg},
};
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _,
    component::input::Input, div, prelude::FluentBuilder as _, px,
};
use quartz_protocol as wire;

impl AppShell {
    /// Build each card region independently before attaching its boxed element.
    pub(super) fn render_focus_chain_card(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        state: &wire::selfreg::FocusObjectState,
        cx: &Context<Self>,
    ) -> AnyElement {
        let wire::selfreg::FocusDefinitionView::Chain { definition } = &state.definition else {
            return div().into_any_element();
        };
        let reservation = self.selfreg_screen.selfreg.chains.iter().find(|state| !state.archived && matches!(&state.definition, wire::selfreg::FocusDefinitionView::Reservation { definition: reservation } if reservation.target_chain == definition.id));
        let (well, actions) = if let Some(pending) = state.pending.first() {
            self.render_pending_chain_activity(ui, index, state, pending, cx)
        } else if let wire::selfreg::FocusPhase::Running { task } = &state.phase {
            self.render_running_chain_activity(ui, index, state, task, cx)
        } else if let Some(reserved) =
            reservation.filter(|state| reservation_activity(&state.phase).is_some())
        {
            self.render_reserved_chain_activity(ui, index, &definition.id, reserved, cx)
        } else {
            self.render_idle_chain_activity(ui, index, definition, reservation, cx)
        };
        let mut card = ui
            .card()
            .relative()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .p(ui.metrics.rhythm.card_padding)
            .gap(ui.metrics.rhythm.card_inner_gap)
            .child(self.render_focus_chain_header(ui, index, state, definition, reservation, cx))
            .child(self.render_focus_chain_position(ui, state))
            .child(self.render_focus_chain_metadata(ui, definition, reservation))
            .child(well)
            .child(actions);
        if self.selfreg_screen.selfreg_view.start_flyout.as_ref() == Some(&definition.id) {
            card =
                card.child(self.render_focus_start_flyout(ui, definition, state.node_number, cx));
        }
        if self.selfreg_screen.selfreg_view.menu.as_ref() == Some(&definition.id) {
            card = card.child(self.render_focus_chain_menu(ui, index, state, reservation, cx));
        }
        card.into_any_element()
    }

    fn render_focus_chain_header(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        state: &wire::selfreg::FocusObjectState,
        definition: &wire::selfreg::FocusChainDefinitionView,
        reservation: Option<&wire::selfreg::FocusObjectState>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = &definition.id;
        let phase = if !state.pending.is_empty() {
            Msg::SelfregPhasePending
        } else if reservation
            .is_some_and(|s| matches!(s.phase, wire::selfreg::FocusPhase::Waiting { .. }))
        {
            Msg::SelfregPhaseWaiting
        } else {
            match state.phase {
                wire::selfreg::FocusPhase::Running { .. } => Msg::SelfregPhaseRunning,
                _ => Msg::SelfregPhaseReady,
            }
        };
        let tone = match phase {
            Msg::SelfregPhasePending => ChipTone::Caution,
            Msg::SelfregPhaseWaiting => ChipTone::Accent,
            Msg::SelfregPhaseRunning => ChipTone::Solid,
            _ => ChipTone::Neutral,
        };
        let menu_id = id.clone();

        div()
            .flex()
            .items_center()
            .gap(ui.metrics.space.s)
            .child(
                div()
                    .ramp(ui, Ramp::BodyStrong)
                    .child(definition.name.clone()),
            )
            .child(ui.chip(tone, self.formatter.text(phase)))
            .child(div().flex_1())
            .child(
                ui.icon_button(
                    ("chain-more", index),
                    Density::Compact,
                    gpui_kit::assets::IconName::Ellipsis,
                    self.formatter.text(Msg::FocusMoreActions),
                    crate::app::widgets::ControlState::Rest,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selfreg_screen.selfreg_view.menu =
                        if this.selfreg_screen.selfreg_view.menu.as_ref() == Some(&menu_id) {
                            None
                        } else {
                            Some(menu_id.clone())
                        };
                    cx.notify();
                })),
            )
            .into_any_element()
    }

    fn render_focus_chain_position(
        &self,
        ui: &Widgets<'_>,
        state: &wire::selfreg::FocusObjectState,
    ) -> AnyElement {
        let mut position =
            div()
                .flex()
                .items_baseline()
                .gap(ui.metrics.space.s)
                .child(
                    div()
                        .ramp(ui, Ramp::Title)
                        .child(if state.requires_confirmation {
                            "—".into()
                        } else {
                            format!("#{}", state.node_number)
                        }),
                )
                .child(div().text_color(ui.palette.text_secondary).child(
                    self.formatter.text_with(
                        Msg::FocusGenerationLabel,
                        &[Arg::Value.with(&state.generation.0.to_string())],
                    ),
                ));
        if let Some(level) = state.hierarchy.first() {
            let mut pips = div().flex().items_center().gap(ui.metrics.space.xxs);
            for index in 0..level.arity.get().min(12) {
                pips = pips.child(
                    div()
                        .size(px(6.))
                        .rounded_full()
                        .border_1()
                        .border_color(ui.palette.text_secondary)
                        .when(u64::from(index) < level.position, |pip| {
                            pip.bg(ui.palette.text_secondary)
                        }),
                );
            }
            position = position
                .child(div().flex_1())
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(self.formatter.text_with(
                            Msg::FocusHierarchyLabel,
                            &[
                                Arg::Count.with(&level.level.to_string()),
                                Arg::Value.with(&level.group.to_string()),
                            ],
                        )),
                )
                .child(pips);
        }

        position.into_any_element()
    }

    fn render_focus_chain_metadata(
        &self,
        ui: &Widgets<'_>,
        definition: &wire::selfreg::FocusChainDefinitionView,
        reservation: Option<&wire::selfreg::FocusObjectState>,
    ) -> AnyElement {
        let task = match definition.task {
            wire::selfreg::FocusTaskSpecView::Fixed { duration_ms } => format!(
                "{} {}",
                self.formatter.text(Msg::FocusFixed),
                self.formatter.text_with(
                    Msg::FocusDurationMinutes,
                    &[Arg::Minutes.with(&(duration_ms.get() / 60_000).to_string())]
                )
            ),
            wire::selfreg::FocusTaskSpecView::Open => self.formatter.text(Msg::FocusTaskOpen),
        };
        let mut meta = format!(
            "{} · {task}",
            self.formatter.text(match definition.observability {
                wire::selfreg::FocusObservability::OnComputer => Msg::SelfregOnComputer,
                wire::selfreg::FocusObservability::OffComputer => Msg::SelfregOffComputer,
            })
        );
        if let Some(r) = reservation
            && let wire::selfreg::FocusDefinitionView::Reservation { definition } = &r.definition
        {
            let duration = definition
                .per_count_ms
                .or_else(|| definition.stages.first().and_then(|s| s.within_ms))
                .map(|d| {
                    self.formatter.text_with(
                        Msg::FocusDurationMinutes,
                        &[Arg::Minutes.with(&d.get().div_ceil(60_000).to_string())],
                    )
                })
                .unwrap_or_default();
            let reservation = self.formatter.text_with(
                if definition.stages.len() == 1 {
                    Msg::FocusReserveSingle
                } else {
                    Msg::FocusReserveTwo
                },
                &[Arg::Duration.with(&duration)],
            );
            meta.push_str(&format!(
                " · {reservation} · {}",
                self.formatter.text_with(
                    Msg::FocusReservationChain,
                    &[Arg::Count.with(&r.node_number.to_string())]
                )
            ));
        }

        div()
            .flex()
            .items_center()
            .gap(ui.metrics.space.xs)
            .child(
                ui.design_icon(
                    if definition.observability == wire::selfreg::FocusObservability::OnComputer {
                        crate::app::icons::DesignIcon::Desktop
                    } else {
                        crate::app::icons::DesignIcon::PersonWalking
                    },
                    Density::Compact,
                    ui.palette.text_secondary,
                )
                .size(px(14.)),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(meta),
            )
            .into_any_element()
    }

    fn render_pending_chain_activity(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        state: &wire::selfreg::FocusObjectState,
        pending: &wire::selfreg::FocusPendingSuspect,
        cx: &Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let mut well = self.focus_well(ui);
        let mut actions = div().flex().flex_wrap().gap(ui.metrics.space.s);

        well = well
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(format!(
                        "{} {}",
                        state.pending.len(),
                        self.formatter.text(Msg::FocusPendingItems)
                    )),
            )
            .child(format!(
                "{} · {}",
                self.deadline_time(pending.at),
                if self.selfreg_screen.selfreg_view.is_focus_preview() {
                    if index == 0 {
                        self.formatter.text(Msg::FocusMonitorActivity)
                    } else {
                        self.formatter.text(Msg::FocusReportedActivity)
                    }
                } else {
                    self.formatter.text(Msg::SelfregPhasePending)
                }
            ));
        let target = pending.target.clone();
        actions = actions.child(
            ui.button(
                ("chain-rule", index),
                Density::Standard,
                ButtonContent::DesignIconLabel(
                    crate::app::icons::DesignIcon::Gavel,
                    self.formatter.text(Msg::FocusRuleThis),
                ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selfreg_screen.review_intent(target.clone());
                cx.notify();
            })),
        );

        (well.into_any_element(), actions.into_any_element())
    }

    fn render_running_chain_activity(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        state: &wire::selfreg::FocusObjectState,
        task: &wire::selfreg::FocusTaskState,
        cx: &Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let id = object_id(state);
        #[cfg(not(feature = "preview"))]
        let display_at = self.selfreg_screen.selfreg_view.display_at;
        #[cfg(feature = "preview")]
        let display_at = self
            .selfreg_screen
            .selfreg_view
            .preview_task_at
            .unwrap_or(self.selfreg_screen.selfreg_view.display_at);
        let mut well = self.focus_well(ui);
        let mut actions = div().flex().flex_wrap().gap(ui.metrics.space.s);

        if let Some(goal) = &task.goal {
            well = well.child(format!("“{goal}”"));
        }
        let mut task_meta = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(ui.metrics.space.s)
            .ramp(ui, Ramp::Caption)
            .text_color(ui.palette.text_secondary);
        if let Some(label) = &task.unit_type {
            task_meta = task_meta.child(ui.chip(ChipTone::Neutral, label.clone()));
        }
        if let Some(deadline) = task.deadline {
            let duration = deadline.saturating_sub(task.started_at).max(1);
            let elapsed = display_at.saturating_sub(task.started_at).max(0);
            let remaining = u64::try_from(deadline.saturating_sub(display_at).max(0))
                .unwrap_or(0)
                .div_ceil(60_000);
            let timer = self.formatter.text_with(
                Msg::FocusRemaining,
                &[
                    Arg::Minutes.with(&remaining.to_string()),
                    Arg::End.with(&self.deadline_time(deadline)),
                ],
            );
            let progress = u16::try_from(
                elapsed
                    .saturating_mul(1000)
                    .checked_div(duration)
                    .unwrap_or(0)
                    .clamp(0, 1000),
            )
            .unwrap_or(0);
            well = well
                .child(task_meta.child(timer))
                .child(ui.progress(f32::from(progress) / 10., ProgressWeight::Standard));
            actions = actions.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(format!(
                        "{} #{}",
                        self.formatter.text(Msg::FocusAutoRecord),
                        state.node_number + 1
                    )),
            );
        } else {
            let minutes = display_at.saturating_sub(task.started_at).max(0) / 60_000;
            well = well.child(task_meta.child(self.formatter.text_with(
                Msg::FocusElapsed,
                &[Arg::Minutes.with(&minutes.to_string())],
            )));
            let object = id.clone();
            actions = actions.child(
                ui.accent_button(
                    ("complete-chain", index),
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::SelfregComplete)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.perform_focus(&object, FocusAction::Complete, cx)
                })),
            );
        }
        well = well.child(
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_tertiary)
                .child(self.formatter.text(Msg::FocusAsOpened)),
        );

        (well.into_any_element(), actions.into_any_element())
    }

    fn render_reserved_chain_activity(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        id: &wire::selfreg::ProtocolObjectId,
        reserved: &wire::selfreg::FocusObjectState,
        cx: &Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let mut well = self.focus_well(ui);
        let mut actions = div().flex().flex_wrap().gap(ui.metrics.space.s);

        if let Some(activity) = reservation_activity(&reserved.phase) {
            well = well.child(format!(
                "{} {}/2",
                self.formatter.text(Msg::FocusReservationStage),
                activity.stage + 1
            ));
            if let Some(at) = activity.deadline {
                well = well.child(self.deadline_label(at));
            }
        }
        well = well.child(
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_tertiary)
                .child(self.formatter.text(Msg::FocusAsOpened)),
        );
        let immediate = focus_available(
            reserved,
            FocusAction::Immediate,
            self.selfreg_screen.selfreg_view.display_at,
        );
        let object = if immediate {
            object_id(reserved).clone()
        } else {
            id.clone()
        };
        actions = actions.child(
            ui.accent_button(
                ("signal-chain", index),
                Density::Standard,
                ButtonContent::Label(self.formatter.text(if immediate {
                    Msg::FocusSendSignal
                } else {
                    Msg::FocusStartTask
                })),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.perform_focus(
                    &object,
                    if immediate {
                        FocusAction::Immediate
                    } else {
                        FocusAction::Start
                    },
                    cx,
                )
            })),
        );
        if immediate {
            let object = id.clone();
            let label = ButtonContent::DesignIconLabel(
                crate::app::icons::DesignIcon::Play,
                self.formatter.text(Msg::FocusStartTask),
            );
            let start = if self.selfreg_write_ready() {
                ui.button(("reserved-start", index), Density::Standard, label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.perform_focus(&object, FocusAction::Start, cx)
                    }))
            } else {
                ui.disabled_button(("reserved-start", index), Density::Standard, label)
            };
            actions = actions.child(start);
        }

        (well.into_any_element(), actions.into_any_element())
    }

    fn render_idle_chain_activity(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        definition: &wire::selfreg::FocusChainDefinitionView,
        reservation: Option<&wire::selfreg::FocusObjectState>,
        cx: &Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let id = &definition.id;
        let mut well = self.focus_well(ui);
        let mut actions = div().flex().flex_wrap().gap(ui.metrics.space.s);

        well = well
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::FocusRitual)),
            )
            .child(format!("“{}”", definition.marker));
        let object = id.clone();
        actions = actions.child(
            ui.accent_button(
                ("start-chain", index),
                Density::Standard,
                ButtonContent::DesignIconLabel(
                    crate::app::icons::DesignIcon::Play,
                    self.formatter.text(Msg::FocusStartTask),
                ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selfreg_screen.selfreg_view.start_flyout = Some(object.clone());
                if let Some(input) = this.selfreg_screen.selfreg_view.goals.get(&object) {
                    input.update(cx, |input, cx| input.focus(window, cx));
                }
                cx.notify();
            })),
        );
        if let Some(reservation) = reservation {
            let object = object_id(reservation).clone();
            if let wire::selfreg::FocusDefinitionView::Reservation { definition } =
                &reservation.definition
                && definition.per_count_ms.is_some()
                && let Some(input) = self.selfreg_screen.selfreg_view.counts.get(&object)
            {
                well = well.child(self.formatter.text(Msg::SelfregCount)).child(
                    Input::new(input)
                        .disabled(self.selfreg_screen.selfreg_view.busy)
                        .w(px(120.)),
                );
            }
            actions = actions.child(self.selfreg_write_button(
                ui,
                ("reserve-chain", index),
                Msg::SelfregReserve,
                cx.listener(move |this, _, _, cx| {
                    this.perform_focus(&object, FocusAction::Reserve, cx)
                }),
            ));
        }

        (well.into_any_element(), actions.into_any_element())
    }

    fn render_focus_start_flyout(
        &self,
        ui: &Widgets<'_>,
        definition: &wire::selfreg::FocusChainDefinitionView,
        node_number: u64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = &definition.id;

        let object = id.clone();
        let mut flyout = ui
            .card()
            .absolute()
            .bottom(px(44.))
            .left(ui.metrics.space.l)
            .w(px(300.))
            .p(ui.metrics.space.l)
            .flex()
            .flex_col()
            .gap(ui.metrics.space.m)
            .bg(ui.palette.bg_flyout)
            .shadow(ui.shadows(&ui.metrics.shadow.overlay))
            .child(div().ramp(ui, Ramp::BodyStrong).child(format!(
                "{}“{}” #{}",
                self.formatter.text(Msg::SelfregStart),
                definition.name,
                node_number
            )))
            .child(self.formatter.text(Msg::SelfregGoal));
        if let Some(input) = self.selfreg_screen.selfreg_view.goals.get(id) {
            flyout = flyout.child(
                ui.input(
                    "focus-start-goal",
                    crate::app::widgets::InputOptions {
                        active: true,
                        ..Default::default()
                    },
                    Input::new(input)
                        .appearance(false)
                        .bordered(false)
                        .p_0()
                        .ramp(ui, Ramp::Body)
                        .w_full(),
                ),
            );
        }
        flyout = flyout.child(
            div()
                .flex()
                .justify_end()
                .gap(ui.metrics.space.s)
                .child(
                    ui.button(
                        "cancel-start",
                        Density::Standard,
                        ButtonContent::Label(self.formatter.text(Msg::SelfregCancel)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selfreg_screen.selfreg_view.start_flyout = None;
                        cx.notify();
                    })),
                )
                .child(
                    ui.accent_button(
                        "confirm-start",
                        Density::Standard,
                        ButtonContent::Label(self.formatter.text(Msg::SelfregStart)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.perform_focus(&object, FocusAction::Start, cx);
                        this.selfreg_screen.selfreg_view.start_flyout = None;
                    })),
                ),
        );

        flyout.into_any_element()
    }

    fn render_focus_chain_menu(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        state: &wire::selfreg::FocusObjectState,
        reservation: Option<&wire::selfreg::FocusObjectState>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = object_id(state);

        let object = id.clone();
        let mut menu = self.focus_well(ui).child(
            self.selfreg_button(ui, ("edit-chain", index), Msg::SelfregEdit)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.selfreg_screen.selfreg_view.menu = None;
                    this.edit_chain(Some(&object), window, cx);
                })),
        );
        for target in std::iter::once(state).chain(reservation) {
            for (action, label) in [
                (FocusAction::Report, Msg::SelfregReport),
                (FocusAction::Abandon, Msg::SelfregAbandon),
            ] {
                if focus_available(target, action, self.selfreg_screen.selfreg_view.display_at) {
                    let object = object_id(target).clone();
                    menu = menu.child(self.selfreg_write_button(
                        ui,
                        (
                            action_id(action),
                            index * 2
                                + usize::from(matches!(
                                    target.definition,
                                    wire::selfreg::FocusDefinitionView::Reservation { .. }
                                )),
                        ),
                        label,
                        cx.listener(move |this, _, _, cx| this.perform_focus(&object, action, cx)),
                    ));
                }
            }
        }

        div()
            .absolute()
            .top(px(40.))
            .right(ui.metrics.space.l)
            .w(px(220.))
            .bg(ui.palette.bg_flyout)
            .shadow(ui.shadows(&ui.metrics.shadow.overlay))
            .child(menu)
            .into_any_element()
    }
}
fn action_id(action: FocusAction) -> &'static str {
    match action {
        FocusAction::Start => "chain-start",
        FocusAction::Reserve => "chain-reserve",
        FocusAction::Immediate => "chain-immediate",
        FocusAction::Complete => "chain-complete",
        FocusAction::Abandon => "chain-abandon",
        FocusAction::Report => "chain-report",
    }
}
