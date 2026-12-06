//! Today page: date bar, status card, timeline, hourly chart, rankings, pending away (07 section 3).

use crate::format::today::TodayFormat;
use std::time::Duration;

use quartz_i18n::duration::DurationParts;

use gpui_kit::{
    Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    StatefulInteractiveElement as _, Styled as _, assets::IconName, div,
    prelude::FluentBuilder as _, px,
};

use crate::{
    app::{
        measure::TextMeasure,
        metrics::{Density, Ramp},
        shell::{
            Frame,
            pages::today::{TodayScreen, stat_grid::StatGrid},
        },
        widgets::{ButtonContent, RampExt as _, Widgets},
    },
    format::{Formatter, Msg},
    layout::ChartArrangement,
    model::{DaySummary, Share},
};

/// Menus anchored to Today controls, in window coordinates.
#[derive(Clone)]
pub(in crate::app::shell) enum TodayMenu {
    View(gpui_kit::Point<Pixels>),
    Details(gpui_kit::Point<Pixels>),
    /// "Create rule for …" for a ranking row's website or app.
    CreateRule {
        prefill: crate::model::ClassificationRulePrefill,
        position: gpui_kit::Point<Pixels>,
    },
    Away {
        range: crate::model::PendingAwaySpan,
        position: gpui_kit::Point<Pixels>,
    },
}
impl std::fmt::Debug for TodayMenu {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::View(position) => formatter.debug_tuple("View").field(position).finish(),
            Self::Details(position) => formatter.debug_tuple("Details").field(position).finish(),
            Self::CreateRule { position, .. } => formatter
                .debug_struct("CreateRule")
                .field("prefill", &"[redacted]")
                .field("position", position)
                .finish(),
            Self::Away { range, position } => formatter
                .debug_struct("Away")
                .field("range", range)
                .field("position", position)
                .finish(),
        }
    }
}

/// Number of cells in the status card (07 section 3).
pub(in crate::app::shell) const STAT_CELL_COUNT: usize = 6;
/// Narrowest the date picker button gets; it grows with the formatted date (11 section 5.6).
const DATE_PICKER_MIN_WIDTH: f32 = 120.;
/// Widest the date picker button gets; a longer date ends with an ellipsis.
const DATE_PICKER_MAX_WIDTH: f32 = 240.;

/// What one cell of the status card shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatValue {
    /// Numbers in `number` type with their units in `unit` type.
    Duration {
        duration: Duration,
        number: Ramp,
        unit: Ramp,
    },
    Percent(Share),
    SwitchesPerHour(u64),
}

/// Which text of a status value a segment is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SegmentRole {
    Number,
    Unit,
}

/// One run of text of a status value with its type step.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StatSegment {
    text: String,
    ramp: Ramp,
    role: SegmentRole,
}

impl StatValue {
    /// The text runs of the value, such as `7` `小时` `5` `分`.
    pub(super) fn segments(self, formatter: Formatter) -> Vec<StatSegment> {
        let pair = |number: String, unit: String| {
            vec![
                StatSegment {
                    text: number,
                    ramp: Ramp::Title,
                    role: SegmentRole::Number,
                },
                StatSegment {
                    text: unit,
                    ramp: Ramp::BodyLarge,
                    role: SegmentRole::Unit,
                },
            ]
        };
        match self {
            Self::Percent(share) => {
                let number = share.percent().to_string();
                let formatted = formatter.percent(share);
                let unit = formatted
                    .strip_prefix(&number)
                    .unwrap_or("%")
                    .trim()
                    .to_owned();
                pair(number, unit)
            }
            Self::SwitchesPerHour(rate) => pair(rate.to_string(), formatter.text(Msg::UnitSwitch)),
            Self::Duration {
                duration,
                number,
                unit,
            } => {
                struct DurationRun {
                    count: u64,
                    label: String,
                }

                let hours = formatter.text(Msg::UnitHour);
                let minutes = formatter.text(Msg::UnitMinute);
                let runs = match DurationParts::from_duration(duration) {
                    DurationParts::Minutes(count) => vec![DurationRun {
                        count,
                        label: minutes,
                    }],
                    DurationParts::Hours(count) => vec![DurationRun {
                        count,
                        label: hours,
                    }],
                    DurationParts::HoursMinutes {
                        hours: hour_count,
                        minutes: minute_count,
                    } => vec![
                        DurationRun {
                            count: hour_count,
                            label: hours,
                        },
                        DurationRun {
                            count: minute_count,
                            label: minutes,
                        },
                    ],
                };
                runs.into_iter()
                    .flat_map(|run| {
                        [
                            StatSegment {
                                text: run.count.to_string(),
                                ramp: number,
                                role: SegmentRole::Number,
                            },
                            StatSegment {
                                text: run.label,
                                ramp: unit,
                                role: SegmentRole::Unit,
                            },
                        ]
                    })
                    .collect()
            }
        }
    }
}

/// One cell of the status card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StatCell {
    value: StatValue,
    label: Msg,
    /// Shown after the value of a cell that opens a list.
    trailing: Option<IconName>,
}

/// The status card cells in display order (07 section 3).
fn stat_cells(summary: &DaySummary) -> [StatCell; STAT_CELL_COUNT] {
    let cell = |value, label| StatCell {
        value,
        label,
        trailing: None,
    };
    let duration = |duration, number, unit| StatValue::Duration {
        duration,
        number,
        unit,
    };
    [
        cell(
            duration(summary.active, Ramp::Title, Ramp::BodyLarge),
            Msg::StatActive,
        ),
        cell(StatValue::Percent(summary.focus), Msg::StatFocus),
        cell(
            StatValue::Percent(summary.distraction),
            Msg::StatDistraction,
        ),
        StatCell {
            trailing: Some(IconName::ChevronRight),
            ..cell(
                duration(summary.unclassified, Ramp::Title, Ramp::BodyLarge),
                Msg::StatUnclassified,
            )
        },
        cell(
            duration(summary.longest_focus_streak, Ramp::Title, Ramp::BodyLarge),
            Msg::StatLongestFocus,
        ),
        cell(
            StatValue::SwitchesPerHour(summary.switches_per_hour()),
            Msg::StatSwitches,
        ),
    ]
}

impl TodayScreen {
    /// Page structure from `docs/design/redesign/src/quartz/shell.tsx::DashboardPage`.
    pub(in crate::app::shell) fn render_today(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let arrangement = frame.arrangement;
        let lower = div()
            .flex()
            .gap(ui.metrics.rhythm.card_gap)
            .map(|row| match arrangement {
                ChartArrangement::SideBySide => row.flex_row(),
                ChartArrangement::Stacked => row.flex_col(),
            });
        let banners: Vec<_> = [
            self.stop_bar(ui, cx),
            self.action_notice(ui, cx),
            self.state
                .panels
                .annotations
                .render_quick_annotation_notice(
                    &super::annotation_editor::AnnotationView {
                        formatter: self.context.env.read(cx).formatter,
                        day: &self.state.day,
                        categories: self.category_store(),
                        clock_utc: &|utc| self.clock_utc(utc, cx),
                    },
                    ui,
                    cx,
                )
                .map(IntoElement::into_any_element),
        ]
        .into_iter()
        .flatten()
        .collect();
        let banners = (!banners.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(space.s)
                .children(banners)
                .into_any_element()
        });
        let date = shell_formatter.text_with(
            Msg::TodayFullDate,
            &[
                crate::format::Arg::Value.with(&self.state.day.date().year().to_string()),
                crate::format::Arg::Name.with(&shell_formatter.date(self.state.day.date())),
            ],
        );
        let head = div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap_x(space.l)
            .gap_y(space.m)
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .flex()
                    .flex_col()
                    .gap(space.xxs)
                    .child(
                        div()
                            .ramp(ui, Ramp::Title)
                            .child(shell_formatter.text(Msg::NavToday)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(space.xs)
                            .ramp(ui, Ramp::Body)
                            .text_color(ui.palette.text_secondary)
                            .child(date)
                            .children(self.refresh_indicator(ui, cx)),
                    ),
            )
            .child(self.render_date_bar(ui, cx));
        let content = ui.dashboard_page(head, banners);
        let content = match self.live_notice(ui, frame, cx) {
            Some(notice) => content.child(notice),
            None => content
                .child(self.render_status(ui, frame.measure, cx))
                .child(self.timeline_view().render_timeline(ui, frame, cx))
                .child(self.render_hourly(ui, frame, cx))
                .child(
                    lower
                        .child(
                            div()
                                .flex_grow(3.)
                                .flex_basis(px(0.))
                                .min_w(px(0.))
                                .child(self.render_ranking(ui, frame, cx)),
                        )
                        .child(
                            div()
                                .flex_grow(2.)
                                .flex_basis(px(0.))
                                .min_w(px(0.))
                                .children(self.render_pending(ui, cx)),
                        ),
                ),
        };
        let body = div().id("today-scroll");
        #[cfg(feature = "preview")]
        let body = body.when_some(self.preview_scroll.as_ref(), |body, scroll| {
            body.track_scroll(scroll)
        });
        body.flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .child(content)
    }

    pub(super) fn render_date_bar(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> impl IntoElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let density = Density::Standard;
        let on_today = self
            .day_snapshot()
            .is_none_or(|snapshot| self.state.day.date() >= snapshot.logical_date);
        div()
            .relative()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(ui.metrics.space.s)
            .child(
                ui.button(
                    "date-prev",
                    density,
                    ButtonContent::Icon(IconName::ChevronLeft),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Ok(date) = this.state.day.date().yesterday() {
                        this.select_date(date, cx);
                    }
                })),
            )
            .child(
                (if self
                    .data
                    .live
                    .as_ref()
                    .is_some_and(|live| live.snapshot.locale.is_none())
                {
                    ui.disabled_button(
                        "date-pick",
                        density,
                        ButtonContent::IconLabel(
                            IconName::Calendar,
                            shell_formatter.date(self.state.day.date()),
                        ),
                    )
                } else {
                    ui.button(
                        "date-pick",
                        density,
                        ButtonContent::IconLabel(
                            IconName::Calendar,
                            shell_formatter.date(self.state.day.date()),
                        ),
                    )
                })
                .min_w(px(DATE_PICKER_MIN_WIDTH))
                .max_w(px(DATE_PICKER_MAX_WIDTH))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_calendar(cx))),
            )
            .child(
                (if on_today {
                    ui.disabled_button(
                        "date-next",
                        density,
                        ButtonContent::Icon(IconName::ChevronRight),
                    )
                } else {
                    ui.button(
                        "date-next",
                        density,
                        ButtonContent::Icon(IconName::ChevronRight),
                    )
                })
                .text_color(if on_today {
                    ui.palette.text_disabled
                } else {
                    ui.palette.text_primary
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(live) = &this.data.live
                        && this.state.day.date() < live.snapshot.logical_date
                        && let Ok(date) = this.state.day.date().tomorrow()
                    {
                        this.select_date(date, cx);
                    }
                })),
            )
            .child(
                (if on_today {
                    ui.disabled_button(
                        "date-today",
                        density,
                        ButtonContent::Label(shell_formatter.text(Msg::TodayButton)),
                    )
                } else {
                    ui.button(
                        "date-today",
                        density,
                        ButtonContent::Label(shell_formatter.text(Msg::TodayButton)),
                    )
                })
                .text_color(if on_today {
                    ui.palette.text_disabled
                } else {
                    ui.palette.text_primary
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(live) = &this.data.live {
                        this.select_date(live.snapshot.logical_date, cx);
                    }
                })),
            )
            .children(Some({
                let label = ButtonContent::DesignIconLabel(
                    crate::app::icons::DesignIcon::NoteEdit,
                    format!(
                        "{} {}",
                        shell_formatter.text(Msg::TodayAnnotationsButton),
                        self.state.panels.today_annotation_count()
                    ),
                );
                let button = ui.button("today-annotations-open", density, label);
                button.on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_annotations_panel(window, cx);
                }))
            }))
            .children(
                self.data
                    .live
                    .as_ref()
                    .filter(|live| live.snapshot.locale.is_none())
                    .map(|_| {
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(ui.palette.text_tertiary)
                            .child(shell_formatter.text(Msg::LocaleUnavailable))
                    }),
            )
            .children(self.state.calendar.render(
                ui,
                self.context.env.read(cx).formatter,
                self.state.day.date(),
                self.day_snapshot(),
                cx,
            ))
    }

    /// The cells in equal columns: the largest of 6, 3, 2 or 1 columns in which the widest cell
    /// still fits the width the card gives the grid (07 section 2.1).
    pub(super) fn render_status(
        &self,
        ui: &Widgets<'_>,
        measure: &TextMeasure<'_>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let views: [StatCellView; STAT_CELL_COUNT] = {
            let mut cells = stat_cells(self.state.day.summary());
            let switches = self.state.day.switches_per_hour();
            if let Some(cell) = cells.last_mut() {
                cell.value = StatValue::SwitchesPerHour(switches);
            }
            cells.map(|cell| self.stat_cell(ui, measure, cell, cx))
        };
        let widest = views
            .iter()
            .fold(0., |widest, view| f32::max(widest, view.width));
        let height = views
            .iter()
            .fold(px(0.), |height, view| height.max(view.height));
        let cells = views.map(|view| view.element.into_any_element());
        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.m)
            .child(StatGrid::new(
                cells,
                widest,
                height,
                ui.metrics.space.l,
                ui.metrics.space.s,
            ))
            .child(self.render_share_bar(ui, cx))
    }

    /// One status cell with its content width and height.
    pub(super) fn stat_cell(
        &self,
        ui: &Widgets<'_>,
        measure: &TextMeasure<'_>,
        cell: StatCell,
        cx: &Context<Self>,
    ) -> StatCellView {
        let shell_formatter = self.context.env.read(cx).formatter;

        let palette = ui.palette;
        let segments = cell.value.segments(shell_formatter);
        let gap = f32::from(ui.metrics.space.xxs);
        let value_width: f32 = segments
            .iter()
            .map(|segment| measure.width(&segment.text, segment.ramp) + gap)
            .sum();
        let trailing_width = cell.trailing.map_or(0., |_| {
            f32::from(ui.metrics.density(Density::Compact).icon_size)
        });
        let label = shell_formatter.text(cell.label);
        let width = (value_width + trailing_width)
            .max(measure.width(&label, Ramp::Body))
            .max(126. * ui.text_scale.for_gpui());
        // Baseline alignment of mixed sizes can add a few pixels above the tallest line.
        let value_height = segments.iter().fold(px(0.), |height, segment| {
            height.max(ui.line_height(segment.ramp))
        }) + ui.metrics.space.xs;
        let height =
            value_height + ui.line_height(Ramp::Body) + ui.metrics.space.xs + ui.metrics.space.xxs;
        let value = div()
            .flex()
            .flex_row()
            .min_w(px(0.))
            .overflow_hidden()
            .items_baseline()
            .gap(ui.metrics.space.xxs)
            .children(segments.into_iter().map(|segment| {
                let color = match segment.role {
                    SegmentRole::Number => palette.text_primary,
                    SegmentRole::Unit => palette.text_secondary,
                };
                div()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .ramp(ui, segment.ramp)
                    .when(segment.role == SegmentRole::Unit, |unit| {
                        unit.font_weight(gpui_kit::FontWeight::NORMAL)
                    })
                    .tabular_figures()
                    .text_color(color)
                    .child(segment.text)
            }));
        let element = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .overflow_hidden()
            .pt(ui.metrics.space.xs)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(ui.metrics.space.xs)
                    .ramp(ui, Ramp::Body)
                    .text_color(if cell.trailing.is_some() {
                        palette.accent_text
                    } else {
                        palette.text_secondary
                    })
                    .child(label)
                    .when_some(cell.trailing, |label, icon| {
                        label.child(ui.icon(icon, Density::Compact, palette.accent_text))
                    }),
            )
            .child(value);
        let element = if cell.trailing.is_some() {
            div().flex_1().min_w(px(0.)).child(
                element
                    .id("today-unclassified-stat")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.emit(
                            crate::app::shell::pages::today::host::TodayEvent::OpenUnclassified(
                                this.state.day.date(),
                            ),
                        );
                    })),
            )
        } else {
            element
        };
        StatCellView {
            element,
            width,
            height,
        }
    }
}

/// A status cell ready to place, with the room its content needs.
pub(super) struct StatCellView {
    element: Div,
    width: f32,
    height: Pixels,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub(super) fn create_rule_menu_debug_redacts_prefill_and_preserves_position() {
        let domain = "private.example";
        let position = gpui_kit::point(px(20.), px(30.));
        let menu = TodayMenu::CreateRule {
            prefill: crate::model::unclassified::prefill_for_domain(domain).expect("prefill"),
            position,
        };
        assert_eq!(
            format!("{menu:?}"),
            format!("CreateRule {{ prefill: \"[redacted]\", position: {position:?} }}")
        );
        for debug in [format!("{menu:#?}"), format!("{:?}", Some(menu))] {
            assert!(!debug.contains(domain));
            assert!(debug.contains("[redacted]"));
            assert!(debug.contains("position"));
        }
        assert_eq!(
            format!("{:?}", TodayMenu::View(position)),
            format!("View({position:?})")
        );
        assert_eq!(
            format!("{:?}", TodayMenu::Details(position)),
            format!("Details({position:?})")
        );
    }

    #[test]
    pub(super) fn only_the_unclassified_cell_opens_a_list() {
        let cells = stat_cells(&DaySummary::default());
        let opening: Vec<Msg> = cells
            .iter()
            .filter(|cell| cell.trailing.is_some())
            .map(|cell| cell.label)
            .collect();
        assert_eq!(opening, [Msg::StatUnclassified]);
        assert_eq!(cells.first().map(|cell| cell.label), Some(Msg::StatActive));
    }

    #[test]
    pub(super) fn stat_values_separate_numbers_from_regular_units() {
        let formatter = Formatter::new(quartz_i18n::Language::English);
        let value = StatValue::Duration {
            duration: Duration::from_secs(7 * 3600 + 5 * 60),
            number: Ramp::Title,
            unit: Ramp::BodyLarge,
        };
        let roles: Vec<SegmentRole> = value
            .segments(formatter)
            .iter()
            .map(|segment| segment.role)
            .collect();
        assert_eq!(
            roles,
            [
                SegmentRole::Number,
                SegmentRole::Unit,
                SegmentRole::Number,
                SegmentRole::Unit
            ]
        );
        let percent = StatValue::Percent(Share::of(Duration::from_secs(1), Duration::from_secs(2)));
        let runs = percent.segments(formatter);
        assert_eq!(
            runs.iter().map(|run| run.text.as_str()).collect::<Vec<_>>(),
            ["50", "%"]
        );
        assert_eq!(
            runs.get(1).map(|run| (run.role, run.ramp)),
            Some((SegmentRole::Unit, Ramp::BodyLarge))
        );
        let runs = StatValue::SwitchesPerHour(3)
            .segments(Formatter::new(quartz_i18n::Language::SimplifiedChinese));
        assert_eq!(
            runs.iter().map(|run| run.text.as_str()).collect::<Vec<_>>(),
            ["3", "次"]
        );
    }
}
