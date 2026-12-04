use crate::{
    app::{
        metrics::Ramp,
        shell::{
            Frame,
            pages::today::{TodayScreen, screen::TodayLayerCx as LayerCx},
        },
        widgets::{RampExt as _, Widgets},
    },
    format::Msg,
    model::{HourlyBar, Share},
};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div, px, relative,
};
use std::time::Duration;

use crate::app::shell::charts::*;

impl TodayScreen {
    #[cfg(feature = "preview")]
    fn preview_has_hourly_fixture(&self) -> bool {
        if self.preview.is_some() {
            return true;
        }
        matches!(
            self.state.day.source(),
            crate::app::shell::DaySource::Fixture
        )
    }

    fn today_hourly_bars(&self) -> Vec<HourlyBar> {
        #[cfg(feature = "preview")]
        if self.preview_has_hourly_fixture() {
            return (0..24)
                .map(|hour| {
                    self.state
                        .day
                        .hourly()
                        .iter()
                        .find(|bar| bar.hour == hour)
                        .cloned()
                        .unwrap_or(HourlyBar {
                            hour,
                            parts: Vec::new(),
                        })
                })
                .collect();
        }
        self.state.day.hourly().to_vec()
    }

    /// 100% stacked category bar with legend; sits on the status card.
    pub(super) fn render_share_bar(&self, ui: &Widgets<'_>) -> impl IntoElement {
        let space = &ui.metrics.space;
        let categories = self.state.day.category_totals();
        #[cfg(feature = "preview")]
        let categories = self
            .preview
            .as_ref()
            .and_then(|preview| preview.overview.as_ref())
            .map_or(categories, |overview| overview.categories.as_slice());
        let active: Duration = categories.iter().map(|entry| entry.total).sum();
        let mut bar = div()
            .flex()
            .flex_row()
            .gap(ui.metrics.timeline.block_gap)
            .h(px(SHARE_BAR_HEIGHT))
            .w_full()
            .rounded(ui.metrics.radius.control)
            .overflow_hidden();
        let mut legend = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_x(space.l)
            .gap_y(space.xs);
        for entry in categories {
            let category = self.state.day.category(entry.category);
            bar = bar.child(
                ui.category_mark(
                    div()
                        .h_full()
                        .w(relative(Share::of(entry.total, active).fraction())),
                    category.color,
                ),
            );
            legend = legend.child(
                div()
                    .flex()
                    .items_center()
                    .gap(space.s)
                    .ramp(ui, Ramp::Body)
                    .whitespace_nowrap()
                    .child(ui.category_mark(
                        ui.swatch(ui.palette.category(category.color)).size(px(10.)),
                        category.color,
                    ))
                    .child(
                        div()
                            .text_color(ui.palette.text_primary)
                            .child(self.formatter.category_name(&category.name)),
                    )
                    .child(
                        div()
                            .text_color(ui.palette.text_secondary)
                            .tabular_figures()
                            .child(self.formatter.duration(entry.total)),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(space.s)
            .child(bar)
            .child(legend)
    }

    pub(super) fn render_hourly(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let bars = self.today_hourly_bars();
        let lines = gridlines();
        let chart_lines: Vec<ChartGridline> = lines
            .into_iter()
            .map(|line| ChartGridline {
                from_top: line.from_top,
                label: if line.value == CHART_SCALE {
                    self.formatter.whole_minutes(minutes_of(line.value))
                } else {
                    minutes_of(line.value).to_string()
                },
            })
            .collect();
        let axis_width = AXIS_COLUMN_RANGE.select(frame.measure.widths(
            chart_lines.iter().map(|line| line.label.as_str()),
            Ramp::Caption,
        ));
        let plot = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .h(px(CHART_HEIGHT))
                    .children(
                        chart_lines
                            .iter()
                            .flat_map(|line| render_gridline(ui, line, CHART_HEIGHT, axis_width)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(axis_width))
                            .right(px(0.))
                            .top(px(0.))
                            .h_full()
                            .flex()
                            .child(
                                div().flex().flex_row().flex_1().h_full().children(
                                    bars.iter()
                                        .enumerate()
                                        .map(|(index, bar)| self.hourly_column(ui, index, bar)),
                                ),
                            ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .ml(px(axis_width))
                    .mt(ui.metrics.space.xs)
                    .h(ui.line_height(Ramp::Caption))
                    .child(self.bounds_layer(cx, |layer| layer.page.hour_labels(layer))),
            );
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(ui.metrics.space.m)
            .child(
                div()
                    .ramp(ui, Ramp::Subtitle)
                    .child(self.formatter.text(Msg::HourlyTitle)),
            )
            .child(plot)
    }

    /// The hour labels under the bars, thinned to the stride that fits the width the layout gave
    /// the row in this frame.
    fn hour_labels(&self, layer: &LayerCx<'_>) -> AnyElement {
        layer.with_ui(|ui, measure, _| {
            let bars = self.today_hourly_bars();
            if bars.is_empty() {
                return div().size_full().into_any_element();
            }
            let slot = f32::from(layer.bounds.size.width)
                / f32::from(
                    u8::try_from(bars.len()).expect("a logical day has at most 25 hourly bars"),
                );
            let labels: Vec<String> = bars.iter().map(|bar| format!("{:02}", bar.hour)).collect();
            let widest = measure
                .widths(labels.iter().map(String::as_str), Ramp::Caption)
                .fold(0., f32::max);
            let stride = HourStride::fit(slot, widest).0.max(3);
            let stride = HourStride(stride);
            let plot_width = f32::from(layer.bounds.size.width);
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .children(labels.into_iter().enumerate().filter_map(|(index, label)| {
                    if !stride.labels(index) {
                        return None;
                    }
                    let index = f32::from(
                        u8::try_from(index).expect("a logical day has at most 25 hourly bars"),
                    );
                    let bounds = TickLabelBounds::centered(
                        (index + 0.5) * slot,
                        f32::from(stride.0) * slot,
                        plot_width,
                    );
                    Some(
                        div()
                            .absolute()
                            .left(px(bounds.left))
                            .w(px(bounds.width))
                            .overflow_hidden()
                            .child(ui.axis_label(label, ui.palette.text_tertiary)),
                    )
                }))
                .into_any_element()
        })
    }

    /// One hour's stacked bar, categories bottom to top in category order.
    fn hourly_column(&self, ui: &Widgets<'_>, index: usize, bar: &HourlyBar) -> impl IntoElement {
        let label = self.formatter.hourly_bar(bar, &self.state.day);
        let scale = bar.chart_scale(CHART_SCALE);
        let segments = bar.visible_parts().map(|part| StackedSegment {
            color: self.state.day.category(part.category).color,
            fraction: part.chart_share(scale).fraction(),
        });
        render_stacked_column(
            ui,
            format!("hourly-{index}"),
            label,
            segments,
            CHART_HEIGHT,
            ui.metrics.layout.divider,
        )
    }
}
