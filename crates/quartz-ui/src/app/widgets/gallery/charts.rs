//! Chart examples from `docs/design/redesign/src/quartz/{charts.tsx,data.ts}`.

use std::time::Duration;

use quartz_i18n::{Language, duration::DurationFormatter};

use super::super::RampExt as _;
use super::{ProgressWeight, RingSize, RingTone, Widgets};
use gpui_kit::{
    Div, IntoElement, ParentElement as _, Styled, div, prelude::FluentBuilder as _, px,
};

use super::{
    data::category,
    timeline::{SEGMENTS, SegmentState},
};
use gpui_kit::{
    Bounds, Edges, PathBuilder, Pixels, Point, Window, canvas, outline, point, relative, size,
};

impl Widgets<'_> {
    pub(super) fn gallery_charts(&self) -> Div {
        let m = self.metrics;
        let totals = [
            (8, "开发", 265_u16),
            (3, "沟通", 97),
            (13, "娱乐", 40),
            (2, "浏览", 30),
            (0, "未分类", 15),
        ];
        let bar = self
            .gallery_row()
            .h(m.space.l)
            .gap(m.layout.divider)
            .rounded(m.radius.control)
            .overflow_hidden()
            .children(totals.map(|(slot, _, amount)| {
                self.category_mark(
                    div()
                        .h_full()
                        .flex_grow(f32::from(amount))
                        .flex_basis(px(0.))
                        .min_w(m.space.xxs),
                    category(slot),
                )
            }));
        let legend = self
            .gallery_row()
            .flex_wrap()
            .gap_x(m.space.l)
            .gap_y(m.space.xs)
            .children(totals.map(|(slot, name, minutes)| {
                self.gallery_row()
                    .gap(m.space.s)
                    .child(self.category_mark(
                        div().size(m.space.s + m.space.xxs).rounded(m.radius.narrow),
                        category(slot),
                    ))
                    .child(name)
                    .child(
                        div()
                            .tabular_figures()
                            .text_color(self.palette.text_secondary)
                            .child(
                                DurationFormatter::new(Language::SimplifiedChinese)
                                    .short(Duration::from_mins(u64::from(minutes))),
                            ),
                    )
            }));
        let mut columns = self
            .gallery_row()
            .items_end()
            .h(m.gallery.chart_height)
            .gap(m.space.xxs)
            .w_full();
        for hour in 6..20_u16 {
            let mut column = div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col_reverse()
                .gap(m.layout.divider);
            for slot in [8, 3, 13, 2, 0] {
                let minutes: u16 = SEGMENTS
                    .iter()
                    .filter(|segment| segment.state == SegmentState::Active && segment.slot == slot)
                    .map(|segment| {
                        segment
                            .end
                            .min((hour + 1) * 60)
                            .saturating_sub(segment.start.max(hour * 60))
                    })
                    .sum();
                if minutes != 0 {
                    column = column.child(
                        self.category_mark(
                            div().h((m.gallery.chart_height * f32::from(minutes) / 60.
                                - m.layout.divider)
                                .max(m.layout.divider)),
                            category(slot),
                        ),
                    );
                }
            }
            columns = columns.child(column);
        }
        let hourly = self.gallery_chart(
            self.gallery_chart_plot(&[(0., "0"), (1., "60")], columns),
            (6..20_u16).map(|hour| {
                if hour % 3 == 0 {
                    hour.to_string()
                } else {
                    String::new()
                }
            }),
        );
        let line = self.gallery_line_chart();
        let mini = self
            .gallery_col(m.space.xs)
            .child(
                self.gallery_row()
                    .items_end()
                    .h(m.components.empty_icon + m.space.s)
                    .gap(m.space.xs)
                    .border_b(m.layout.divider)
                    .border_color(self.palette.stroke_divider)
                    .children(
                        [210., 260., 0., 300., 120., 50., 245.]
                            .into_iter()
                            .enumerate()
                            .map(|(index, value)| {
                                div()
                                    .flex_1()
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .justify_end()
                                    .when(value > 0., |body| {
                                        body.child(
                                            self.category_mark(
                                                div()
                                                    .h(relative(value / 300.))
                                                    .rounded_t(m.radius.narrow)
                                                    .opacity(if index == 6 { 1. } else { 0.55 }),
                                                category(8),
                                            ),
                                        )
                                    })
                            }),
                    ),
            )
            .child(
                self.gallery_row().gap(m.space.xs).children(
                    ["二", "三", "四", "五", "六", "日", "一"]
                        .into_iter()
                        .enumerate()
                        .map(|(index, label)| {
                            self.gallery_label(label)
                                .flex_1()
                                .text_center()
                                .when(index == 6, |body| {
                                    body.text_color(self.palette.text_primary)
                                })
                        }),
                ),
            );
        let progress = self
            .gallery_col(m.space.s)
            .w(m.gallery.tile_width)
            .child(self.gallery_label("进度条 3 px"))
            .child(self.progress(67., ProgressWeight::Standard))
            .child(self.gallery_label("正在计算 4/6 天"))
            .child(
                self.gallery_row()
                    .gap(m.space.s)
                    .child(self.ring(RingSize::Small, RingTone::Accent))
                    .child(self.gallery_label("进度环（静态弧）")),
            );
        self.gallery_section("16 · 图表",Some("绘图区直接放在内容层上；相邻色块留 1 px 间隙；专注 / 分心折线用中性墨色 + 线型区分，不用评价色。"),self.gallery_board()
            .child(self.gallery_col(m.space.s).child(self.gallery_label("横向 100% 分类占比条 + 图例")).child(bar).child(legend))
            .child(self.gallery_row().items_start().flex_wrap().gap(m.space.xl)
                .child(self.gallery_col(m.space.s).flex_1().min_w(m.gallery.tree_width+m.gallery.doc_gap).child(self.gallery_label("堆叠柱 · 按小时")).child(hourly))
                .child(self.gallery_col(m.space.s).flex_1().min_w(m.gallery.tree_width+m.gallery.doc_gap).child(self.gallery_label("折线 · 专注（实线圆点）/ 分心（虚线方点），无数据断开")).child(line)))
            .child(self.gallery_row().items_start().flex_wrap().gap(m.space.xl)
                .child(self.gallery_col(m.space.s).w(m.gallery.tile_width).child(self.gallery_label("7 天小柱图（详情面板）")).child(mini))
                .child(progress)))
    }

    fn gallery_chart_plot(&self, ticks: &[(f32, &str)], content: impl IntoElement) -> Div {
        let m = self.metrics;
        let axis = self
            .gallery_col(px(0.))
            .relative()
            .w(m.gallery.doc_gap + m.space.xs)
            .h_full()
            .flex_shrink_0()
            .children(ticks.iter().map(|(fraction, label)| {
                self.gallery_label(label)
                    .absolute()
                    .right(m.space.s)
                    .bottom(m.gallery.chart_height * *fraction - m.space.s)
            }));
        self.gallery_row()
            .h(m.gallery.chart_height)
            .child(axis)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .children(ticks.iter().map(|(fraction, _)| {
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .h(m.layout.divider)
                            .bottom(relative(*fraction))
                            .bg(self.palette.stroke_divider)
                    }))
                    .child(content),
            )
    }

    fn gallery_chart(
        &self,
        plot: impl IntoElement,
        labels: impl IntoIterator<Item = String>,
    ) -> Div {
        let m = self.metrics;
        self.gallery_col(px(0.)).child(plot).child(
            self.gallery_row()
                .child(div().w(m.gallery.doc_gap + m.space.xs).flex_shrink_0())
                .child(
                    self.gallery_row()
                        .flex_1()
                        .gap(m.space.xxs)
                        .pt(m.space.xs)
                        .children(
                            labels
                                .into_iter()
                                .map(|label| self.gallery_label(&label).flex_1().text_center()),
                        ),
                ),
        )
    }

    fn gallery_line_chart(&self) -> Div {
        let m = self.metrics;
        let colors = [self.palette.text_primary, self.palette.text_secondary];
        let background = self.palette.bg_base;
        let stroke = m.space.xxs;
        let circle_radius = m.space.xs;
        let square_radius = (m.space.s - m.layout.divider) / 2.;
        let dash = m.space.xs + m.layout.divider;
        let gap = m.space.xs;
        let plot =
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let series = [
                        [
                            Some(80.),
                            Some(73.),
                            None,
                            Some(84.),
                            Some(41.),
                            Some(76.),
                            None,
                        ],
                        [
                            Some(6.),
                            Some(9.),
                            None,
                            Some(5.),
                            Some(22.),
                            Some(8.),
                            None,
                        ],
                    ];
                    for (index, (values, color)) in series.into_iter().zip(colors).enumerate() {
                        let mut previous = None;
                        for (day, value) in (0..7_u16).zip(values) {
                            let Some(value) = value else {
                                previous = None;
                                continue;
                            };
                            let position = bounds.origin
                                + point(
                                    bounds.size.width * (f32::from(day) + 0.5) / 7.,
                                    bounds.size.height * (1. - value / 100.),
                                );
                            if let Some(from) = previous {
                                paint_line(
                                    window,
                                    from,
                                    position,
                                    stroke,
                                    color,
                                    (index == 1).then_some((dash, gap)),
                                );
                            }
                            let radius = if index == 0 {
                                circle_radius
                            } else {
                                square_radius
                            };
                            let mut marker = outline(
                                Bounds::new(
                                    position - point(radius, radius),
                                    size(radius * 2., radius * 2.),
                                ),
                                color,
                                Default::default(),
                            )
                            .corner_radii(if index == 0 { radius } else { px(0.) });
                            marker.background = background.into();
                            marker.border_widths = Edges::all(stroke);
                            window.paint_quad(marker);
                            previous = Some(position);
                        }
                    }
                },
            )
            .absolute()
            .inset_0();
        let ticks = [(0., "0%"), (0.5, "50%"), (1., "100%")];
        let axis = self
            .gallery_col(px(0.))
            .relative()
            .w(m.gallery.doc_gap + m.space.xs)
            .h_full()
            .flex_shrink_0()
            .children(ticks.map(|(fraction, label)| {
                self.gallery_label(label)
                    .absolute()
                    .right(m.space.s)
                    .bottom(m.gallery.chart_height * fraction - m.space.s)
            }));
        let chart = self
            .gallery_row()
            .h(m.gallery.chart_height)
            .child(axis)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .children(ticks.map(|(fraction, _)| {
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .h(m.layout.divider)
                            .bottom(relative(fraction))
                            .bg(self.palette.stroke_divider)
                    }))
                    .child(plot),
            );
        self.gallery_chart(
            chart,
            ["周一", "周二", "周三", "周四", "周五", "周六", "周日"].map(str::to_owned),
        )
    }
}

fn paint_line(
    window: &mut Window,
    from: Point<Pixels>,
    to: Point<Pixels>,
    stroke: Pixels,
    color: gpui_kit::Hsla,
    dashes: Option<(Pixels, Pixels)>,
) {
    let mut path = PathBuilder::stroke(stroke);
    if let Some((dash, gap)) = dashes {
        let delta = to - from;
        let length = f32::from(delta.x).hypot(f32::from(delta.y));
        let mut offset = 0.;
        while offset < length {
            path.move_to(from + delta * (offset / length));
            path.line_to(from + delta * ((offset + f32::from(dash)).min(length) / length));
            offset += f32::from(dash + gap);
        }
    } else {
        path.move_to(from);
        path.line_to(to);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}
