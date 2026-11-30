use super::super::Frame;
use super::*;
use crate::app::preview::FocusPreviewState;
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{
            ButtonContent, ButtonStyle, ChipTone, ControlState, EmptyOptions, HeaderOptions,
            InfoBarOptions, InfoBarStyle, RampExt as _, Segment, SkeletonTone, Widgets,
        },
    },
    format::Arg,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Div, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, component::input::Input, div, px,
};

impl AppShell {
    /// Focus dashboard from the approved web design.
    pub(in crate::app::shell) fn render_selfreg(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let new_chain = ui
            .button_in_state(
                "new-chain",
                Density::Standard,
                ButtonContent::IconLabel(
                    gpui_kit::assets::IconName::Plus,
                    self.formatter.text(Msg::SelfregNewChain),
                ),
                ButtonStyle::Standard,
                if matches!(self.selfreg_view.form, Some(Form::Chain(_))) {
                    ControlState::Pressed
                } else {
                    ControlState::Rest
                },
            )
            .on_click(cx.listener(|this, _, window, cx| this.edit_chain(None, window, cx)));
        let tabs = ui.tabs(
            "selfreg-tabs",
            [
                crate::app::widgets::Tab {
                    id: "focus-tab",
                    label: self.formatter.text(Msg::SelfregFocusTab),
                    count: None,
                },
                crate::app::widgets::Tab {
                    id: "policy-tab",
                    label: self.formatter.text(Msg::SelfregPoliciesTab),
                    count: None,
                },
            ],
            usize::from(self.selfreg_view.tab == Tab::Policies),
            |index| {
                cx.listener(move |this, _, _, cx| {
                    this.select_selfreg_tab(if index == 0 {
                        Tab::Focus
                    } else {
                        Tab::Policies
                    });
                    cx.notify();
                })
            },
        );
        let head = ui.page_head(
            HeaderOptions {
                title: &self.formatter.text(Msg::NavSelfreg),
                description: Some(&self.formatter.text(Msg::R6Subtitle)),
                meta: None,
            },
            div().child(new_chain),
            Some(div().id("selfreg-page-tabs").child(tabs)),
        );
        let mut banners = div().flex().flex_col().gap(ui.metrics.space.s);
        if self.selfreg_view.error.is_some() {
            banners = banners.child(
                ui.info_bar(
                    InfoBarOptions {
                        style: InfoBarStyle::Critical,
                        title: Some(&self.formatter.text(Msg::R6LoadFailure)),
                        body: &self.formatter.text(Msg::R6CoreRetry),
                        code: None,
                        page: true,
                    },
                    Some(
                        self.selfreg_button(ui, "focus-retry", Msg::SelfregRetry)
                            .on_click(cx.listener(|this, _, _, cx| this.open_selfreg_page(cx)))
                            .into_any_element(),
                    ),
                    None,
                ),
            );
        } else if self.selfreg.conflicted {
            banners = banners.child(
                ui.info_bar(
                    InfoBarOptions {
                        style: InfoBarStyle::Caution,
                        title: Some(&self.formatter.text(Msg::R6StateChanged)),
                        body: &self.formatter.text(Msg::R6ReviewState),
                        code: None,
                        page: true,
                    },
                    Some(
                        ui.button(
                            "focus-latest",
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::R6ShowLatest)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_selfreg_page(cx)))
                        .into_any_element(),
                    ),
                    None,
                ),
            );
        } else if self.selfreg.chains.iter().any(|s| !s.history_complete) {
            banners = banners.child(ui.info_bar(
                InfoBarOptions {
                    style: InfoBarStyle::Caution,
                    title: Some(&self.formatter.text(Msg::R6HistoryDeleted)),
                    body: &self.formatter.text(Msg::R6HistoryNotice),
                    code: None,
                    page: true,
                },
                None,
                None,
            ));
        } else if !matches!(
            self.selfreg_view.preview,
            Some(FocusPreviewState::Cards | FocusPreviewState::Loading | FocusPreviewState::Empty)
        ) && let Some((state, pending)) = self
            .selfreg
            .chains
            .iter()
            .flat_map(|state| state.pending.iter().map(move |pending| (state, pending)))
            .max_by_key(|(_, pending)| pending.at)
        {
            let count = self
                .selfreg
                .chains
                .iter()
                .map(|s| s.pending.len())
                .sum::<usize>();
            let target = pending.target.clone();
            let name = match &state.definition {
                wire::FocusDefinitionView::Chain { definition } => definition.name.as_str(),
                _ => "",
            };
            banners = banners.child(
                ui.info_bar_with_icon(
                    InfoBarOptions {
                        style: InfoBarStyle::Info,
                        title: Some(&self.formatter.text_with(
                            Msg::R6PendingLabel,
                            &[Arg::Count.with(&count.to_string())],
                        )),
                        body: &format!(
                            "{} {} · {} · {name}",
                            self.formatter.text(Msg::R6Latest),
                            self.deadline_time(pending.at),
                            self.formatter.text(Msg::SelfregSourceMonitor)
                        ),
                        code: None,
                        page: true,
                    },
                    Some(
                        ui.design_icon(
                            crate::app::icons::DesignIcon::Gavel,
                            Density::Standard,
                            ui.palette.accent_fill,
                        )
                        .into_any_element(),
                    ),
                    Some(
                        ui.accent_button(
                            "focus-open-ruling",
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::R6OpenRuling)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.review_intent(target.clone());
                            cx.notify();
                        }))
                        .into_any_element(),
                    ),
                    None,
                ),
            );
        }
        if let Some(notice) = self.adjudication.notice {
            banners = banners.child(
                ui.info_bar(
                    InfoBarOptions {
                        style: InfoBarStyle::Neutral,
                        title: None,
                        body: &self.formatter.text(notice),
                        code: None,
                        page: true,
                    },
                    None,
                    Some(
                        self.selfreg_button(ui, "dismiss-focus-notice", Msg::SelfregClose)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.adjudication.notice = None;
                                cx.notify();
                            })),
                    ),
                ),
            );
        }
        let has_banners = self.selfreg_view.error.is_some()
            || self.selfreg.conflicted
            || self.adjudication.notice.is_some()
            || self.selfreg.chains.iter().any(|s| !s.history_complete)
            || (!matches!(
                self.selfreg_view.preview,
                Some(
                    FocusPreviewState::Cards
                        | FocusPreviewState::Loading
                        | FocusPreviewState::Empty
                )
            ) && self.selfreg.chains.iter().any(|s| !s.pending.is_empty()));
        let mut content = ui.dashboard_page(head, has_banners.then(|| banners.into_any_element()));
        if !self.selfreg_visible() {
            content = content.child(self.formatter.text(Msg::SelfregPageDisabled));
        } else if self.selfreg_view.loading && self.selfreg_view.loaded_version.is_none() {
            let mut cards = div()
                .grid()
                .grid_cols(if frame.focus_two_columns { 2 } else { 1 })
                .gap(ui.metrics.rhythm.card_gap);
            for _ in 0..3 {
                cards = cards.child(
                    ui.card()
                        .flex()
                        .flex_col()
                        .w_full()
                        .p(ui.metrics.rhythm.card_padding)
                        .gap(ui.metrics.space.m)
                        .child(ui.skeleton(px(120.), px(16.)))
                        .child(ui.skeleton(px(80.), px(32.)))
                        .child(ui.skeleton(px(240.), px(12.)))
                        .child(ui.skeleton_block(SkeletonTone::Subtle).w_full().h(px(56.)))
                        .child(ui.skeleton(px(110.), px(32.))),
                );
            }
            content = content.child(cards);
        } else if self.selfreg_view.tab == Tab::Focus {
            content = content.child(self.render_focus_cards(ui, frame, cx));
        } else {
            content = content.child(self.render_policy_tree(ui, cx));
        }
        if matches!(self.selfreg_view.form, Some(Form::Policy(_))) {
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
    fn render_focus_cards(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut list = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.rhythm.section_gap)
            .min_w(px(0.));
        if self
            .selfreg
            .chains
            .iter()
            .all(|s| s.archived || !matches!(s.definition, wire::FocusDefinitionView::Chain { .. }))
        {
            return list
                .child(
                    ui.empty(
                        EmptyOptions {
                            title: &self.formatter.text(Msg::R6NoChains),
                            description: Some(&self.formatter.text(Msg::R6CreateHint)),
                            compact: false,
                        },
                        ui.icon(
                            gpui_kit::assets::IconName::Target,
                            Density::Standard,
                            ui.palette.text_secondary,
                        ),
                        Some(
                            ui.accent_button(
                                "empty-new-chain",
                                Density::Standard,
                                ButtonContent::IconLabel(
                                    gpui_kit::assets::IconName::Plus,
                                    self.formatter.text(Msg::SelfregNewChain),
                                ),
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.edit_chain(None, window, cx)
                                }),
                            )
                            .into_any_element(),
                        ),
                    ),
                )
                .into_any_element();
        }
        let mut grid = div()
            .grid()
            .grid_cols(if frame.focus_two_columns { 2 } else { 1 })
            .gap(ui.metrics.rhythm.card_gap);
        for (index, state) in self
            .selfreg
            .chains
            .iter()
            .filter(|state| !state.archived)
            .enumerate()
        {
            if matches!(state.definition, wire::FocusDefinitionView::Chain { .. }) {
                grid = grid.child(
                    div()
                        .min_w(px(0.))
                        .child(self.render_focus_chain_card(ui, index, state, cx)),
                );
            }
        }
        list = list.child(grid);
        if self.selfreg_view.error.is_none() {
            list = list.child(self.render_daily_review(ui, cx));
        }
        list.into_any_element()
    }
    pub(in crate::app::shell) fn focus_well(&self, ui: &Widgets<'_>) -> Div {
        div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .gap(ui.metrics.space.xxs)
            .p(ui.metrics.space.m)
            .bg(ui.palette.fill_layer)
            .border_1()
            .border_color(ui.palette.stroke_divider)
            .rounded(ui.metrics.radius.control)
    }
    fn render_daily_review(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        if self.selfreg_view.preview.is_some() {
            let mut card = ui
                .card()
                .flex()
                .flex_col()
                .min_w(px(0.))
                .gap(space.s)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space.s)
                        .px(ui.metrics.rhythm.card_padding)
                        .pt(space.m)
                        .child(
                            div()
                                .flex_1()
                                .ramp(ui, Ramp::BodyStrong)
                                .child(self.formatter.text(Msg::SelfregDailyReview)),
                        )
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_secondary)
                                .child(self.formatter.text(Msg::R6ReviewSettled)),
                        )
                        .child(
                            self.selfreg_button(
                                ui,
                                "preview-early-settle",
                                Msg::SelfregEarlySettleAction,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_selfreg_tab(Tab::Policies);
                                cx.notify();
                            })),
                        ),
                );
            for (time, kind, text, source) in [
                (
                    "19:12",
                    Msg::SelfregHistoryComplete,
                    Msg::R6ReviewNode,
                    Msg::R6Timer,
                ),
                (
                    "17:40",
                    Msg::SelfregHistoryJudgment,
                    Msg::R6ReviewRuling,
                    Msg::R6You,
                ),
                (
                    "08:12",
                    Msg::SelfregHistoryRecord,
                    Msg::R6ReviewProtocol,
                    Msg::R6PhoneRun,
                ),
            ] {
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space.s)
                        .px(ui.metrics.rhythm.card_padding)
                        .py(space.s)
                        .child(
                            div()
                                .w(px(44.))
                                .text_color(ui.palette.text_secondary)
                                .child(time),
                        )
                        .child(ui.chip(ChipTone::Neutral, self.formatter.text(kind)))
                        .child(div().flex_1().child(self.formatter.text(text)))
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_tertiary)
                                .child(self.formatter.text(source)),
                        ),
                );
            }
            return card;
        }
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
        let label = if label == Msg::SelfregReserve {
            ButtonContent::DesignIconLabel(
                crate::app::icons::DesignIcon::CalendarClock,
                self.formatter.text(label),
            )
        } else {
            ButtonContent::Label(self.formatter.text(label))
        };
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
        let label = if label == Msg::SelfregReserve {
            ButtonContent::DesignIconLabel(
                crate::app::icons::DesignIcon::CalendarClock,
                self.formatter.text(label),
            )
        } else {
            ButtonContent::Label(self.formatter.text(label))
        };
        if self.selfreg_write_ready() {
            ui.button(id, Density::Compact, label).on_click(on_click)
        } else {
            ui.disabled_button(id, Density::Compact, label)
        }
    }
    pub(in crate::app::shell) fn deadline_time(&self, at: i64) -> String {
        if self.selfreg_view.preview.is_some() {
            let minutes = at.div_euclid(60_000).rem_euclid(24 * 60);
            return format!("{:02}:{:02}", minutes / 60, minutes % 60);
        }
        let cycle = self
            .live
            .as_ref()
            .and_then(|live| live.snapshot.locale.as_ref().map(|l| l.hour_cycle));
        self.formatter
            .backup_timestamp(at, &jiff::tz::TimeZone::system(), cycle)
            .unwrap_or_else(|| at.to_string())
    }
    pub(super) fn deadline_label(&self, at: i64) -> String {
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
                            label: self.formatter.text(Msg::R6TaskOpen),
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
