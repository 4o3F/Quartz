//! Unclassified queue tab on the Rules page: last-7-logical-days `query.unclassified`,
//! application/website/document group toggle, debounced search input, sorted list with localized hidden
//! entity labels, truncation notice, and per-row "Create rule…" handoff to the H4 rule editor.

use crate::format::rules::RulesFormat;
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
use quartz_schema::{query::UnclassifiedGroupBy, topic::LocalDate};

use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::pages::rules::{RulesScreen, host::RulesEvent, rule_editor::ms_to_duration},
        widgets::{ButtonContent, RampExt as _, Segment, SkeletonTone, Widgets},
    },
    format::{Arg, Msg},
    model::{
        LoadState, ProgressUpdate, RulesTab, UNCLASSIFIED_DEBOUNCE_DELAY, UnclassifiedEffect,
        UnclassifiedEntityKind, UnclassifiedList, UnclassifiedRow, UnclassifiedSpan,
        ValidateUnclassifiedSearchError,
    },
    request::{LoadDataError, RequestCoreError},
};

/// Static skeleton row count while loading the unclassified queue.
const SKELETON_UNCLASSIFIED_ROWS: usize = 6;
/// Height of one static unclassified skeleton row in logical pixels.
const SKELETON_UNCLASSIFIED_HEIGHT: f32 = 44.;

impl RulesScreen {
    /// Synchronizes the unclassified search GPUI input entity when the Unclassified tab is active.
    pub(in crate::app::shell) fn sync_unclassified_search_input_if_needed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell_page = self.context.nav.read(cx).page;
        let shell_formatter = self.context.env.read(cx).formatter;

        if !(shell_page == crate::app::shell::Page::Rules)
            || self.state.rules.active_tab() != RulesTab::Unclassified
        {
            return;
        }
        if self.state.unclassified_search_input.state.is_some()
            && !self.state.unclassified_search_input.is_dirty()
        {
            return;
        }
        self.state.unclassified_search_input.mark_synced();
        let initial = self.state.unclassified.search_text().to_owned();
        let placeholder = shell_formatter.text(Msg::RulesUnclassifiedSearchPlaceholder);
        if let Some(input) = self.state.unclassified_search_input.state.clone() {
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
        self.state.unclassified_search_input.state = Some(input);
    }

    /// Refreshes the unclassified queue when opening or switching to the Unclassified tab.
    pub(in crate::app::shell) fn open_unclassified_tab(&mut self, cx: &mut Context<Self>) {
        let shell_today = self.context.env.read(cx).today;

        let today = shell_today;
        let effect = self.state.open_unclassified_tab(today);
        self.run_unclassified_effect(effect, cx);
    }

    /// Opens the unclassified queue on one day, such as the day shown on Today.
    pub(in crate::app::shell) fn open_unclassified_for_day(
        &mut self,
        day: LocalDate,
        cx: &mut Context<Self>,
    ) {
        let today = self.context.env.read(cx).today;
        let effect = self.state.open_unclassified_for_day(day, today);
        self.run_unclassified_effect(effect, cx);
    }

    /// Reloads the unclassified queue on explicit user request.
    pub(in crate::app::shell) fn reload_unclassified(&mut self, cx: &mut Context<Self>) {
        let shell_today = self.context.env.read(cx).today;

        let today = shell_today;
        let effect = self.state.reload_unclassified(today);
        self.run_unclassified_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn set_unclassified_group_by(
        &mut self,
        group_by: UnclassifiedGroupBy,
        cx: &mut Context<Self>,
    ) {
        let shell_today = self.context.env.read(cx).today;

        let today = shell_today;
        let effect = self.state.set_unclassified_group_by(group_by, today);
        self.run_unclassified_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn set_unclassified_span(&mut self, span: UnclassifiedSpan, cx: &mut Context<Self>) {
        let today = self.context.env.read(cx).today;
        self.state.unclassified_query_task = None;
        let effect = self.state.unclassified.set_span(span, today);
        self.run_unclassified_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn set_unclassified_search(&mut self, raw: String, cx: &mut Context<Self>) {
        let effect = self.state.unclassified.set_search(raw);
        self.run_unclassified_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn on_day_changed(&mut self, date: LocalDate, cx: &mut Context<Self>) {
        let shell_page = self.context.nav.read(cx).page;
        let shell_today = self.context.env.read(cx).today;

        if (shell_page == crate::app::shell::Page::Rules)
            && self.state.rules.active_tab() == RulesTab::Unclassified
        {
            let effect = self.state.unclassified.on_day_changed(date, shell_today);
            self.run_unclassified_effect(effect, cx);
            cx.notify();
        } else {
            self.state.unclassified.mark_stale();
        }
    }

    pub(in crate::app::shell) fn on_rules_mutated(&mut self, cx: &mut Context<Self>) {
        self.refresh_unclassified_after_rules(cx);
        cx.emit(RulesEvent::Mutated);
    }

    pub(super) fn refresh_unclassified_after_rules(&mut self, cx: &mut Context<Self>) {
        let shell_page = self.context.nav.read(cx).page;

        self.state.unclassified.mark_stale();
        if (shell_page == crate::app::shell::Page::Rules)
            && self.state.rules.active_tab() == RulesTab::Unclassified
        {
            self.reload_unclassified(cx);
        }
    }

    pub(super) fn run_unclassified_effect(
        &mut self,
        effect: UnclassifiedEffect,
        cx: &mut Context<Self>,
    ) {
        let shell_link = self.context.env.read(cx).link.clone();

        match effect {
            UnclassifiedEffect::None => {}
            UnclassifiedEffect::ScheduleQuery { generation } => {
                let delay = cx.background_executor().timer(UNCLASSIFIED_DEBOUNCE_DELAY);
                self.state.unclassified_query_task = Some(cx.spawn(async move |this, cx| {
                    delay.await;
                    let _ = this.update(cx, |this, cx| {
                        let today = this.context.env.read(cx).today;
                        let next = this
                            .state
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
                let Some(link) = shell_link.clone() else {
                    self.state.unclassified.apply_loaded(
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
                                if this.state.unclassified.apply_progress(generation, progress)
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
                        this.state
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
    pub(in crate::app::shell) fn render_unclassified_section(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell_today = self.context.env.read(cx).today;
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;

        let range = self
            .state
            .unclassified
            .loaded_range()
            .or_else(|| self.state.unclassified.range(shell_today));
        let range_label = match range {
            Some((start, end)) => {
                let last_day = end.yesterday().unwrap_or(end);
                if start == last_day {
                    shell_formatter.date(start)
                } else {
                    shell_formatter.week_range(start, last_day)
                }
            }
            None => String::new(),
        };

        let span_toggle = ui.segmented_in_state(
            "unclassified-span",
            [
                Segment {
                    id: "unclassified-span-day",
                    label: shell_formatter.text(Msg::RulesUnclassifiedSpanDay),
                    value: UnclassifiedSpan::Day,
                },
                Segment {
                    id: "unclassified-span-week",
                    label: shell_formatter.text(Msg::RulesUnclassifiedSpanWeek),
                    value: UnclassifiedSpan::Week,
                },
                Segment {
                    id: "unclassified-span-month",
                    label: shell_formatter.text(Msg::RulesUnclassifiedSpanMonth),
                    value: UnclassifiedSpan::Month,
                },
            ],
            self.state.unclassified.span(),
            crate::app::widgets::SegmentOptions {
                density: Density::Compact,
                ..Default::default()
            },
            |span| {
                cx.listener(move |this, _, _, cx| {
                    this.set_unclassified_span(span, cx);
                })
            },
        );

        let group_toggle = ui.segmented_in_state(
            "unclassified-group-by",
            [
                Segment {
                    id: "unclassified-group-app",
                    label: shell_formatter.text(Msg::RulesUnclassifiedGroupApp),
                    value: UnclassifiedGroupBy::App,
                },
                Segment {
                    id: "unclassified-group-website",
                    label: shell_formatter.text(Msg::RulesUnclassifiedGroupWebsite),
                    value: UnclassifiedGroupBy::Website,
                },
                Segment {
                    id: "unclassified-group-document",
                    label: shell_formatter.text(Msg::RulesUnclassifiedGroupDocument),
                    value: UnclassifiedGroupBy::Document,
                },
            ],
            self.state.unclassified.group_by(),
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
        let search_content = match &self.state.unclassified_search_input.state {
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
                .child(shell_formatter.text(Msg::RulesUnclassifiedSearchPlaceholder))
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

        let search_error = self.state.unclassified.search_error().map(|error| {
            let msg = match error {
                ValidateUnclassifiedSearchError::TooLong => Msg::RulesUnclassifiedSearchTooLong,
            };
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(palette.status_critical)
                .child(shell_formatter.text(msg))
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

        let progress = self.state.unclassified.progress().current().map(|current| {
            let caption = shell_formatter.text_with(
                Msg::RulesUnclassifiedComputing,
                &[
                    Arg::Value.with(&current.done.to_string()),
                    Arg::Count.with(&current.total.to_string()),
                ],
            );
            let has_partial = self
                .state
                .unclassified
                .partial()
                .is_some_and(|list| !list.items.is_empty());
            let caption = if has_partial {
                format!(
                    "{caption} · {}",
                    shell_formatter.text(Msg::RulesUnclassifiedPartial)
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
                .child(ui.progress(current.fraction() * 100.))
        });
        let body = match self.state.unclassified.state() {
            LoadState::Loading => {
                let partial = self
                    .state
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
                    crate::app::shell::pages::rules::view::RulesErrorText {
                        title: Msg::RulesUnclassifiedLoadFailedTitle,
                        message: if error.is_busy() {
                            Msg::DayBusy
                        } else {
                            Msg::RulesUnclassifiedLoadFailedMessage
                        },
                    },
                    error,
                    "retry-unclassified",
                    cx.listener(|this, _, _, cx| this.reload_unclassified(cx)),
                    cx,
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
                            .child(range_label),
                    )
                    .child(span_toggle)
                    .child(toolbar),
            )
            .children(progress)
            .child(ui.card().p(space.xs).child(body))
            .into_any_element()
    }

    pub(super) fn render_unclassified_list(
        &self,
        ui: &Widgets<'_>,
        list: &UnclassifiedList,
        cx: &Context<Self>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let mut container = div().flex().flex_col().gap(space.xxs);

        if list.truncated {
            container = container.child(
                crate::app::shell::pages::rules::view::render_truncated_notice(
                    shell_formatter,
                    ui,
                    Msg::RulesUnclassifiedTruncated,
                    list.items.len(),
                ),
            );
        }

        if list.items.is_empty() {
            let empty_msg = if self.state.unclassified.has_search_filter() {
                Msg::RulesUnclassifiedSearchEmpty
            } else {
                Msg::RulesUnclassifiedEmpty
            };
            return container.child(
                div()
                    .py(space.l)
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(empty_msg)),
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

    pub(super) fn render_unclassified_row(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        row: &UnclassifiedRow,
        hidden_count: Option<usize>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let shell_formatter = self.context.env.read(cx).formatter;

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
                shell_formatter.text_with(
                    Msg::RulesHiddenAppCount,
                    &[Arg::Count.with(&count.to_string())],
                )
            })
            .unwrap_or_else(|| shell_formatter.unclassified_entity_label(&row.label));
        let duration = shell_formatter.detail_duration(ms_to_duration(row.active_ms));
        let action_content =
            ButtonContent::Label(shell_formatter.text(Msg::RulesUnclassifiedActionCreateRule));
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
                        cx,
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
                                            shell_formatter.text(Msg::RulesUnclassifiedHiddenHelp),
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

    pub(super) fn render_unclassified_stale_block(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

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
                            .child(shell_formatter.text(Msg::RulesStaleTitle)),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::RulesStaleMessage)),
            )
            .child(
                div().child(
                    ui.button(
                        "reload-stale-unclassified",
                        Density::Compact,
                        ButtonContent::Label(shell_formatter.text(Msg::RulesActionReload)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.reload_unclassified(cx))),
                ),
            )
    }
}
