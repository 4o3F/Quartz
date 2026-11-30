use super::super::Frame;
use super::*;
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{ButtonContent, RampExt as _, Segment, SkeletonTone, Widgets},
    },
    format::Arg,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Div, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, component::input::Input, div, px,
};

impl AppShell {
    /// Page structure from `docs/design/redesign/src/quartz/shell.tsx::DashboardPage`.
    pub(in crate::app::shell) fn render_selfreg(
        &self,
        ui: &Widgets<'_>,
        _frame: &Frame<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let space = &ui.metrics.space;
        let title = self.formatter.text(Msg::NavSelfreg);
        let head_options = crate::app::widgets::HeaderOptions {
            title: &title,
            description: Some(&self.formatter.text(Msg::SelfregDescription)),
            meta: None,
        };
        if !self.selfreg_visible() {
            return ui
                .dashboard_page(ui.page_head(head_options, div(), None), None)
                .child(self.formatter.text(Msg::SelfregPageDisabled))
                .into_any_element();
        }
        let tabs = ui.segmented(
            "selfreg-tabs",
            [
                Segment {
                    id: "selfreg-focus-tab",
                    label: self.formatter.text(Msg::SelfregFocusTab),
                    value: Tab::Focus,
                },
                Segment {
                    id: "selfreg-policies-tab",
                    label: self.formatter.text(Msg::SelfregPoliciesTab),
                    value: Tab::Policies,
                },
            ],
            self.selfreg_view.tab,
            |tab| {
                cx.listener(move |this, _, _, cx| {
                    this.select_selfreg_tab(tab);
                    cx.notify();
                })
            },
        );
        let head = ui.page_head(
            head_options,
            div(),
            Some(div().id("selfreg-page-tabs").child(tabs)),
        );
        let mut banners = div().flex().flex_col().gap(space.s);
        if let Some(notice) = self.adjudication.notice {
            banners = banners.child(
                ui.card()
                    .p(space.m)
                    .child(self.formatter.text(notice))
                    .child(
                        ui.button(
                            "dismiss-toast-feedback",
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::SelfregClose)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.adjudication.notice = None;
                            cx.notify();
                        })),
                    ),
            );
        }
        if self.selfreg_view.leave.is_some() {
            banners = banners.child(
                ui.card()
                    .p(space.m)
                    .child(self.formatter.text(Msg::SelfregDirty))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(space.s)
                            .child(
                                ui.button(
                                    "selfreg-discard",
                                    Density::Compact,
                                    ButtonContent::Label(self.formatter.text(Msg::SelfregDiscard)),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if let Some(page) = this.selfreg_view.leave.take() {
                                            this.selfreg_view.form = None;
                                            this.selfreg_view.inputs.clear();
                                            this.selfreg_view.dirty = false;
                                            this.set_page(page, cx);
                                        }
                                    },
                                )),
                            )
                            .child(
                                ui.button(
                                    "selfreg-continue",
                                    Density::Compact,
                                    ButtonContent::Label(
                                        self.formatter.text(Msg::SelfregKeepEditing),
                                    ),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.selfreg_view.leave = None;
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            );
        }
        if let Some(error) = &self.selfreg_view.error {
            banners = banners.child(
                ui.card()
                    .p(space.m)
                    .gap(space.s)
                    .child(self.formatter.text(Msg::SelfregPageError))
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .font(ui.mono_font())
                            .child(error.code().to_string()),
                    )
                    .child(
                        ui.button(
                            "selfreg-retry-page",
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::SelfregRetry)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_selfreg_page(cx))),
                    ),
            );
        }
        if self.selfreg.conflicted {
            banners = banners.child(div().child(self.formatter.text(Msg::SelfregStale)));
        }
        let has_banners = self.adjudication.notice.is_some()
            || self.selfreg_view.leave.is_some()
            || self.selfreg_view.error.is_some()
            || self.selfreg.conflicted;
        let mut content = ui.dashboard_page(head, has_banners.then(|| banners.into_any_element()));
        if (self.selfreg_view.loading || self.selfreg.snapshot.is_none())
            && self.selfreg_view.loaded_version.is_none()
        {
            for _ in 0..3 {
                content = content.child(
                    ui.card()
                        .p(space.l)
                        .child(ui.skeleton_block(SkeletonTone::Subtle).w_full().h(px(44.))),
                );
            }
        } else {
            content = match self.selfreg_view.tab {
                Tab::Focus => content.child(self.render_focus_cards(ui, cx)),
                Tab::Policies => content.child(self.render_policy_tree(ui, cx)),
            };
        }
        if self.selfreg_view.form.is_some() {
            content = content.child(self.render_selfreg_form(ui, cx));
        }
        div()
            .id("selfreg-scroll")
            .when_some(self.preview_scroll.as_ref(), |body, scroll| {
                body.track_scroll(scroll)
            })
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .overflow_y_scroll()
            .overflow_x_hidden()
            .child(content)
            .into_any_element()
    }
    fn render_focus_cards(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        let mut list = div().flex().flex_col().min_w(px(0.)).gap(space.m).child(
            self.selfreg_button(ui, "new-chain", Msg::SelfregNewChain)
                .on_click(cx.listener(|this, _, window, cx| this.edit_chain(None, window, cx))),
        );
        if self.selfreg.chains.is_empty() {
            list = list.child(
                ui.card()
                    .p(space.l)
                    .child(self.formatter.text(Msg::SelfregEmptyChains)),
            );
        }
        for (index, state) in self
            .selfreg
            .chains
            .iter()
            .filter(|s| !s.archived)
            .enumerate()
        {
            if !state.pending.is_empty() {
                let mut banner = ui
                    .card()
                    .p(space.m)
                    .border_1()
                    .border_color(ui.palette.accent_fill)
                    .child(self.formatter.text_with(
                        Msg::SelfregPendingCount,
                        &[Arg::Count.with(&state.pending.len().to_string())],
                    ));
                for (pending_index, pending) in state.pending.iter().enumerate() {
                    if let Some(event) = self
                        .selfreg
                        .history
                        .as_ref()
                        .and_then(|h| h.events.iter().find(|e| e.id == pending.target.event_id))
                    {
                        banner = banner.child(self.formatter.text(source_msg(&event.source)));
                    }
                    let target = pending.target.clone();
                    banner = banner.child(
                        ui.button(
                            ("selfreg-review-pending", index * 1000 + pending_index),
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::SelfregOpenReview)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.review_intent(target.clone());
                            cx.notify();
                        })),
                    );
                }
                list = list.child(banner);
            }
            let object = object_id(state);
            let mut card = ui
                .card()
                .flex()
                .flex_col()
                .min_w(px(0.))
                .w_full()
                .p(space.l)
                .gap(space.s);
            if !state.history_complete {
                card = card.child(self.formatter.text(Msg::SelfregHistoryIncomplete));
            }
            card = card.child(self.formatter.text(match state.phase {
                wire::FocusPhase::Ready => Msg::SelfregPhaseReady,
                wire::FocusPhase::Running { .. } => Msg::SelfregPhaseRunning,
                wire::FocusPhase::Waiting { .. } => Msg::SelfregPhaseWaiting,
                wire::FocusPhase::AwaitingJudgment { .. } => Msg::SelfregPhasePending,
            }));
            match &state.definition {
                wire::FocusDefinitionView::Chain { definition } => {
                    card = card
                        .child(
                            div()
                                .ramp(ui, Ramp::Subtitle)
                                .whitespace_normal()
                                .child(definition.name.clone()),
                        )
                        .child(div().whitespace_normal().child(definition.marker.clone()));
                    let task = match definition.task {
                        wire::FocusTaskSpecView::Fixed { duration_ms } => self
                            .formatter
                            .detail_duration(std::time::Duration::from_millis(duration_ms.get())),
                        wire::FocusTaskSpecView::Open => self.formatter.text(Msg::SelfregOpenTask),
                    };
                    card = card.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(space.s)
                            .child(if state.requires_confirmation {
                                "—".to_owned()
                            } else {
                                format!("#{}", state.node_number)
                            })
                            .child(task)
                            .child(self.formatter.text(match definition.observability {
                                wire::FocusObservability::OnComputer => Msg::SelfregOnComputer,
                                wire::FocusObservability::OffComputer => Msg::SelfregOffComputer,
                            })),
                    );
                    if let Some(label) = &definition.default_unit_type {
                        card = card.child(label.clone());
                    }
                    for level in state
                        .hierarchy
                        .iter()
                        .filter(|_| !state.requires_confirmation)
                    {
                        card = card.child(self.formatter.text_with(
                            Msg::SelfregHierarchyProgress,
                            &[
                                Arg::Name.with(&self.formatter.text_with(
                                    Msg::SelfregHierarchyName,
                                    &[
                                        Arg::Count.with(&level.level.to_string()),
                                        Arg::Value.with(&level.group.to_string()),
                                    ],
                                )),
                                Arg::Count.with(&level.position.to_string()),
                                Arg::Total.with(&level.arity.to_string()),
                            ],
                        ));
                    }
                    if let Some(input) = self.selfreg_view.goals.get(object) {
                        card = card.child(
                            Input::new(input)
                                .disabled(self.selfreg_view.busy)
                                .ramp(ui, Ramp::Body)
                                .w_full()
                                .min_w(px(0.)),
                        );
                    }
                    if let wire::FocusPhase::Running { task }
                    | wire::FocusPhase::AwaitingJudgment {
                        active: wire::FocusActivity::Task { task },
                    } = &state.phase
                    {
                        if let Some(goal) = &task.goal {
                            card = card.child(div().whitespace_normal().child(goal.clone()));
                        }
                        if let Some(label) = &task.unit_type {
                            card = card.child(label.clone());
                        }
                        if let Some(deadline) = task.deadline {
                            card = card.child(self.deadline_label(deadline));
                        }
                    }
                    let id = object.clone();
                    card = card.child(
                        self.selfreg_button(ui, ("selfreg-edit-chain", index), Msg::SelfregEdit)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_chain(Some(&id), window, cx)
                            })),
                    );
                }
                wire::FocusDefinitionView::Reservation { definition } => {
                    let name = self
                        .selfreg
                        .chains
                        .iter()
                        .find_map(|s| match &s.definition {
                            wire::FocusDefinitionView::Chain { definition: chain }
                                if chain.id == definition.target_chain =>
                            {
                                Some(chain.name.clone())
                            }
                            _ => None,
                        })
                        .unwrap_or_else(|| definition.target_chain.to_string());
                    card = card.child(div().ramp(ui, Ramp::Subtitle).child(format!(
                        "{} · {name}",
                        self.formatter.text(Msg::SelfregReserve)
                    )));
                    for (stage_index, stage) in definition.stages.iter().enumerate() {
                        card = card.child(format!(
                            "{}. {} · {}",
                            stage_index + 1,
                            self.formatter.text(match stage.signal {
                                wire::FocusStageSignal::Immediate => Msg::SelfregImmediate,
                                wire::FocusStageSignal::StartTask => Msg::SelfregStart,
                            }),
                            stage
                                .within_ms
                                .map(|v| self.formatter.whole_minutes(v.get().div_ceil(60_000)))
                                .unwrap_or_else(|| self
                                    .formatter
                                    .text(Msg::SelfregAsSoonAsPossible))
                        ));
                    }
                    if let Some(reservation) = reservation_activity(&state.phase) {
                        card = card.child(self.formatter.text_with(
                            Msg::SelfregReservationStage,
                            &[Arg::Count.with(&(reservation.stage + 1).to_string())],
                        ));
                        if let Some(deadline) = reservation.deadline {
                            card = card.child(self.deadline_label(deadline));
                        }
                    }
                    if let Some(input) = self.selfreg_view.counts.get(object) {
                        card = card.child(self.formatter.text(Msg::SelfregCount)).child(
                            Input::new(input)
                                .disabled(self.selfreg_view.busy)
                                .ramp(ui, Ramp::Body)
                                .w_full()
                                .min_w(px(0.)),
                        );
                    }
                }
            }
            let mut actions = div().flex().flex_wrap().gap(space.s);
            for (action, label) in [
                (FocusAction::Start, Msg::SelfregStart),
                (FocusAction::Reserve, Msg::SelfregReserve),
                (FocusAction::Immediate, Msg::SelfregImmediate),
                (FocusAction::Complete, Msg::SelfregComplete),
                (FocusAction::Abandon, Msg::SelfregAbandon),
                (FocusAction::Report, Msg::SelfregReport),
            ] {
                if !focus_available(state, action, self.selfreg_view.display_at) {
                    continue;
                }
                let id = object.clone();
                actions = actions.child(self.selfreg_write_button(
                    ui,
                    (action_id(action), index),
                    label,
                    cx.listener(move |this, _, _, cx| this.perform_focus(&id, action, cx)),
                ));
            }
            list = list.child(card.child(actions));
        }
        list.child(self.render_daily_review(ui, cx))
    }
    fn render_daily_review(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        let mut card = ui
            .card()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .p(space.l)
            .gap(space.s)
            .child(
                div()
                    .ramp(ui, Ramp::Subtitle)
                    .child(self.formatter.text(Msg::SelfregDailyReview)),
            );
        if let Some(day) = &self.selfreg_view.review_day {
            card = card.child(day.date.to_string());
        }
        if let Some(history) = &self.selfreg.history {
            let mut dates = history
                .events
                .iter()
                .map(|e| e.logical_day.clone())
                .collect::<Vec<_>>();
            dates.sort_by_key(|d| d.start_utc_ms);
            dates.dedup_by_key(|d| d.start_utc_ms);
            if let Some(snapshot) = &self.selfreg.snapshot
                && !dates
                    .iter()
                    .any(|d| d.start_utc_ms == snapshot.logical_day.start_utc_ms)
            {
                dates.push(snapshot.logical_day.clone());
            }
            let mut choices = div().flex().flex_wrap().gap(space.s);
            for (index, day) in dates.into_iter().rev().take(7).enumerate() {
                choices = choices.child(
                    ui.button(
                        ("selfreg-review-day", index),
                        Density::Compact,
                        ButtonContent::Label(day.date.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selfreg_view.review_day = Some(day.clone());
                        this.open_selfreg_page(cx);
                    })),
                )
            }
            card = card.child(choices);
            for (index, event) in history
                .events
                .iter()
                .filter(|e| {
                    self.selfreg_view
                        .review_day
                        .as_ref()
                        .is_some_and(|d| e.logical_day == *d)
                })
                .enumerate()
            {
                let kind = if event.kind.contains("complet") {
                    Msg::SelfregHistoryComplete
                } else if event.kind.contains("adjudicat") || event.kind.contains("judg") {
                    Msg::SelfregHistoryJudgment
                } else {
                    Msg::SelfregHistoryRecord
                };
                card = card.child(
                    div()
                        .id(("selfreg-history", index))
                        .flex()
                        .flex_wrap()
                        .gap(space.s)
                        .child(self.deadline_time(event.at))
                        .child(self.formatter.text(kind))
                        .child(self.formatter.text(source_msg(&event.source))),
                );
            }
        }
        if let Some(review) = &self.selfreg.review {
            let settled = review
                .policies
                .iter()
                .filter(|p| p.result != wire::PolicyCheckResult::Unknown)
                .count();
            card = card.child(self.formatter.text_with(
                Msg::SelfregSettlementProgress,
                &[
                    Arg::Count.with(&settled.to_string()),
                    Arg::Total.with(&review.policies.len().to_string()),
                ],
            ));
            for (index, entry) in review.policies.iter().enumerate() {
                let id = entry.policy.definition.id.clone();
                card =
                    card.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(space.s)
                            .child(entry.policy.definition.name.clone())
                            .child(
                                self.formatter
                                    .text(super::super::policy_tree::result_msg(entry.result)),
                            )
                            .child(
                                self.selfreg_button(
                                    ui,
                                    ("selfreg-early-settle", index),
                                    if self.selfreg.snapshot.as_ref().is_some_and(|s| {
                                        s.logical_day.date == review.logical_day.date
                                    }) {
                                        Msg::SelfregEarlySettleAction
                                    } else {
                                        Msg::SelfregSettle
                                    },
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.close_policy_panel();
                                        this.selfreg_view.panel =
                                            Some(PolicyPanel::Settle(id.clone()));
                                        cx.notify();
                                    },
                                )),
                            ),
                    );
            }
        }
        card
    }
    pub(in crate::app::shell) fn selfreg_button(
        &self,
        ui: &Widgets<'_>,
        id: impl Into<ElementId>,
        label: Msg,
    ) -> crate::app::widgets::Button {
        let label = ButtonContent::Label(self.formatter.text(label));
        if self.selfreg_view.busy || !self.selfreg_visible() {
            ui.disabled_button(id, Density::Compact, label)
        } else {
            ui.button(id, Density::Compact, label)
        }
    }
    pub(in crate::app::shell) fn selfreg_write_button<L>(
        &self,
        ui: &Widgets<'_>,
        id: impl Into<ElementId>,
        label: Msg,
        on_click: L,
    ) -> crate::app::widgets::Button
    where
        L: Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    {
        let label = ButtonContent::Label(self.formatter.text(label));
        if self.selfreg_write_ready() {
            ui.button(id, Density::Compact, label).on_click(on_click)
        } else {
            ui.disabled_button(id, Density::Compact, label)
        }
    }
    pub(in crate::app::shell) fn deadline_time(&self, at: i64) -> String {
        let cycle = self
            .live
            .as_ref()
            .and_then(|live| live.snapshot.locale.as_ref().map(|l| l.hour_cycle));
        self.formatter
            .backup_timestamp(at, &jiff::tz::TimeZone::system(), cycle)
            .unwrap_or_else(|| at.to_string())
    }
    fn deadline_label(&self, at: i64) -> String {
        let minutes = u64::try_from(at.saturating_sub(self.selfreg_view.display_at).max(0))
            .unwrap_or(0)
            .div_ceil(60_000);
        self.formatter.text_with(
            Msg::SelfregDeadline,
            &[
                Arg::End.with(&self.deadline_time(at)),
                Arg::Minutes.with(&minutes.to_string()),
            ],
        )
    }
    fn render_selfreg_form(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        let Some(form) = &self.selfreg_view.form else {
            return div();
        };
        let mut card = ui
            .card()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .w_full()
            .p(space.l)
            .gap(space.m)
            .child(
                div()
                    .ramp(ui, Ramp::Subtitle)
                    .child(self.formatter.text(Msg::SelfregDefinition)),
            );
        let fields = match form {
            Form::Chain(_) => vec![
                (Field::Name, Msg::SelfregFormName),
                (Field::Marker, Msg::SelfregFormMarker),
                (Field::Duration, Msg::SelfregFormDuration),
                (Field::UnitType, Msg::SelfregFormUnit),
                (Field::Arities, Msg::SelfregFormArities),
            ],
            Form::Policy(_) => vec![
                (Field::Name, Msg::SelfregFormName),
                (Field::Description, Msg::SelfregFormDescription),
            ],
        };
        for (field, label) in fields {
            card = card.child(self.form_input(ui, field, label));
        }
        match form {
            Form::Chain(form) => {
                card = card.child(ui.segmented(
                    "selfreg-task-mode",
                    [
                        Segment {
                            id: "task-fixed",
                            label: self.formatter.text(Msg::SelfregFixedTask),
                            value: TaskMode::Fixed,
                        },
                        Segment {
                            id: "task-open",
                            label: self.formatter.text(Msg::SelfregOpenTask),
                            value: TaskMode::Open,
                        },
                    ],
                    form.task,
                    |mode| {
                        cx.listener(move |this, _, _, cx| {
                            if let Some(Form::Chain(f)) = &mut this.selfreg_view.form {
                                f.task = mode;
                                this.selfreg_view.dirty = true;
                            }
                            cx.notify();
                        })
                    },
                ));
                card = card.child(ui.segmented(
                    "selfreg-observability",
                    [
                        Segment {
                            id: "task-on-computer",
                            label: self.formatter.text(Msg::SelfregOnComputer),
                            value: wire::FocusObservability::OnComputer,
                        },
                        Segment {
                            id: "task-off-computer",
                            label: self.formatter.text(Msg::SelfregOffComputer),
                            value: wire::FocusObservability::OffComputer,
                        },
                    ],
                    form.observability,
                    |mode| {
                        cx.listener(move |this, _, _, cx| {
                            if let Some(Form::Chain(f)) = &mut this.selfreg_view.form {
                                f.observability = mode;
                                this.selfreg_view.dirty = true;
                            }
                            cx.notify();
                        })
                    },
                ));
                card = card.child(self.selfreg_write_button(
                    ui,
                    "save-chain-definition",
                    Msg::SelfregSaveChain,
                    cx.listener(|this, _, _, cx| this.save_chain_form(DefinitionPart::Chain, cx)),
                ));
                card = card
                    .child(self.formatter.text(Msg::SelfregReservationConfig))
                    .child(ui.segmented(
                        "selfreg-reservation-mode",
                        [
                            Segment {
                                id: "reservation-none",
                                label: self.formatter.text(Msg::SelfregFormReservationNone),
                                value: ReservationMode::None,
                            },
                            Segment {
                                id: "reservation-one",
                                label: self.formatter.text(Msg::SelfregSingleStage),
                                value: ReservationMode::Single,
                            },
                            Segment {
                                id: "reservation-two",
                                label: self.formatter.text(Msg::SelfregTwoStages),
                                value: ReservationMode::Two,
                            },
                        ],
                        form.reservation,
                        |mode| {
                            cx.listener(move |this, _, _, cx| {
                                if let Some(Form::Chain(f)) = &mut this.selfreg_view.form {
                                    f.reservation = mode;
                                    this.selfreg_view.dirty = true;
                                }
                                cx.notify();
                            })
                        },
                    ));
                if form.reservation == ReservationMode::None && form.reservation_existing {
                    card = card.child(self.selfreg_write_button(
                        ui,
                        "archive-reservation-definition",
                        Msg::SelfregSaveReservation,
                        cx.listener(|this, _, _, cx| {
                            this.save_chain_form(DefinitionPart::Reservation, cx)
                        }),
                    ));
                }
                if form.reservation != ReservationMode::None {
                    card = card.child(self.form_input(ui, Field::StageOne, Msg::SelfregStageOne));
                    if form.reservation == ReservationMode::Two {
                        card =
                            card.child(self.form_input(ui, Field::StageTwo, Msg::SelfregStageTwo));
                    }
                    card = card.child(self.form_input(ui, Field::PerCount, Msg::SelfregPerCount));
                    if form.existing {
                        card = card.child(self.selfreg_write_button(
                            ui,
                            "save-reservation-definition",
                            Msg::SelfregSaveReservation,
                            cx.listener(|this, _, _, cx| {
                                this.save_chain_form(DefinitionPart::Reservation, cx)
                            }),
                        ));
                    } else {
                        card = card.child(self.formatter.text(Msg::SelfregSaveChainFirst));
                    }
                }
            }
            Form::Policy(form) => {
                card = card.child(self.render_policy_form_options(ui, form, cx));
            }
        }
        if let Some(error) = self.selfreg_view.validation {
            card = card.child(self.formatter.text(error));
        }
        card.child(
            self.selfreg_button(ui, "close-selfreg-form", Msg::SelfregClose)
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.selfreg_view.dirty {
                        this.selfreg_view.leave = Some(Page::SelfReg);
                    } else {
                        this.selfreg_view.form = None;
                        this.selfreg_view.inputs.clear();
                    }
                    cx.notify();
                })),
        )
    }
    pub(in crate::app::shell) fn form_input(
        &self,
        ui: &Widgets<'_>,
        field: Field,
        label: Msg,
    ) -> Div {
        let mut row = div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .w_full()
            .gap(ui.metrics.space.xs)
            .child(self.formatter.text(label));
        if let Some(input) = self.selfreg_view.inputs.get(&field) {
            row = row.child(
                Input::new(input)
                    .disabled(self.selfreg_view.busy)
                    .ramp(ui, Ramp::Body)
                    .w_full()
                    .min_w(px(0.)),
            );
        }
        row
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
fn source_msg(source: &wire::SelfregSignalSource) -> Msg {
    match source {
        wire::SelfregSignalSource::Monitor => Msg::SelfregSourceMonitor,
        wire::SelfregSignalSource::External { .. } => Msg::SelfregSourceExternal,
        wire::SelfregSignalSource::User
        | wire::SelfregSignalSource::Cli
        | wire::SelfregSignalSource::Tray
        | wire::SelfregSignalSource::Hotkey => Msg::SelfregSourceUser,
    }
}
