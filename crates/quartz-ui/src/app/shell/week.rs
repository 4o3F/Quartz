//! Week page: navigation header with total active time, 7-day stacked category columns, and
//! per-day focus & distraction share lines (07 section 5).

use gpui_kit::prelude::FluentBuilder as _;

use std::time::Duration;

use gpui_kit::{
    AnyElement, Bounds, Canvas, Context, Div, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, PathBuilder, Pixels, Point, StatefulInteractiveElement as _, Styled as _,
    Window, assets::IconName, canvas, div, point, px,
};
use jiff::civil::Weekday;
use quartz_protocol::topic::LocalDate;

use super::{
    AppShell, Frame, Page,
    charts::{ChartGridline, render_gridline, render_legend_item},
};
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{
            ButtonContent, ButtonStyle, ControlState, EmptyOptions, InfoBarOptions, InfoBarStyle,
            ProgressWeight, RampExt as _, SkeletonTone, Widgets,
        },
    },
    format::{Arg, Msg},
    link::{LoadDataError, RequestCoreError},
    model::{
        PageVisibility, ProgressUpdate, Share, WEEK_DAY_COUNT, WeekData, WeekDay, WeekDayKind,
        WeekEffect, WeekLoadState, weekday_from_protocol,
    },
};

/// Plot height of the 7-day stacked category column chart in logical pixels.
const WEEK_COLUMNS_HEIGHT: f32 = 200.;
/// Plot height of the 7-day focus & distraction share line chart in logical pixels.
const WEEK_SHARES_HEIGHT: f32 = 160.;
/// Stroke width of the focus and distraction share lines in logical pixels.
const SHARE_LINE_STROKE_WIDTH: f32 = 2.;
/// Diameter of each day point marker on the share line chart in logical pixels.
const SHARE_POINT_DIAMETER: f32 = 8.;
/// Outline thickness of hollow distraction point markers in logical pixels.
const SHARE_POINT_BORDER_WIDTH: f32 = 2.;
/// Dash stroke length for the distraction series (logical pixels).
const SHARE_DASH_LENGTH: f32 = 5.;
/// Gap length between dashes (logical pixels).
const SHARE_DASH_GAP: f32 = 4.;
/// Minimum width of the week date-range display pill in logical pixels.
const WEEK_RANGE_MIN_WIDTH: f32 = 148.;
/// Minimum height of the empty-week card, aligned with Today's empty state.
const EMPTY_CARD_MIN_HEIGHT: f32 = 260.;
/// Icon tile size in the empty-week state card.
const EMPTY_TILE_SIZE: f32 = 48.;
/// Icon glyph size inside the empty-week state tile.
const EMPTY_ICON_SIZE: f32 = 24.;
/// Horizontal legend line swatch width in logical pixels.
const LEGEND_LINE_WIDTH: f32 = 28.;
/// Horizontal legend line swatch thickness in logical pixels.
const LEGEND_LINE_HEIGHT: f32 = 2.;
/// Y-axis percentage ticks for the share line chart from top to bottom.
const SHARE_AXIS_TICKS: [(f32, u32); 3] = [(0.0, 100), (0.5, 50), (1.0, 0)];
/// Number of days in a week as `f32` for slot-center calculations.
const WEEK_DAY_COUNT_F32: f32 = 7.;

/// Stroke pattern for a share line series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineDash {
    Solid,
    Dashed,
}

/// Visual fill style for day point markers on the share line chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PointStyle {
    Circle,
    Square,
}

/// Styling bundle for one share line series (focus or distraction).
#[derive(Debug, Clone, Copy)]
struct ShareSeriesStyle {
    color: Hsla,
    dash: LineDash,
    point: PointStyle,
}

impl AppShell {
    /// Effective first weekday from the core snapshot locale, matching the calendar popover
    /// without inventing a fallback when regional settings are unavailable.
    pub(super) fn effective_first_weekday(&self) -> Option<Weekday> {
        self.day_snapshot()
            .and_then(|snapshot| snapshot.locale)
            .map(|locale| weekday_from_protocol(locale.first_day_of_week))
    }

    /// Loads the Week page when it opens (and ensures the shared category catalog is loaded for
    /// hierarchy ordering and category metadata).
    pub(super) fn open_week_page(&mut self, cx: &mut Context<Self>) {
        let categories_effect = self.rules_screen.rules.ensure_categories_loaded();
        self.run_rules_effect(categories_effect, cx);
        let Some(first_weekday) = self.effective_first_weekday() else {
            return;
        };
        let today = self.current_logical_today();
        let effect = self.week.open(today, first_weekday);
        self.run_week_effect(effect, cx);
    }

    /// Reacts to a `day` topic invalidation for `date`.
    pub(super) fn on_week_day_changed(&mut self, date: LocalDate, cx: &mut Context<Self>) {
        let visibility = self.week_visibility();
        let today = self.current_logical_today();
        let effect = self.week.on_day_changed(date, today, visibility);
        self.run_week_effect(effect, cx);
    }

    /// Reacts to rule or category mutations that may alter weekly category aggregates.
    pub(super) fn on_week_rules_mutated(&mut self, cx: &mut Context<Self>) {
        let visibility = self.week_visibility();
        let today = self.current_logical_today();
        let effect = self.week.on_rules_mutated(today, visibility);
        self.run_week_effect(effect, cx);
    }

    /// Reacts to `StateSnapshot` changes in logical date or regional first weekday.
    pub(super) fn on_week_snapshot_changed(
        &mut self,
        previous_today: LocalDate,
        new_today: LocalDate,
        first_weekday: Option<Weekday>,
        cx: &mut Context<Self>,
    ) {
        let visibility = self.week_visibility();
        let effect =
            self.week
                .on_snapshot_changed(previous_today, new_today, first_weekday, visibility);
        self.run_week_effect(effect, cx);
    }

    fn week_visibility(&self) -> PageVisibility {
        if self.page == Page::Week {
            PageVisibility::Visible
        } else {
            PageVisibility::Hidden
        }
    }

    fn select_previous_week(&mut self, cx: &mut Context<Self>) {
        let today = self.current_logical_today();
        let effect = self.week.previous_week(today);
        self.run_week_effect(effect, cx);
        cx.notify();
    }

    fn select_next_week(&mut self, cx: &mut Context<Self>) {
        let today = self.current_logical_today();
        let effect = self.week.next_week(today);
        self.run_week_effect(effect, cx);
        cx.notify();
    }

    fn select_this_week(&mut self, cx: &mut Context<Self>) {
        let today = self.current_logical_today();
        let effect = self.week.go_this_week(today);
        self.run_week_effect(effect, cx);
        cx.notify();
    }

    fn retry_week(&mut self, cx: &mut Context<Self>) {
        let today = self.current_logical_today();
        let effect = self.week.reload(today);
        self.run_week_effect(effect, cx);
        cx.notify();
    }

    fn run_week_effect(&mut self, effect: WeekEffect, cx: &mut Context<Self>) {
        let WeekEffect::Query {
            request,
            week_start,
            today,
            generation,
        } = effect
        else {
            return;
        };
        let Some(link) = self.live.as_ref().map(|live| live.link.clone()) else {
            let follow_up = self.week.apply_loaded(
                generation,
                week_start,
                today,
                Err(LoadDataError::from(RequestCoreError::Disconnected)),
                self.rules_screen.rules.categories(),
            );
            debug_assert_eq!(follow_up, WeekEffect::None);
            return;
        };
        let (progress_tx, mut progress_rx) = tokio::sync::watch::channel(None);
        cx.spawn(async move |this, cx| {
            while progress_rx.changed().await.is_ok() {
                let Some(progress) = *progress_rx.borrow_and_update() else {
                    continue;
                };
                let keep_listening = this
                    .update(cx, |this, cx| {
                        if this.week.apply_progress(generation, progress) == ProgressUpdate::Applied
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
            let result = link.query_range(request, progress_tx).await;
            let _ = this.update(cx, |this, cx| {
                let follow_up = this.week.apply_loaded(
                    generation,
                    week_start,
                    today,
                    result,
                    this.rules_screen.rules.categories(),
                );
                this.run_week_effect(follow_up, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Renders the Week page inside the main scroll area.
    /// Page structure from `docs/design/redesign/src/quartz/shell.tsx::DashboardPage`.
    pub(super) fn render_week(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let today = self.current_logical_today();
        let has_locale = self.effective_first_weekday().is_some();

        let body: AnyElement = if !has_locale {
            self.render_week_locale_unavailable(ui)
        } else {
            match self.week.state() {
                WeekLoadState::Loading => self.render_week_loading(ui),
                WeekLoadState::Failed(error) => self.render_week_failure(ui, error, cx),
                WeekLoadState::Ready(data) if data.is_empty() => {
                    self.render_week_empty(ui, today, cx)
                }
                WeekLoadState::Ready(data) => self.render_week_charts(ui, frame, data, today, cx),
            }
        };

        let range = self
            .week
            .week_start()
            .zip(self.week.week_end_inclusive())
            .map(|(start, end)| self.formatter.week_range(start, end));
        let subtitle = range.map(|range| {
            let status = match self.week.state() {
                WeekLoadState::Loading => self.formatter.text(Msg::WeekCalculating),
                WeekLoadState::Ready(data) if data.is_empty() => {
                    self.formatter.text(Msg::WeekNoRecords)
                }
                WeekLoadState::Ready(data) => self.formatter.text_with(
                    Msg::WeekTotal,
                    &[Arg::Duration.with(&self.formatter.duration(data.total_active))],
                ),
                WeekLoadState::Failed(_) => {
                    #[cfg(feature = "preview")]
                    if self.preview.is_some() {
                        return format!(
                            "{range} · {}",
                            self.formatter.text_with(
                                Msg::WeekTotal,
                                &[Arg::Duration.with(
                                    &self
                                        .formatter
                                        .duration(Duration::from_secs((32 * 60 + 3) * 60))
                                )]
                            )
                        );
                    }
                    String::new()
                }
            };
            if status.is_empty() {
                range
            } else {
                format!("{range} · {status}")
            }
        });
        let head = ui.page_head(
            crate::app::widgets::HeaderOptions {
                title: &self.formatter.text(Msg::NavWeek),
                description: subtitle.as_deref(),
                meta: None,
            },
            self.render_week_header(ui, today, has_locale, cx),
            None,
        );
        let content = ui.dashboard_page(head, None).child(body);

        div()
            .id("week-scroll")
            .when_some(self.preview_scroll.as_ref(), |body, scroll| {
                body.track_scroll(scroll)
            })
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .child(content)
    }

    fn render_week_header(
        &self,
        ui: &Widgets<'_>,
        today: LocalDate,
        has_locale: bool,
        cx: &Context<Self>,
    ) -> Div {
        let density = Density::Standard;
        let space = &ui.metrics.space;
        let on_current_week = !has_locale || self.week.is_current_week(today);

        let range_text = match (self.week.week_start(), self.week.week_end_inclusive()) {
            (Some(start), Some(end)) => self.formatter.week_range(start, end),
            _ => self.formatter.text(Msg::NavWeek),
        };

        let prev_btn = if has_locale {
            ui.button_in_state(
                "week-prev",
                density,
                ButtonContent::Icon(IconName::ChevronLeft),
                ButtonStyle::Subtle,
                ControlState::Rest,
            )
            .on_click(cx.listener(|this, _, _, cx| this.select_previous_week(cx)))
        } else {
            ui.disabled_button(
                "week-prev",
                density,
                ButtonContent::Icon(IconName::ChevronLeft),
            )
        };

        let next_btn = if on_current_week {
            ui.disabled_button(
                "week-next",
                density,
                ButtonContent::Icon(IconName::ChevronRight),
            )
        } else {
            ui.button_in_state(
                "week-next",
                density,
                ButtonContent::Icon(IconName::ChevronRight),
                ButtonStyle::Subtle,
                ControlState::Rest,
            )
            .on_click(cx.listener(|this, _, _, cx| this.select_next_week(cx)))
        };

        let this_week_btn = if on_current_week {
            ui.disabled_button(
                "week-current",
                density,
                ButtonContent::Label(self.formatter.text(Msg::WeekThisWeek)),
            )
        } else {
            ui.button(
                "week-current",
                density,
                ButtonContent::Label(self.formatter.text(Msg::WeekThisWeek)),
            )
            .on_click(cx.listener(|this, _, _, cx| this.select_this_week(cx)))
        };

        let range_pill = ui
            .button(
                "week-range",
                density,
                ButtonContent::IconLabel(IconName::CalendarRange, range_text),
            )
            .min_w(px(WEEK_RANGE_MIN_WIDTH))
            .child(ui.icon(
                IconName::ChevronDown,
                Density::Compact,
                ui.palette.text_secondary,
            ));

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space.s)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space.xs)
                    .child(prev_btn)
                    .child(range_pill)
                    .child(next_btn),
            )
            .child(this_week_btn)
    }

    fn render_week_charts(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        data: &WeekData,
        today: LocalDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let truncation_notice = data.truncated.then(|| {
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_secondary)
                .child(self.formatter.text(Msg::WeekTruncated))
        });

        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.rhythm.section_gap)
            .children(truncation_notice)
            .child(self.render_week_columns_card(ui, frame, data, today))
            .child(self.render_week_shares_card(ui, frame, data, today, cx))
            .into_any_element()
    }

    fn render_week_columns_card(
        &self,
        ui: &Widgets<'_>,
        _frame: &Frame<'_>,
        data: &WeekData,
        today: LocalDate,
    ) -> Div {
        let space = &ui.metrics.space;
        let scale = data.chart_scale.max(Duration::from_hours(10));
        let empty_days = data
            .days
            .iter()
            .filter(|day| day.kind == WeekDayKind::Observed && day.active.is_zero())
            .map(|day| self.formatter.weekday(day.date.weekday()))
            .collect::<Vec<_>>();
        let future_days = data
            .days
            .iter()
            .filter(|day| day.kind == WeekDayKind::Future)
            .map(|day| self.formatter.weekday(day.date.weekday()))
            .collect::<Vec<_>>();
        let note = (!empty_days.is_empty() && !future_days.is_empty()).then(|| {
            self.formatter.text_with(
                Msg::WeekColumnsNote,
                &[
                    Arg::Name.with(&empty_days.join(", ")),
                    Arg::Value.with(&future_days.join(", ")),
                ],
            )
        });
        let gridlines = [
            ChartGridline {
                from_top: 1. - Share::of(scale * 4 / 5, scale).fraction(),
                label: self.formatter.duration(scale * 4 / 5),
            },
            ChartGridline {
                from_top: 1. - Share::of(scale * 2 / 5, scale).fraction(),
                label: (scale.as_secs() * 2 / 5 / 3600).to_string(),
            },
            ChartGridline {
                from_top: 1.,
                label: "0".into(),
            },
        ];
        let axis_width = 44.;
        let columns = div()
            .flex()
            .flex_1()
            .h_full()
            .children(data.days.iter().enumerate().map(|(index, day)| {
                let column = div()
                    .flex()
                    .flex_col_reverse()
                    .w_full()
                    .max_w(px(56.))
                    .h_full()
                    .gap(px(1.))
                    .when(day.kind == WeekDayKind::Future, |column| {
                        let color = ui.palette.stroke_control_strong;
                        column.child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, _, window, _| {
                                    let inset = px(0.5);
                                    let left = bounds.left() + inset;
                                    let right = bounds.right() - inset;
                                    let top = bounds.top() + inset;
                                    let bottom = bounds.bottom() - inset;
                                    let style = ShareSeriesStyle {
                                        color,
                                        point: PointStyle::Square,
                                        dash: LineDash::Dashed,
                                    };
                                    for (start, end) in [
                                        (point(left, top), point(right, top)),
                                        (point(right, top), point(right, bottom)),
                                        (point(right, bottom), point(left, bottom)),
                                        (point(left, bottom), point(left, top)),
                                    ] {
                                        paint_line_segment(window, start, end, style);
                                    }
                                },
                            )
                            .size_full(),
                        )
                    })
                    .children(day.segments.iter().map(|segment| {
                        ui.category_mark(
                            div().w_full().flex_shrink_0().h(px((Share::of(
                                segment.duration.min(scale),
                                scale,
                            )
                            .fraction()
                                * WEEK_COLUMNS_HEIGHT
                                - 1.)
                                .max(1.))),
                            segment.color,
                        )
                    }));
                div()
                    .id(("week-col", index))
                    .flex()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .justify_center()
                    .when_some(
                        self.week_day_accessible_label(day, data),
                        |column, label| column.aria_label(label),
                    )
                    .child(column)
            }));
        let plot = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .h(px(WEEK_COLUMNS_HEIGHT))
                    .children(gridlines.iter().flat_map(|line| {
                        let [grid, label] =
                            render_gridline(ui, line, WEEK_COLUMNS_HEIGHT, axis_width);
                        [grid, label.text_right().pr(space.s)]
                    }))
                    .child(
                        div()
                            .absolute()
                            .left(px(axis_width))
                            .right(px(0.))
                            .top(px(0.))
                            .h_full()
                            .flex()
                            .child(columns),
                    ),
            )
            .child(self.render_week_day_axis(ui, &data.days, today, axis_width));

        let legend = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_x(space.l)
            .gap_y(space.xs)
            .children(data.categories.iter().map(|category| {
                render_legend_item(
                    ui,
                    category.color,
                    self.formatter.text_with(
                        Msg::LegendItem,
                        &[
                            Arg::Name.with(&self.formatter.category_name(&category.name)),
                            Arg::Duration.with(&self.formatter.duration(category.total)),
                        ],
                    ),
                )
            }));

        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(space.m)
            .child(ui.section_head(
                crate::app::widgets::HeaderOptions {
                    title: &self.formatter.text(Msg::WeekColumnsTitle),
                    description: None,
                    meta: None,
                },
                div(),
            ))
            .child(plot)
            .child(legend)
            .children(note.map(|note| {
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_tertiary)
                    .child(note)
            }))
    }

    fn render_week_shares_card(
        &self,
        ui: &Widgets<'_>,
        _frame: &Frame<'_>,
        data: &WeekData,
        today: LocalDate,
        cx: &mut Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let (focus_style, distraction_style) = share_series_styles(ui);

        let gridlines: Vec<ChartGridline> = SHARE_AXIS_TICKS
            .into_iter()
            .map(|(from_top, pct)| ChartGridline {
                from_top,
                label: self
                    .formatter
                    .text_with(Msg::Percent, &[Arg::Value.with(&pct.to_string())]),
            })
            .collect();
        let axis_width = 44.;

        let mut focus_points: [Option<f32>; WEEK_DAY_COUNT] = [None; WEEK_DAY_COUNT];
        let mut distraction_points: [Option<f32>; WEEK_DAY_COUNT] = [None; WEEK_DAY_COUNT];
        for (slot, day) in focus_points.iter_mut().zip(data.days.iter()) {
            *slot = day.focus_share.map(Share::fraction);
        }
        for (slot, day) in distraction_points.iter_mut().zip(data.days.iter()) {
            *slot = day.distraction_share.map(Share::fraction);
        }

        let lines_canvas = share_lines_canvas(
            focus_points,
            focus_style,
            distraction_points,
            distraction_style,
        );
        let points_layer = self.bounds_layer(cx, move |layer| {
            let width = f32::from(layer.bounds.size.width);
            let height = f32::from(layer.bounds.size.height);
            layer.with_ui(|ui, _, _| {
                render_share_points(
                    ui,
                    width,
                    height,
                    focus_points,
                    focus_style,
                    distraction_points,
                    distraction_style,
                )
            })
        });

        let plot = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .h(px(WEEK_SHARES_HEIGHT))
                    .children(gridlines.iter().flat_map(|line| {
                        let [grid, label] =
                            render_gridline(ui, line, WEEK_SHARES_HEIGHT, axis_width);
                        [grid, label.text_right().pr(space.s)]
                    }))
                    .child(
                        div()
                            .absolute()
                            .left(px(axis_width))
                            .right(px(0.))
                            .top(px(0.))
                            .h_full()
                            .child(lines_canvas)
                            .child(points_layer),
                    ),
            )
            .child(self.render_week_day_axis(ui, &data.days, today, axis_width));

        let legend = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(space.l)
            .child(share_legend_item(
                ui,
                focus_style,
                self.formatter.text(Msg::StatFocus),
            ))
            .child(share_legend_item(
                ui,
                distraction_style,
                self.formatter.text(Msg::StatDistraction),
            ));

        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(space.m)
            .child(ui.section_head(
                crate::app::widgets::HeaderOptions {
                    title: &self.formatter.text(Msg::WeekSharesTitle),
                    description: None,
                    meta: None,
                },
                div(),
            ))
            .child(legend)
            .child(plot)
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_tertiary)
                    .child(self.formatter.text(Msg::WeekSharesNote)),
            )
    }

    fn render_week_day_axis(
        &self,
        ui: &Widgets<'_>,
        days: &[WeekDay],
        today: LocalDate,
        axis_width: f32,
    ) -> Div {
        let palette = ui.palette;
        let space = &ui.metrics.space;
        div()
            .flex()
            .flex_row()
            .ml(px(axis_width))
            .mt(space.xs)
            .children(days.iter().map(|day| {
                let primary_color = if day.date == today {
                    palette.text_primary
                } else {
                    palette.text_tertiary
                };
                let date_color = palette.text_tertiary;
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .px(space.xxs)
                    .child(ui.axis_label(self.formatter.weekday(day.date.weekday()), primary_color))
                    .child(ui.axis_label(
                        format!("{:02}/{:02}", day.date.month(), day.date.day()),
                        date_color,
                    ))
            }))
    }

    fn week_day_accessible_label(&self, day: &WeekDay, data: &WeekData) -> Option<String> {
        if day.kind == WeekDayKind::Future || day.active.is_zero() {
            return None;
        }
        let parts: Vec<String> = day
            .segments
            .iter()
            .filter_map(|segment| {
                let category = data.categories.get(segment.category)?;
                Some(self.formatter.text_with(
                    Msg::LegendItem,
                    &[
                        Arg::Name.with(&self.formatter.category_name(&category.name)),
                        Arg::Duration.with(&self.formatter.duration(segment.duration)),
                    ],
                ))
            })
            .collect();
        if parts.is_empty() {
            return None;
        }
        Some(format!(
            "{} · {}",
            self.formatter.date(day.date),
            parts.join("; ")
        ))
    }

    fn render_week_loading(&self, ui: &Widgets<'_>) -> AnyElement {
        let skeleton = |width: Option<f32>, height| {
            ui.skeleton_block(SkeletonTone::Subtle)
                .h(px(height))
                .w_full()
                .when_some(width, |block, width| block.w(px(width)))
                .rounded(ui.metrics.radius.control)
        };
        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.rhythm.section_gap)
            .children(self.week.progress().current().map(|progress| {
                div()
                    .flex()
                    .flex_col()
                    .gap(ui.metrics.space.xs)
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .ramp(ui, Ramp::Caption)
                            .text_color(ui.palette.text_secondary)
                            .child(self.formatter.query_progress(progress))
                            .child(format!("{:.0}%", progress.fraction() * 100.)),
                    )
                    .child(ui.progress(progress.fraction() * 100., ProgressWeight::Standard))
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(ui.metrics.space.m)
                    .child(skeleton(Some(160.), 24.))
                    .child(skeleton(None, WEEK_COLUMNS_HEIGHT))
                    .child(
                        div()
                            .flex()
                            .gap(ui.metrics.space.l)
                            .children((0..3).map(|_| skeleton(Some(90.), 14.))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(ui.metrics.space.m)
                    .child(skeleton(Some(200.), 24.))
                    .child(skeleton(None, WEEK_SHARES_HEIGHT)),
            )
            .into_any_element()
    }

    fn render_week_empty(
        &self,
        ui: &Widgets<'_>,
        today: LocalDate,
        cx: &Context<Self>,
    ) -> AnyElement {
        let actions = (!self.week.is_current_week(today)).then(|| {
            ui.accent_button(
                "week-empty-go-current",
                Density::Standard,
                ButtonContent::Label(self.formatter.text(Msg::WeekGoThisWeek)),
            )
            .on_click(cx.listener(|this, _, _, cx| this.select_this_week(cx)))
            .into_any_element()
        });
        ui.empty(
            EmptyOptions {
                title: &self.formatter.text(if self.week.is_current_week(today) {
                    Msg::WeekEmptyCurrentTitle
                } else {
                    Msg::WeekEmptyPastTitle
                }),
                description: Some(&self.formatter.text(if self.week.is_current_week(today) {
                    Msg::WeekEmptyCurrentMessage
                } else {
                    Msg::WeekEmptyPastMessage
                })),
                compact: false,
            },
            ui.icon(
                IconName::ChartColumn,
                Density::Standard,
                ui.palette.text_secondary,
            ),
            actions,
        )
        .into_any_element()
    }

    fn render_week_failure(
        &self,
        ui: &Widgets<'_>,
        error: &LoadDataError,
        cx: &Context<Self>,
    ) -> AnyElement {
        ui.info_bar(
            InfoBarOptions {
                style: InfoBarStyle::Critical,
                title: Some(&self.formatter.text(Msg::WeekFailedTitle)),
                body: &self.formatter.text(if error.is_busy() {
                    Msg::DayBusy
                } else if error.code().to_string() == "timeout" {
                    Msg::WeekTimeout
                } else {
                    Msg::WeekFailedMessage
                }),
                code: Some(&error.code().to_string()),
                page: true,
            },
            Some(
                ui.button(
                    "retry-week",
                    Density::Compact,
                    ButtonContent::Label(self.formatter.text(Msg::RetryDay)),
                )
                .on_click(cx.listener(|this, _, _, cx| this.retry_week(cx)))
                .into_any_element(),
            ),
            None,
        )
        .into_any_element()
    }

    fn render_week_locale_unavailable(&self, ui: &Widgets<'_>) -> AnyElement {
        ui.card()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(ui.metrics.space.m)
            .p(ui.metrics.space.xxl)
            .min_h(px(EMPTY_CARD_MIN_HEIGHT))
            .child(
                div()
                    .size(px(EMPTY_TILE_SIZE))
                    .rounded(ui.metrics.radius.overlay)
                    .bg(ui.palette.fill_subtle_hover)
                    .border_1()
                    .border_color(ui.palette.stroke_card)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        ui.icon(
                            IconName::CalendarRange,
                            Density::Standard,
                            ui.palette.text_secondary,
                        )
                        .size(px(EMPTY_ICON_SIZE)),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Subtitle)
                    .text_color(ui.palette.text_primary)
                    .child(self.formatter.text(Msg::WeekLocaleUnavailableTitle)),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::WeekLocaleUnavailableMessage)),
            )
            .into_any_element()
    }
}

fn share_series_styles(ui: &Widgets<'_>) -> (ShareSeriesStyle, ShareSeriesStyle) {
    (
        ShareSeriesStyle {
            color: ui.palette.text_primary,
            dash: LineDash::Solid,
            point: PointStyle::Circle,
        },
        ShareSeriesStyle {
            color: ui.palette.text_secondary,
            dash: LineDash::Dashed,
            point: PointStyle::Square,
        },
    )
}

fn share_legend_item(ui: &Widgets<'_>, style: ShareSeriesStyle, label: String) -> Div {
    let dot = match style.point {
        PointStyle::Circle => div()
            .size(px(7.))
            .rounded_full()
            .bg(ui.palette.bg_base)
            .border(px(SHARE_POINT_BORDER_WIDTH))
            .border_color(style.color),
        PointStyle::Square => div()
            .size(px(6.))
            .bg(ui.palette.bg_base)
            .border(px(SHARE_POINT_BORDER_WIDTH))
            .border_color(style.color),
    };
    let swatch = div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .w(px(LEGEND_LINE_WIDTH))
        .h(px(10.))
        .child(
            div()
                .absolute()
                .left(px(0.))
                .right(px(0.))
                .h(px(LEGEND_LINE_HEIGHT))
                .when(style.dash == LineDash::Solid, |line| line.bg(style.color))
                .when(style.dash == LineDash::Dashed, |line| {
                    line.flex().gap(px(SHARE_DASH_GAP)).children(
                        (0..4).map(|_| div().w(px(SHARE_DASH_LENGTH)).h_full().bg(style.color)),
                    )
                }),
        )
        .child(dot);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(ui.metrics.space.s)
        .ramp(ui, Ramp::Body)
        .text_color(ui.palette.text_secondary)
        .child(swatch)
        .child(label)
}

fn share_lines_canvas(
    focus: [Option<f32>; WEEK_DAY_COUNT],
    focus_style: ShareSeriesStyle,
    distraction: [Option<f32>; WEEK_DAY_COUNT],
    distraction_style: ShareSeriesStyle,
) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            paint_share_series(window, bounds, focus, focus_style);
            paint_share_series(window, bounds, distraction, distraction_style);
        },
    )
    .absolute()
    .size_full()
}

fn paint_share_series(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    points: [Option<f32>; WEEK_DAY_COUNT],
    style: ShareSeriesStyle,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
        return;
    }

    let mut previous: Option<Point<Pixels>> = None;
    for (index, maybe_fraction) in points.into_iter().enumerate() {
        let Some(fraction) = maybe_fraction else {
            previous = None;
            continue;
        };
        let current = bounds.origin + share_point_offset(index, fraction, width, height);
        if let Some(start) = previous {
            paint_line_segment(window, start, current, style);
        }
        previous = Some(current);
    }
}

fn paint_line_segment(
    window: &mut Window,
    start: Point<Pixels>,
    end: Point<Pixels>,
    style: ShareSeriesStyle,
) {
    let mut path = PathBuilder::stroke(px(SHARE_LINE_STROKE_WIDTH));
    match style.dash {
        LineDash::Solid => {
            path.move_to(start);
            path.line_to(end);
        }
        LineDash::Dashed => {
            let x0 = f32::from(start.x);
            let y0 = f32::from(start.y);
            let dx = f32::from(end.x) - x0;
            let dy = f32::from(end.y) - y0;
            let distance = dx.hypot(dy);
            if distance <= f32::EPSILON {
                return;
            }
            let step = SHARE_DASH_LENGTH + SHARE_DASH_GAP;
            let mut offset = 0.;
            while offset < distance {
                let seg_end = (offset + SHARE_DASH_LENGTH).min(distance);
                let t0 = offset / distance;
                let t1 = seg_end / distance;
                path.move_to(point(px(x0 + dx * t0), px(y0 + dy * t0)));
                path.line_to(point(px(x0 + dx * t1), px(y0 + dy * t1)));
                offset += step;
            }
        }
    }
    match path.build() {
        Ok(built) => window.paint_path(built, style.color),
        Err(error) => tracing::warn!(%error, "could not draw week share line"),
    }
}

fn share_point_offset(index: usize, fraction: f32, width: f32, height: f32) -> Point<Pixels> {
    let day = f32::from(u8::try_from(index).expect("week day index fits in u8"));
    let x = ((day + 0.5) / WEEK_DAY_COUNT_F32) * width;
    let y = (1. - fraction.clamp(0., 1.)) * height;
    point(px(x), px(y))
}

fn render_share_points(
    ui: &Widgets<'_>,
    width: f32,
    height: f32,
    focus: [Option<f32>; WEEK_DAY_COUNT],
    focus_style: ShareSeriesStyle,
    distraction: [Option<f32>; WEEK_DAY_COUNT],
    distraction_style: ShareSeriesStyle,
) -> AnyElement {
    if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
        return div().size_full().into_any_element();
    }
    let bg_base = ui.palette.bg_base;
    let build_markers = |series: [Option<f32>; WEEK_DAY_COUNT], style: ShareSeriesStyle| {
        series
            .into_iter()
            .enumerate()
            .filter_map(move |(index, maybe_fraction)| {
                let fraction = maybe_fraction?;
                let offset = share_point_offset(index, fraction, width, height);
                let diameter = if style.point == PointStyle::Circle {
                    SHARE_POINT_DIAMETER
                } else {
                    7.
                };
                let marker = div()
                    .absolute()
                    .left(offset.x - px(diameter / 2.))
                    .top(offset.y - px(diameter / 2.))
                    .size(px(diameter))
                    .when(style.point == PointStyle::Circle, |marker| {
                        marker.rounded_full()
                    });
                Some(
                    marker
                        .bg(bg_base)
                        .border(px(SHARE_POINT_BORDER_WIDTH))
                        .border_color(style.color),
                )
            })
    };
    div()
        .relative()
        .size_full()
        .children(build_markers(focus, focus_style))
        .children(build_markers(distraction, distraction_style))
        .into_any_element()
}
