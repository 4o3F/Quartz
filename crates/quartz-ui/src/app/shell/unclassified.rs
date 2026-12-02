//! Unclassified queue tab on the Rules page: last-7-logical-days `query.unclassified`,
//! application/website/document group toggle, debounced search input, sorted list with localized hidden
//! entity labels, truncation notice, and per-row "Create rule…" handoff to the H4 rule editor.

use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, Window,
    assets::IconName,
    component::{
        Sizable as _,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use quartz_protocol::{query::UnclassifiedGroupBy, topic::LocalDate};

use super::{AppShell, Page, rule_editor::ms_to_duration};
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{ButtonContent, RampExt as _, Segment, SkeletonTone, Widgets},
    },
    format::{Arg, Msg},
    link::{LoadDataError, RequestCoreError},
    model::{
        LoadState, ProgressUpdate, RulesTab, UNCLASSIFIED_DEBOUNCE_DELAY, UnclassifiedEffect,
        UnclassifiedEntityKind, UnclassifiedList, UnclassifiedRow, ValidateUnclassifiedSearchError,
        unclassified_last_seven_days,
    },
};

/// Static skeleton row count while loading the unclassified queue.
const SKELETON_UNCLASSIFIED_ROWS: usize = 6;
/// Height of one static unclassified skeleton row in logical pixels.
const SKELETON_UNCLASSIFIED_HEIGHT: f32 = 44.;

impl AppShell {
    /// Current logical today from the live core snapshot, falling back to the loaded day date.
    pub(super) fn current_logical_today(&self) -> LocalDate {
        self.day_snapshot()
            .map(|snapshot| snapshot.logical_date)
            .unwrap_or_else(|| self.today_screen.day.date())
    }

    /// Synchronizes the unclassified search GPUI input entity when the Unclassified tab is active.
    pub(super) fn sync_unclassified_search_input_if_needed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Rules
            || self.rules_screen.rules.active_tab() != RulesTab::Unclassified
        {
            return;
        }
        if self.rules_screen.unclassified_search_input.state.is_some()
            && !self.rules_screen.unclassified_search_input.is_dirty()
        {
            return;
        }
        self.rules_screen.unclassified_search_input.mark_synced();
        let initial = self.rules_screen.unclassified.search_text().to_owned();
        let placeholder = self.formatter.text(Msg::RulesUnclassifiedSearchPlaceholder);
        if let Some(input) = self.rules_screen.unclassified_search_input.state.clone() {
            input.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx);
                if state.value() != initial {
                    state.set_value(initial, window, cx);
                }
            });
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        if !initial.is_empty() {
            input.update(cx, |state, cx| {
                state.set_value(initial, window, cx);
            });
        }
        cx.subscribe(&input, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value().to_string();
                this.set_unclassified_search(value, cx);
            }
        })
        .detach();
        self.rules_screen.unclassified_search_input.state = Some(input);
    }

    /// Refreshes the unclassified queue when opening or switching to the Unclassified tab.
    pub(super) fn open_unclassified_tab(&mut self, cx: &mut Context<Self>) {
        let today = self.current_logical_today();
        let effect = self.rules_screen.open_unclassified_tab(today);
        self.run_unclassified_effect(effect, cx);
    }

    /// Reloads the unclassified queue on explicit user request.
    pub(super) fn reload_unclassified(&mut self, cx: &mut Context<Self>) {
        let today = self.current_logical_today();
        let effect = self.rules_screen.reload_unclassified(today);
        self.run_unclassified_effect(effect, cx);
        cx.notify();
    }

    fn set_unclassified_group_by(&mut self, group_by: UnclassifiedGroupBy, cx: &mut Context<Self>) {
        let today = self.current_logical_today();
        let effect = self.rules_screen.set_unclassified_group_by(group_by, today);
        self.run_unclassified_effect(effect, cx);
        cx.notify();
    }

    fn set_unclassified_search(&mut self, raw: String, cx: &mut Context<Self>) {
        let effect = self.rules_screen.unclassified.set_search(raw);
        self.run_unclassified_effect(effect, cx);
        cx.notify();
    }

    /// Handles a `day` topic change notification from the core link. When the Unclassified tab is
    /// visible and `date` falls inside the covered 7-day range, schedules a coalesced refresh.
    pub(crate) fn day_changed(&mut self, date: LocalDate, cx: &mut Context<Self>) {
        self.on_annotations_day_changed(date, cx);
        self.on_week_day_changed(date, cx);
        if self.page == Page::Rules
            && self.rules_screen.rules.active_tab() == RulesTab::Unclassified
        {
            let today = self.current_logical_today();
            let effect = self.rules_screen.unclassified.on_day_changed(date, today);
            self.run_unclassified_effect(effect, cx);
            cx.notify();
        } else {
            self.rules_screen.unclassified.mark_stale();
            if matches!(self.page, Page::Today | Page::Week) {
                cx.notify();
            }
        }
    }

    /// Refreshes or marks the unclassified queue stale after a rule save, import, toggle, or
    /// delete completes.
    pub(super) fn on_rules_mutated(&mut self, cx: &mut Context<Self>) {
        self.rules_screen.unclassified.mark_stale();
        if self.page == Page::Rules
            && self.rules_screen.rules.active_tab() == RulesTab::Unclassified
        {
            self.reload_unclassified(cx);
        }
        self.on_week_rules_mutated(cx);
    }

    fn run_unclassified_effect(&mut self, effect: UnclassifiedEffect, cx: &mut Context<Self>) {
        match effect {
            UnclassifiedEffect::None => {}
            UnclassifiedEffect::ScheduleQuery { generation } => {
                let delay = cx.background_executor().timer(UNCLASSIFIED_DEBOUNCE_DELAY);
                self.rules_screen.unclassified_query_task =
                    Some(cx.spawn(async move |this, cx| {
                        delay.await;
                        let _ = this.update(cx, |this, cx| {
                            let today = this.current_logical_today();
                            let next = this
                                .rules_screen
                                .unclassified
                                .trigger_debounced_query(generation, today);
                            this.run_unclassified_effect(next, cx);
                            cx.notify();
                        });
                    }));
            }
            UnclassifiedEffect::Query {
                request,
                range,
                generation,
            } => {
                let Some(link) = self.live.as_ref().map(|live| live.link.clone()) else {
                    self.rules_screen.unclassified.apply_loaded(
                        generation,
                        range,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                let (progress_tx, mut progress_rx) = tokio::sync::watch::channel(None);
                cx.spawn(async move |this, cx| {
                    while progress_rx.changed().await.is_ok() {
                        let Some(progress) = progress_rx.borrow_and_update().clone() else {
                            continue;
                        };
                        let keep_listening = this
                            .update(cx, |this, cx| {
                                if this
                                    .rules_screen
                                    .unclassified
                                    .apply_progress(generation, progress)
                                    == ProgressUpdate::Applied
                                {
                                    cx.notify();
                                    true
                                } else {
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !keep_listening {
                            break;
                        }
                    }
                })
                .detach();
                cx.spawn(async move |this, cx| {
                    let result = link.query_unclassified(request, progress_tx).await;
                    let _ = this.update(cx, |this, cx| {
                        this.rules_screen
                            .unclassified
                            .apply_loaded(generation, range, result);
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// Renders the Rules page "Unclassified" tab.
    pub(super) fn render_unclassified_section(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let space = &ui.metrics.space;
        let palette = ui.palette;

        let range = self
            .rules_screen
            .unclassified
            .loaded_range()
            .or_else(|| unclassified_last_seven_days(self.current_logical_today()));
        let range_label = match range {
            Some((start, end)) => {
                let last_day = end.yesterday().unwrap_or(end);
                self.formatter.week_range(start, last_day)
            }
            None => String::new(),
        };

        let group_toggle = ui.segmented_in_state(
            "unclassified-group-by",
            [
                Segment {
                    id: "unclassified-group-app",
                    label: self.formatter.text(Msg::RulesUnclassifiedGroupApp),
                    value: UnclassifiedGroupBy::App,
                },
                Segment {
                    id: "unclassified-group-website",
                    label: self.formatter.text(Msg::RulesUnclassifiedGroupWebsite),
                    value: UnclassifiedGroupBy::Website,
                },
                Segment {
                    id: "unclassified-group-document",
                    label: self.formatter.text(Msg::RulesUnclassifiedGroupDocument),
                    value: UnclassifiedGroupBy::Document,
                },
            ],
            self.rules_screen.unclassified.group_by(),
            crate::app::widgets::SegmentOptions {
                density: Density::Compact,
                ..Default::default()
            },
            |group_by| {
                cx.listener(move |this, _, _, cx| {
                    this.set_unclassified_group_by(group_by, cx);
                })
            },
        );

        let search_options = crate::app::widgets::InputOptions {
            density: Density::Compact,
            ..Default::default()
        };
        let search_content = match &self.rules_screen.unclassified_search_input.state {
            Some(input) => Input::new(input)
                .small()
                .appearance(false)
                .bordered(false)
                .p_0()
                .h(ui.line_height(Ramp::Body))
                .ramp(ui, Ramp::Body)
                .into_any_element(),
            None => div()
                .ramp(ui, Ramp::Body)
                .text_color(palette.text_tertiary)
                .child(self.formatter.text(Msg::RulesUnclassifiedSearchPlaceholder))
                .into_any_element(),
        };
        let search_input = div().w(px(220.)).max_w_full().child(
            ui.input(
                "unclassified-search-chrome",
                search_options,
                div()
                    .flex()
                    .items_center()
                    .gap(space.s)
                    .w_full()
                    .child(ui.icon(IconName::Search, Density::Compact, palette.text_tertiary))
                    .child(div().flex_1().min_w(px(0.)).child(search_content)),
            ),
        );

        let search_error = self.rules_screen.unclassified.search_error().map(|error| {
            let msg = match error {
                ValidateUnclassifiedSearchError::TooLong => Msg::RulesUnclassifiedSearchTooLong,
            };
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(palette.status_critical)
                .child(self.formatter.text(msg))
        });

        let toolbar = div()
            .flex()
            .flex_col()
            .gap(space.xs)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(space.s)
                    .child(group_toggle)
                    .child(search_input),
            )
            .children(search_error);

        let progress = self
            .rules_screen
            .unclassified
            .progress()
            .current()
            .map(|current| {
                let caption = self.formatter.text_with(
                    Msg::RulesUnclassifiedComputing,
                    &[
                        Arg::Value.with(&current.done.to_string()),
                        Arg::Count.with(&current.total.to_string()),
                    ],
                );
                let has_partial = self
                    .rules_screen
                    .unclassified
                    .partial()
                    .is_some_and(|list| !list.items.is_empty());
                let caption = if has_partial {
                    format!(
                        "{caption} · {}",
                        self.formatter.text(Msg::RulesUnclassifiedPartial)
                    )
                } else {
                    caption
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(space.xs)
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_secondary)
                            .child(caption)
                            .child(format!("{:.0}%", current.fraction() * 100.)),
                    )
                    .child(ui.progress(
                        current.fraction() * 100.,
                        crate::app::widgets::ProgressWeight::Standard,
                    ))
            });
        let body = match self.rules_screen.unclassified.state() {
            LoadState::Loading => {
                let partial = self
                    .rules_screen
                    .unclassified
                    .partial()
                    .filter(|list| !list.items.is_empty());
                match partial {
                    Some(list) => self
                        .render_unclassified_list(ui, list, cx)
                        .into_any_element(),
                    None => div()
                        .flex()
                        .flex_col()
                        .gap(space.xs)
                        .children((0..SKELETON_UNCLASSIFIED_ROWS).map(|_| {
                            ui.skeleton_block(SkeletonTone::Subtle)
                                .h(px(SKELETON_UNCLASSIFIED_HEIGHT))
                                .w_full()
                        }))
                        .into_any_element(),
                }
            }
            LoadState::Failed(error) => self
                .render_rules_error_block(
                    ui,
                    Msg::RulesUnclassifiedLoadFailedTitle,
                    if error.is_busy() {
                        Msg::DayBusy
                    } else {
                        Msg::RulesUnclassifiedLoadFailedMessage
                    },
                    error,
                    "retry-unclassified",
                    cx.listener(|this, _, _, cx| this.reload_unclassified(cx)),
                )
                .into_any_element(),
            LoadState::Stale => self
                .render_unclassified_stale_block(ui, cx)
                .into_any_element(),
            LoadState::Ready(list) => self
                .render_unclassified_list(ui, list, cx)
                .into_any_element(),
        };

        div()
            .id("rules-unclassified-pane")
            .flex()
            .flex_col()
            .gap(space.m)
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(space.s)
                    .child(
                        div()
                            .flex_1()
                            .ramp(ui, Ramp::Body)
                            .text_color(palette.text_secondary)
                            .child(self.formatter.text_with(
                                Msg::RulesUnclassifiedRange,
                                &[Arg::Range.with(&range_label)],
                            )),
                    )
                    .child(toolbar),
            )
            .children(progress)
            .child(ui.card().p(space.xs).child(body))
            .into_any_element()
    }

    fn render_unclassified_list(
        &self,
        ui: &Widgets<'_>,
        list: &UnclassifiedList,
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let mut container = div().flex().flex_col().gap(space.xxs);

        if list.truncated {
            container = container.child(self.render_truncated_notice(
                ui,
                Msg::RulesUnclassifiedTruncated,
                list.items.len(),
            ));
        }

        if list.items.is_empty() {
            let empty_msg = if self.rules_screen.unclassified.has_search_filter() {
                Msg::RulesUnclassifiedSearchEmpty
            } else {
                Msg::RulesUnclassifiedEmpty
            };
            return container.child(
                div()
                    .py(space.l)
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(empty_msg)),
            );
        }

        let mut hidden_apps = list
            .items
            .iter()
            .filter(|row| row.label == crate::model::UnclassifiedEntityLabel::HiddenApp);
        let grouped = hidden_apps.next().map(|first| {
            let mut row = first.clone();
            let mut count = 1;
            for hidden in hidden_apps {
                count += 1;
                row.active_ms = row.active_ms.saturating_add(hidden.active_ms);
            }
            (count, row)
        });
        container
            .children(
                list.items
                    .iter()
                    .filter(|row| row.label != crate::model::UnclassifiedEntityLabel::HiddenApp)
                    .enumerate()
                    .map(|(index, row)| self.render_unclassified_row(ui, index, row, None, cx)),
            )
            .children(grouped.map(|(count, row)| {
                self.render_unclassified_row(ui, list.items.len(), &row, Some(count), cx)
                    .into_any_element()
            }))
    }

    fn render_unclassified_row(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        row: &UnclassifiedRow,
        hidden_count: Option<usize>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let hidden = row.prefill.is_none();
        let icon = if hidden {
            IconName::Lock
        } else {
            match row.kind {
                UnclassifiedEntityKind::App => IconName::SquareTerminal,
                UnclassifiedEntityKind::Document => IconName::FileText,
                UnclassifiedEntityKind::Website => IconName::Globe,
            }
        };
        let label = hidden_count
            .map(|count| {
                self.formatter.text_with(
                    Msg::RulesHiddenAppCount,
                    &[Arg::Count.with(&count.to_string())],
                )
            })
            .unwrap_or_else(|| self.formatter.unclassified_entity_label(&row.label));
        let duration = self
            .formatter
            .detail_duration(ms_to_duration(row.active_ms));
        let action_content =
            ButtonContent::Label(self.formatter.text(Msg::RulesUnclassifiedActionCreateRule));
        let action_btn = match &row.prefill {
            Some(prefill) => {
                let prefill = prefill.clone();
                ui.button(
                    ("unclassified-create-rule", index),
                    Density::Compact,
                    action_content,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_prefilled_classification_rule_set(prefill.clone(), cx);
                }))
            }
            None => ui.disabled_button(
                ("unclassified-create-rule", index),
                Density::Compact,
                action_content,
            ),
        };

        div()
            .id(("unclassified-row", index))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(space.m)
            .px(space.m)
            .py(space.xs)
            .rounded(ui.metrics.radius.control)
            .hover(ui.subtle_hover())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(space.s)
                    .flex_1()
                    .min_w(px(0.))
                    .child(self.application_icon(
                        ui,
                        if hidden { None } else { row.app_id },
                        icon,
                        Density::Standard,
                        palette.text_secondary,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(0.))
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .ramp(ui, Ramp::Body)
                                    .text_color(palette.text_primary)
                                    .child(label),
                            )
                            .when(hidden, |text| {
                                text.child(
                                    div()
                                        .ramp(ui, Ramp::Caption)
                                        .text_color(palette.text_secondary)
                                        .child(
                                            self.formatter.text(Msg::RulesUnclassifiedHiddenHelp),
                                        ),
                                )
                            })
                            .children(row.secondary.as_ref().map(|meta| {
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .ramp(ui, Ramp::Caption)
                                    .font(ui.mono_font())
                                    .text_color(palette.text_secondary)
                                    .child(meta.clone())
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(space.m)
                    .child(
                        div()
                            .ramp(ui, Ramp::Body)
                            .tabular_figures()
                            .text_color(palette.text_secondary)
                            .child(duration),
                    )
                    .when(row.prefill.is_some(), |actions| actions.child(action_btn)),
            )
    }

    fn render_unclassified_stale_block(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        div()
            .flex()
            .flex_col()
            .gap(space.s)
            .p(space.s)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(space.s)
                    .child(ui.icon(
                        IconName::TriangleAlert,
                        Density::Standard,
                        ui.palette.status_caution,
                    ))
                    .child(
                        div()
                            .ramp(ui, Ramp::BodyStrong)
                            .text_color(ui.palette.text_primary)
                            .child(self.formatter.text(Msg::RulesStaleTitle)),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::RulesStaleMessage)),
            )
            .child(
                div().child(
                    ui.button(
                        "reload-stale-unclassified",
                        Density::Compact,
                        ButtonContent::Label(self.formatter.text(Msg::RulesActionReload)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.reload_unclassified(cx))),
                ),
            )
    }
}
