use super::super::Frame;
use super::*;
#[cfg(feature = "preview")]
use crate::app::preview::FocusPreviewState;
#[cfg(feature = "preview")]
use crate::app::widgets::ChipTone;
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{
            ButtonContent, ButtonStyle, ControlState, EmptyOptions, HeaderOptions, InfoBarOptions,
            InfoBarStyle, RampExt as _, SkeletonTone, Widgets,
        },
    },
    format::Arg,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Div, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

impl AppShell {
    /// Focus dashboard from the approved web design.
    pub(in crate::app::shell) fn render_selfreg(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let head = self.render_selfreg_head(ui, cx);
        if self.selfreg_screen.selfreg_view.tab == Tab::Policies {
            return self.render_policy_page(ui, head, frame, cx);
        }
        #[cfg(not(feature = "preview"))]
        let show_pending_banner = true;
        #[cfg(feature = "preview")]
        let show_pending_banner = !matches!(
            self.selfreg_screen.selfreg_view.preview,
            Some(FocusPreviewState::Cards | FocusPreviewState::Loading | FocusPreviewState::Empty)
        );
        let mut banners = div().flex().flex_col().gap(ui.metrics.space.s);
        if self.selfreg_screen.selfreg_view.error.is_some() {
            banners = banners.child(
                ui.info_bar(
                    InfoBarOptions {
                        style: InfoBarStyle::Critical,
                        title: Some(&self.formatter.text(Msg::FocusLoadFailure)),
                        body: &self.formatter.text(Msg::SettingsLoadFailedMessage),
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
        } else if self.selfreg_screen.selfreg.conflicted {
            banners = banners.child(
                ui.info_bar(
                    InfoBarOptions {
                        style: InfoBarStyle::Caution,
                        title: Some(&self.formatter.text(Msg::FocusStateChanged)),
                        body: &self.formatter.text(Msg::FocusReviewState),
                        code: None,
                        page: true,
                    },
                    Some(
                        ui.button(
                            "focus-latest",
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::FocusShowLatest)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_selfreg_page(cx)))
                        .into_any_element(),
                    ),
                    None,
                ),
            );
        } else if self
            .selfreg_screen
            .selfreg
            .chains
            .iter()
            .any(|s| !s.history_complete)
        {
            banners = banners.child(ui.info_bar(
                InfoBarOptions {
                    style: InfoBarStyle::Caution,
                    title: Some(&self.formatter.text(Msg::FocusHistoryDeleted)),
                    body: &self.formatter.text(Msg::FocusHistoryNotice),
                    code: None,
                    page: true,
                },
                None,
                None,
            ));
        } else if show_pending_banner
            && let Some((state, pending)) = self
                .selfreg_screen
                .selfreg
                .chains
                .iter()
                .flat_map(|state| state.pending.iter().map(move |pending| (state, pending)))
                .max_by_key(|(_, pending)| pending.at)
        {
            let count = self
                .selfreg_screen
                .selfreg
                .chains
                .iter()
                .map(|s| s.pending.len())
                .sum::<usize>();
            let target = pending.target.clone();
            let name = match &state.definition {
                wire::selfreg::FocusDefinitionView::Chain { definition } => {
                    definition.name.as_str()
                }
                _ => "",
            };
            banners = banners.child(
                ui.info_bar_with_icon(
                    InfoBarOptions {
                        style: InfoBarStyle::Info,
                        title: Some(&self.formatter.text_with(
                            Msg::FocusPendingLabel,
                            &[Arg::Count.with(&count.to_string())],
                        )),
                        body: &format!(
                            "{} {} · {} · {name}",
                            self.formatter.text(Msg::FocusLatest),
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
                            ButtonContent::Label(self.formatter.text(Msg::FocusOpenRuling)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selfreg_screen.review_intent(target.clone());
                            cx.notify();
                        }))
                        .into_any_element(),
                    ),
                    None,
                ),
            );
        }
        if let Some(notice) = self.selfreg_screen.adjudication.notice {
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
                                this.selfreg_screen.adjudication.notice = None;
                                cx.notify();
                            })),
                    ),
                ),
            );
        }
        let has_banners = self.selfreg_screen.selfreg_view.error.is_some()
            || self.selfreg_screen.selfreg.conflicted
            || self.selfreg_screen.adjudication.notice.is_some()
            || self
                .selfreg_screen
                .selfreg
                .chains
                .iter()
                .any(|s| !s.history_complete)
            || (show_pending_banner
                && self
                    .selfreg_screen
                    .selfreg
                    .chains
                    .iter()
                    .any(|s| !s.pending.is_empty()));
        let mut content = ui.dashboard_page(head, has_banners.then(|| banners.into_any_element()));
        if !self.selfreg_visible() {
            content = content.child(self.formatter.text(Msg::SelfregPageDisabled));
        } else if self.selfreg_screen.selfreg_view.loading
            && self.selfreg_screen.selfreg_view.loaded_version.is_none()
        {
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
        } else {
            content = content.child(self.render_focus_cards(ui, frame, cx));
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
    fn render_selfreg_head(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> AnyElement {
        let new_chain = ui
            .button_in_state(
                "new-chain",
                Density::Standard,
                ButtonContent::IconLabel(
                    gpui_kit::assets::IconName::Plus,
                    self.formatter.text(Msg::SelfregNewChain),
                ),
                ButtonStyle::Standard,
                if matches!(self.selfreg_screen.selfreg_view.form, Some(Form::Chain(_))) {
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
            usize::from(self.selfreg_screen.selfreg_view.tab == Tab::Policies),
            |index| {
                cx.listener(move |this, _, _, cx| {
                    this.selfreg_screen.select_selfreg_tab(if index == 0 {
                        Tab::Focus
                    } else {
                        Tab::Policies
                    });
                    cx.notify();
                })
            },
        );
        ui.page_head(
            HeaderOptions {
                title: &self.formatter.text(Msg::NavSelfreg),
                description: Some(&self.formatter.text(Msg::FocusSubtitle)),
                meta: None,
            },
            if self.selfreg_screen.selfreg_view.tab == Tab::Policies {
                self.render_policy_head_action(ui, cx)
            } else {
                div().child(new_chain)
            },
            Some(div().id("selfreg-page-tabs").child(tabs)),
        )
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
        if self.selfreg_screen.selfreg.chains.iter().all(|s| {
            s.archived
                || !matches!(
                    s.definition,
                    wire::selfreg::FocusDefinitionView::Chain { .. }
                )
        }) {
            return list
                .child(
                    ui.empty(
                        EmptyOptions {
                            title: &self.formatter.text(Msg::FocusNoChains),
                            description: Some(&self.formatter.text(Msg::FocusCreateHint)),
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
            .selfreg_screen
            .selfreg
            .chains
            .iter()
            .filter(|state| !state.archived)
            .enumerate()
        {
            if matches!(
                state.definition,
                wire::selfreg::FocusDefinitionView::Chain { .. }
            ) {
                grid = grid.child(
                    div()
                        .min_w(px(0.))
                        .child(self.render_focus_chain_card(ui, index, state, cx)),
                );
            }
        }
        list = list.child(grid);
        if self.selfreg_screen.selfreg_view.error.is_none() {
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
        #[cfg(feature = "preview")]
        if self.selfreg_screen.selfreg_view.is_focus_preview() {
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
                                .child(self.formatter.text(Msg::SampleFocusReviewSettled)),
                        )
                        .child(
                            self.selfreg_button(
                                ui,
                                "preview-early-settle",
                                Msg::SelfregEarlySettleAction,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selfreg_screen.select_selfreg_tab(Tab::Policies);
                                cx.notify();
                            })),
                        ),
                );
            for (time, kind, text, source) in [
                (
                    "19:12",
                    Msg::SelfregHistoryComplete,
                    Msg::SampleFocusReviewNode,
                    Msg::SampleFocusReviewTimer,
                ),
                (
                    "17:40",
                    Msg::SelfregHistoryJudgment,
                    Msg::SampleFocusReviewRuling,
                    Msg::SampleFocusReviewUser,
                ),
                (
                    "08:12",
                    Msg::SelfregHistoryRecord,
                    Msg::SampleFocusReviewProtocol,
                    Msg::SampleFocusPhoneSource,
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
        if let Some(day) = &self.selfreg_screen.selfreg_view.review_day {
            card = card.child(day.date.to_string());
        }
        if let Some(history) = &self.selfreg_screen.selfreg.history {
            let mut dates = history
                .events
                .iter()
                .map(|e| e.logical_day.clone())
                .collect::<Vec<_>>();
            dates.sort_by_key(|d| d.start_utc_ms);
            dates.dedup_by_key(|d| d.start_utc_ms);
            if let Some(snapshot) = &self.selfreg_screen.selfreg.snapshot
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
                        this.selfreg_screen.selfreg_view.review_day = Some(day.clone());
                        this.open_selfreg_page(cx);
                    })),
                )
            }
            card = card.child(choices);
            for (index, event) in history
                .events
                .iter()
                .filter(|e| {
                    self.selfreg_screen
                        .selfreg_view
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
        if let Some(review) = &self.selfreg_screen.selfreg.review {
            let settled = review
                .policies
                .iter()
                .filter(|p| p.result != wire::selfreg::PolicyCheckResult::Unknown)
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
                                    if self.selfreg_screen.selfreg.snapshot.as_ref().is_some_and(
                                        |s| s.logical_day.date == review.logical_day.date,
                                    ) {
                                        Msg::SelfregEarlySettleAction
                                    } else {
                                        Msg::SelfregSettle
                                    },
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.selfreg_screen.close_policy_panel();
                                        this.selfreg_screen.selfreg_view.panel =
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
        if self.selfreg_screen.selfreg_view.busy || !self.selfreg_visible() {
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
        #[cfg(feature = "preview")]
        if self.selfreg_screen.selfreg_view.is_focus_preview() {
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
        let minutes = u64::try_from(
            at.saturating_sub(self.selfreg_screen.selfreg_view.display_at)
                .max(0),
        )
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
}
fn source_msg(source: &wire::selfreg::SelfregSignalSource) -> Msg {
    match source {
        wire::selfreg::SelfregSignalSource::Monitor => Msg::SelfregSourceMonitor,
        wire::selfreg::SelfregSignalSource::External { .. } => Msg::SelfregSourceExternal,
        wire::selfreg::SelfregSignalSource::User
        | wire::selfreg::SelfregSignalSource::Cli
        | wire::selfreg::SelfregSignalSource::Tray
        | wire::selfreg::SelfregSignalSource::Hotkey => Msg::SelfregSourceUser,
    }
}
