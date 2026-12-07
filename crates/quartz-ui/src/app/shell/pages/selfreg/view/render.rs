use super::*;
use crate::app::metrics::{Density, Ramp};
use crate::app::widgets::ChipTone;
use crate::app::widgets::{ButtonContent, ButtonStyle};
use crate::{
    app::widgets::{
        ControlState, EmptyOptions, HeaderOptions, InfoBarOptions, InfoBarStyle, RampExt as _,
        SkeletonTone, Widgets,
    },
    format::Arg,
};
use gpui_kit::{
    AnyElement, Div, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

impl SelfRegScreen {
    /// Focus dashboard from the approved web design.
    pub(in crate::app::shell) fn render_selfreg(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;
        let shell_focus_two_columns = self.context.nav.read(cx).focus_two_columns;

        let head = self.render_selfreg_head(ui, cx);
        if self.selfreg_view.tab == Tab::Policies {
            return self.policy_tree().render_policy_page(ui, head, cx);
        }
        let mut banners = div().flex().flex_col().gap(ui.metrics.space.s);
        if self.selfreg.page_error().is_some() {
            banners = banners.child(
                ui.info_bar(
                    InfoBarOptions {
                        style: InfoBarStyle::Critical,
                        title: Some(&shell_formatter.text(Msg::FocusLoadFailure)),
                        body: &shell_formatter.text(Msg::SettingsLoadFailedMessage),
                        code: None,
                        page: true,
                    },
                    Some(
                        self.selfreg_button(ui, "focus-retry", Msg::SelfregRetry, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.open_selfreg_page(cx)))
                            .into_any_element(),
                    ),
                    None,
                ),
            );
        } else if self.selfreg.conflicted() {
            banners = banners.child(
                ui.info_bar(
                    InfoBarOptions {
                        style: InfoBarStyle::Caution,
                        title: Some(&shell_formatter.text(Msg::FocusStateChanged)),
                        body: &shell_formatter.text(Msg::FocusReviewState),
                        code: None,
                        page: true,
                    },
                    Some(
                        ui.button(
                            "focus-latest",
                            Density::Compact,
                            ButtonContent::Label(shell_formatter.text(Msg::FocusShowLatest)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_selfreg_page(cx)))
                        .into_any_element(),
                    ),
                    None,
                ),
            );
        } else if self.selfreg.chains().iter().any(|s| !s.history_complete) {
            banners = banners.child(ui.info_bar(
                InfoBarOptions {
                    style: InfoBarStyle::Caution,
                    title: Some(&shell_formatter.text(Msg::FocusHistoryDeleted)),
                    body: &shell_formatter.text(Msg::FocusHistoryNotice),
                    code: None,
                    page: true,
                },
                None,
                None,
            ));
        } else if let Some(pending) = &self.selfreg.pending_notice() {
            let count = pending.count;
            let target = pending.target.clone();
            let name = &pending.name;
            banners = banners.child(
                ui.info_bar_with_icon(
                    InfoBarOptions {
                        style: InfoBarStyle::Info,
                        title: Some(&shell_formatter.text_with(
                            Msg::FocusPendingLabel,
                            &[Arg::Count.with(&count.to_string())],
                        )),
                        body: &format!(
                            "{} {} · {} · {name}",
                            shell_formatter.text(Msg::FocusLatest),
                            self.deadline_time(pending.at, cx),
                            shell_formatter.text(Msg::SelfregSourceMonitor)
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
                            ButtonContent::Label(shell_formatter.text(Msg::FocusOpenRuling)),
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
        if let Some(notice) = self.adjudication.state.notice {
            banners = banners.child(
                ui.info_bar(
                    InfoBarOptions {
                        style: InfoBarStyle::Neutral,
                        title: None,
                        body: &shell_formatter.text(notice),
                        code: None,
                        page: true,
                    },
                    None,
                    Some(
                        self.selfreg_button(ui, "dismiss-focus-notice", Msg::SelfregClose, cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.adjudication.state.notice = None;
                                cx.notify();
                            })),
                    ),
                ),
            );
        }
        let has_banners = self.selfreg.page_error().is_some()
            || self.selfreg.conflicted()
            || self.adjudication.state.notice.is_some()
            || self.selfreg.chains().iter().any(|s| !s.history_complete)
            || self.selfreg.pending_notice().is_some();
        let mut content = ui.dashboard_page(head, has_banners.then(|| banners.into_any_element()));
        if !self.selfreg_visible(cx) {
            content = content.child(shell_formatter.text(Msg::SelfregPageDisabled));
        } else if self.selfreg.page_loading() && self.selfreg.loaded_version().is_none() {
            let mut cards = div()
                .grid()
                .grid_cols(if shell_focus_two_columns { 2 } else { 1 })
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
            content = content.child(self.render_focus_cards(ui, cx));
        }
        let body = div().id("selfreg-scroll");
        #[cfg(feature = "preview")]
        let body = if let Some(scroll) = self.preview_scroll.as_ref() {
            body.track_scroll(scroll)
        } else {
            body
        };
        body.flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .overflow_y_scroll()
            .overflow_x_hidden()
            .child(content)
            .into_any_element()
    }
    fn render_selfreg_head(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let new_chain = ui
            .button_in_state(
                "new-chain",
                Density::Standard,
                ButtonContent::IconLabel(
                    gpui_kit::assets::IconName::Plus,
                    shell_formatter.text(Msg::SelfregNewChain),
                ),
                ButtonStyle::Standard,
                if matches!(self.selfreg_view.forms.form(), Some(Form::Chain(_))) {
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
                    label: shell_formatter.text(Msg::SelfregFocusTab),
                    count: None,
                },
                crate::app::widgets::Tab {
                    id: "policy-tab",
                    label: shell_formatter.text(Msg::SelfregPoliciesTab),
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
        ui.page_head(
            HeaderOptions {
                title: &shell_formatter.text(Msg::NavSelfreg),
                description: Some(&shell_formatter.text(Msg::FocusSubtitle)),
                meta: None,
            },
            if self.selfreg_view.tab == Tab::Policies {
                self.policy_tree().render_policy_head_action(ui, cx)
            } else {
                div().child(new_chain)
            },
            Some(div().id("selfreg-page-tabs").child(tabs)),
        )
        .into_any_element()
    }
    fn render_focus_cards(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;
        let shell_focus_two_columns = self.context.nav.read(cx).focus_two_columns;

        let mut list = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.rhythm.section_gap)
            .min_w(px(0.));
        if self.selfreg.chains().iter().all(|s| {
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
                            title: &shell_formatter.text(Msg::FocusNoChains),
                            description: Some(&shell_formatter.text(Msg::FocusCreateHint)),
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
                                    shell_formatter.text(Msg::SelfregNewChain),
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
            .grid_cols(if shell_focus_two_columns { 2 } else { 1 })
            .gap(ui.metrics.rhythm.card_gap);
        for (index, state) in self
            .selfreg
            .chains()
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
        if self.selfreg.page_error().is_none() {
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
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        if let Some(review) = &self.selfreg_view.review_timeline {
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
                                .child(shell_formatter.text(Msg::SelfregDailyReview)),
                        )
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_secondary)
                                .child(review.settlement.clone()),
                        )
                        .child(
                            self.selfreg_button(
                                ui,
                                "preview-early-settle",
                                Msg::SelfregEarlySettleAction,
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_selfreg_tab(Tab::Policies);
                                cx.notify();
                            })),
                        ),
                );
            for entry in &review.entries {
                let time = entry.time.clone();
                let kind = entry.kind;
                let text = entry.text.clone();
                let source = entry.source.clone();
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
                        .child(ui.chip(ChipTone::Neutral, shell_formatter.text(kind)))
                        .child(div().flex_1().child(text))
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_tertiary)
                                .child(source),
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
                    .child(shell_formatter.text(Msg::SelfregDailyReview)),
            );
        if let Some(day) = &self.selfreg.policies().review_day() {
            card = card.child(day.date.to_string());
        }
        if let Some(history) = &self.selfreg.history() {
            let dates = self.selfreg.review_days();
            let mut choices = div().flex().flex_wrap().gap(space.s);
            for (index, day) in dates.into_iter().enumerate() {
                choices = choices.child(
                    ui.button(
                        ("selfreg-review-day", index),
                        Density::Compact,
                        ButtonContent::Label(day.date.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selfreg_view.show_config_history = false;
                        this.selfreg
                            .policies_mut()
                            .set_review_day(Some(day.clone()));
                        this.open_selfreg_page(cx);
                    })),
                )
            }
            card = card.child(choices);
            let mut primary_events = Vec::new();
            let mut config_events = Vec::new();
            for event in history.events.iter().filter(|e| {
                self.selfreg
                    .policies()
                    .review_day()
                    .as_ref()
                    .is_some_and(|d| e.logical_day == *d)
            }) {
                if is_config_history_event(event.payload.kind()) {
                    config_events.push(event);
                } else {
                    primary_events.push(event);
                }
            }
            for (index, event) in primary_events.into_iter().enumerate() {
                card = card.child(self.render_history_row(
                    ("selfreg-history", index),
                    event,
                    shell_formatter,
                    space.s,
                    cx,
                ));
            }
            if !config_events.is_empty() {
                let count = config_events.len().to_string();
                let expanded = self.selfreg_view.show_config_history;
                let toggle_label = shell_formatter.text_with(
                    if expanded {
                        Msg::SelfregHistoryHideConfig
                    } else {
                        Msg::SelfregHistoryShowConfig
                    },
                    &[Arg::Count.with(&count)],
                );
                card = card.child(
                    ui.button(
                        "selfreg-history-config-toggle",
                        Density::Compact,
                        ButtonContent::Label(toggle_label),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selfreg_view.show_config_history =
                            !this.selfreg_view.show_config_history;
                        cx.notify();
                    })),
                );
                if expanded {
                    for (index, event) in config_events.into_iter().enumerate() {
                        card = card.child(self.render_history_row(
                            ("selfreg-history-config", index),
                            event,
                            shell_formatter,
                            space.s,
                            cx,
                        ));
                    }
                }
            }
        }
        if let Some(review) = &self.selfreg.review() {
            let settled = review
                .policies
                .iter()
                .filter(|p| p.result != wire::selfreg::PolicyCheckResult::Unknown)
                .count();
            card = card.child(shell_formatter.text_with(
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
                            .child(shell_formatter.text(
                                crate::app::shell::pages::selfreg::policy_tree::result_msg(
                                    entry.result,
                                ),
                            ))
                            .child(
                                self.selfreg_button(
                                    ui,
                                    ("selfreg-early-settle", index),
                                    if self.selfreg.snapshot().as_ref().is_some_and(|s| {
                                        s.logical_day.date == review.logical_day.date
                                    }) {
                                        Msg::SelfregEarlySettleAction
                                    } else {
                                        Msg::SelfregSettle
                                    },
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.close_policy_panel(cx);
                                        this.show_policy_settlement(id.clone(), cx);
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
        cx: &gpui_kit::App,
    ) -> crate::app::widgets::Button {
        page_button(
            ui,
            id,
            label,
            self.context.env.read(cx).formatter,
            self.selfreg.busy() || !self.selfreg_visible(cx),
        )
    }
    pub(in crate::app::shell) fn selfreg_write_button<L>(
        &self,
        ui: &Widgets<'_>,
        id: impl Into<ElementId>,
        label: Msg,
        on_click: L,
        cx: &gpui_kit::App,
    ) -> crate::app::widgets::Button
    where
        L: Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    {
        let shell_formatter = self.context.env.read(cx).formatter;

        let label = if label == Msg::SelfregReserve {
            ButtonContent::DesignIconLabel(
                crate::app::icons::DesignIcon::CalendarClock,
                shell_formatter.text(label),
            )
        } else {
            ButtonContent::Label(shell_formatter.text(label))
        };
        if self.selfreg_write_ready(cx) {
            ui.button(id, Density::Compact, label).on_click(on_click)
        } else {
            ui.disabled_button(id, Density::Compact, label)
        }
    }
    fn selfreg_object_name(&self, id: &wire::selfreg::ProtocolObjectId) -> Option<&str> {
        for state in self.selfreg.chains() {
            match &state.definition {
                wire::selfreg::FocusDefinitionView::Chain { definition }
                    if definition.id == *id =>
                {
                    return Some(definition.name.as_str());
                }
                wire::selfreg::FocusDefinitionView::Reservation { definition }
                    if definition.id == *id =>
                {
                    return self.selfreg.chains().iter().find_map(|candidate| {
                        let wire::selfreg::FocusDefinitionView::Chain { definition: chain } =
                            &candidate.definition
                        else {
                            return None;
                        };
                        (chain.id == definition.target_chain).then_some(chain.name.as_str())
                    });
                }
                _ => {}
            }
        }
        if let Some(policy) = self
            .selfreg
            .policies()
            .library()
            .iter()
            .find(|policy| policy.definition.id == *id)
        {
            return Some(policy.definition.name.as_str());
        }
        if let Some(row) = self
            .selfreg
            .policies()
            .rows()
            .iter()
            .find(|row| row.policy.definition.id == *id)
        {
            return Some(row.policy.definition.name.as_str());
        }
        if let Some(review) = self.selfreg.review()
            && let Some(entry) = review
                .policies
                .iter()
                .find(|entry| entry.policy.definition.id == *id)
        {
            return Some(entry.policy.definition.name.as_str());
        }
        None
    }

    fn render_history_row(
        &self,
        id: impl Into<ElementId>,
        event: &wire::selfreg::SelfregEventRecord,
        formatter: crate::format::Formatter,
        gap: gpui_kit::Pixels,
        cx: &Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let mut row = div()
            .id(id)
            .flex()
            .flex_wrap()
            .gap(gap)
            .child(self.deadline_time(event.at, cx))
            .child(formatter.text(history_event_msg(event.payload.kind())));
        if let Some(name) = self.selfreg_object_name(&event.object) {
            row = row.child(name.to_owned());
        }
        if let Some(source) = history_source_msg(&event.source) {
            row = row.child(formatter.text(source));
        }
        row
    }
}
pub(super) fn history_event_msg(kind: Option<wire::selfreg::ProtocolEventKind>) -> Msg {
    use wire::selfreg::ProtocolEventKind;
    match kind {
        Some(ProtocolEventKind::ChainCreated) => Msg::SelfregHistoryChainCreated,
        Some(ProtocolEventKind::ChainUpdated) => Msg::SelfregHistoryChainUpdated,
        Some(ProtocolEventKind::ChainArchived) => Msg::SelfregHistoryChainArchived,
        Some(ProtocolEventKind::ReservationCreated) => Msg::SelfregHistoryReservationCreated,
        Some(ProtocolEventKind::ReservationUpdated) => Msg::SelfregHistoryReservationUpdated,
        Some(ProtocolEventKind::ReservationArchived) => Msg::SelfregHistoryReservationArchived,
        Some(ProtocolEventKind::SessionStarted) => Msg::SelfregHistorySessionStarted,
        Some(ProtocolEventKind::SessionCompleted) => Msg::SelfregHistoryComplete,
        Some(ProtocolEventKind::SessionAbandoned) => Msg::SelfregHistorySessionAbandoned,
        Some(ProtocolEventKind::ReservationMade) => Msg::SelfregHistoryReservationMade,
        Some(ProtocolEventKind::ReservationAdvanced) => Msg::SelfregHistoryReservationAdvanced,
        Some(ProtocolEventKind::ReservationFulfilled) => Msg::SelfregHistoryReservationFulfilled,
        Some(ProtocolEventKind::ReservationExpired) => Msg::SelfregHistoryReservationExpired,
        Some(ProtocolEventKind::ViolationSuspected) => Msg::SelfregHistoryViolationSuspected,
        Some(ProtocolEventKind::JudgedAllow) => Msg::SelfregHistoryJudgedAllow,
        Some(ProtocolEventKind::JudgedFail) => Msg::SelfregHistoryJudgedFail,
        Some(ProtocolEventKind::ChainReset) => Msg::SelfregHistoryChainReset,
        Some(ProtocolEventKind::PolicyCreated) => Msg::SelfregHistoryPolicyCreated,
        Some(ProtocolEventKind::PolicyUpdated) => Msg::SelfregHistoryPolicyUpdated,
        Some(ProtocolEventKind::PolicyLit) => Msg::SelfregHistoryPolicyLit,
        Some(ProtocolEventKind::PoliciesExtinguished) => Msg::SelfregHistoryPoliciesExtinguished,
        Some(ProtocolEventKind::EvidenceRecorded) => Msg::SelfregHistoryEvidenceRecorded,
        Some(ProtocolEventKind::SettlementDeferred) => Msg::SelfregHistorySettlementDeferred,
        Some(ProtocolEventKind::PolicySettled) => Msg::SelfregHistoryPolicySettled,
        Some(ProtocolEventKind::HistoryRedacted) => Msg::SelfregHistoryRedacted,
        Some(ProtocolEventKind::PolicyStrengthened) => Msg::SelfregHistoryPolicyStrengthened,
        Some(ProtocolEventKind::PolicyFrozen) => Msg::SelfregHistoryPolicyFrozen,
        Some(ProtocolEventKind::PolicyUnfrozen) => Msg::SelfregHistoryPolicyUnfrozen,
        Some(ProtocolEventKind::PolicyStrengthReset) => Msg::SelfregHistoryPolicyStrengthReset,
        Some(ProtocolEventKind::PolicyGroupCreated) => Msg::SelfregHistoryPolicyGroupCreated,
        Some(ProtocolEventKind::PolicyGroupMemberFailed) => {
            Msg::SelfregHistoryPolicyGroupMemberFailed
        }
        Some(ProtocolEventKind::PolicyGroupMemberRelit) => {
            Msg::SelfregHistoryPolicyGroupMemberRelit
        }
        None => Msg::SelfregHistoryRecord,
    }
}
pub(super) fn is_config_history_event(kind: Option<wire::selfreg::ProtocolEventKind>) -> bool {
    use wire::selfreg::ProtocolEventKind;
    matches!(
        kind,
        Some(
            ProtocolEventKind::ChainCreated
                | ProtocolEventKind::ChainUpdated
                | ProtocolEventKind::ChainArchived
                | ProtocolEventKind::ReservationCreated
                | ProtocolEventKind::ReservationUpdated
                | ProtocolEventKind::ReservationArchived
                | ProtocolEventKind::PolicyCreated
                | ProtocolEventKind::PolicyUpdated
                | ProtocolEventKind::PolicyGroupCreated
                | ProtocolEventKind::EvidenceRecorded
                | ProtocolEventKind::HistoryRedacted
        )
    )
}
pub(super) fn history_source_msg(source: &wire::selfreg::SelfregSignalSource) -> Option<Msg> {
    match source {
        wire::selfreg::SelfregSignalSource::User => None,
        wire::selfreg::SelfregSignalSource::Hotkey => Some(Msg::SelfregSourceHotkey),
        wire::selfreg::SelfregSignalSource::Tray => Some(Msg::SelfregSourceTray),
        wire::selfreg::SelfregSignalSource::Cli => Some(Msg::SelfregSourceCli),
        wire::selfreg::SelfregSignalSource::Monitor => Some(Msg::SelfregSourceMonitor),
        wire::selfreg::SelfregSignalSource::External { .. } => Some(Msg::SelfregSourceExternal),
    }
}

pub(in crate::app::shell::pages::selfreg) fn page_button(
    ui: &Widgets<'_>,
    id: impl Into<ElementId>,
    label: Msg,
    formatter: crate::format::Formatter,
    disabled: bool,
) -> crate::app::widgets::Button {
    let label = if label == Msg::SelfregReserve {
        ButtonContent::DesignIconLabel(
            crate::app::icons::DesignIcon::CalendarClock,
            formatter.text(label),
        )
    } else {
        ButtonContent::Label(formatter.text(label))
    };
    if disabled {
        ui.disabled_button(id, Density::Compact, label)
    } else {
        ui.button(id, Density::Compact, label)
    }
}
