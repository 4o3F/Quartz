//! Timeline fixture from `docs/design/redesign/src/quartz/{charts.tsx,data.ts}`.

use super::super::RampExt as _;
use super::data::category;
use super::{Ramp, Widgets};
use gpui_kit::relative;
use gpui_kit::{Div, ParentElement as _, Styled, div, prelude::FluentBuilder as _, px};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SegmentState {
    Active,
    Idle,
    Off,
    Gap,
}
#[derive(Debug, Clone, Copy)]
pub(super) struct GallerySegment {
    pub(super) start: u16,
    pub(super) end: u16,
    pub(super) app: u8,
    pub(super) slot: u8,
    pub(super) state: SegmentState,
    pub(super) clock: bool,
}
pub(super) const SEGMENTS: &[GallerySegment] = &[
    GallerySegment {
        start: 540,
        end: 550,
        app: 2,
        slot: 3,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 550,
        end: 655,
        app: 0,
        slot: 8,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 655,
        end: 666,
        app: 1,
        slot: 8,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 666,
        end: 667,
        app: 3,
        slot: 3,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 667,
        end: 710,
        app: 0,
        slot: 8,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 710,
        end: 718,
        app: 4,
        slot: 8,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 718,
        end: 728,
        app: 1,
        slot: 2,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 728,
        end: 772,
        app: 5,
        slot: 0,
        state: SegmentState::Off,
        clock: false,
    },
    GallerySegment {
        start: 772,
        end: 800,
        app: 1,
        slot: 13,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 800,
        end: 802,
        app: 6,
        slot: 0,
        state: SegmentState::Gap,
        clock: false,
    },
    GallerySegment {
        start: 802,
        end: 838,
        app: 2,
        slot: 3,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 838,
        end: 881,
        app: 0,
        slot: 8,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 881,
        end: 882,
        app: 3,
        slot: 3,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 882,
        end: 894,
        app: 1,
        slot: 8,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 894,
        end: 912,
        app: 0,
        slot: 8,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 912,
        end: 932,
        app: 0,
        slot: 8,
        state: SegmentState::Idle,
        clock: false,
    },
    GallerySegment {
        start: 932,
        end: 953,
        app: 2,
        slot: 3,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 953,
        end: 972,
        app: 1,
        slot: 2,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 972,
        end: 987,
        app: 0,
        slot: 0,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 987,
        end: 997,
        app: 6,
        slot: 0,
        state: SegmentState::Gap,
        clock: false,
    },
    GallerySegment {
        start: 997,
        end: 1018,
        app: 0,
        slot: 8,
        state: SegmentState::Active,
        clock: false,
    },
    GallerySegment {
        start: 1018,
        end: 1020,
        app: 3,
        slot: 3,
        state: SegmentState::Active,
        clock: true,
    },
];

impl Widgets<'_> {
    pub(super) fn gallery_timeline(&self) -> Div {
        let m = self.metrics;
        let label_width = (m.gallery.label_width + m.space.m) * self.text_scale.for_gpui().min(1.5);
        let mut main: Vec<GallerySegment> = Vec::new();
        for &segment in SEGMENTS {
            if let Some(last) = main.last_mut()
                && last.slot == segment.slot
                && last.state == segment.state
                && last.end == segment.start
                && !matches!(segment.state, SegmentState::Gap | SegmentState::Off)
                && !segment.clock
            {
                last.end = segment.end;
            } else {
                main.push(segment);
            }
        }
        let ticks = self
            .gallery_row()
            .gap(m.space.m)
            .child(div().w(label_width).flex_shrink_0())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h(self.line_height(Ramp::Caption))
                    .children((9..=17_u16).map(|hour| {
                        self.gallery_label(&format!("{hour:02}:00"))
                            .absolute()
                            .left(relative(f32::from(hour * 60 - 525) / 510.))
                            .ml(-m.space.l)
                    })),
            );
        let mut lanes = self.gallery_col(m.space.xs).relative().child(
            self.gallery_row()
                .gap(m.space.m)
                .child(self.gallery_label("分类").w(label_width).flex_shrink_0())
                .child(self.gallery_track(main.into_iter(), true)),
        );
        for (app, name) in [
            (0, "Visual Studio Code"),
            (1, "Microsoft Edge"),
            (2, "飞书"),
            (3, "微信"),
            (4, "Windows Terminal"),
        ] {
            lanes = lanes.child(
                self.gallery_row()
                    .gap(m.space.m)
                    .child(
                        self.gallery_row()
                            .w(label_width)
                            .flex_shrink_0()
                            .gap(m.space.s)
                            .child(self.gallery_app_icon(app, true))
                            .child(self.gallery_label(name).truncate()),
                    )
                    .child(
                        self.gallery_track(
                            SEGMENTS
                                .iter()
                                .copied()
                                .filter(move |segment| segment.app == app),
                            false,
                        ),
                    ),
            );
        }
        let selection = div()
            .absolute()
            .top(-m.components.chip_padding)
            .bottom(-m.components.chip_padding)
            .left(relative((840. - 525.) / 510.))
            .w(relative(50. / 510.))
            .bg(self.palette.accent_fill_subtle)
            .border_l(m.space.xxs)
            .border_r(m.space.xxs)
            .border_color(self.palette.accent_fill)
            .children([true, false].map(|left| {
                div()
                    .absolute()
                    .top(relative(0.5))
                    .mt(-m.space.m)
                    .w(m.space.s)
                    .h(m.space.xxl)
                    .rounded(m.radius.control)
                    .bg(self.palette.accent_fill)
                    .border(m.space.xxs)
                    .border_color(self.palette.bg_flyout)
                    .map(|body| {
                        if left {
                            body.left(-m.space.xs - m.layout.divider)
                        } else {
                            body.right(-m.space.xs - m.layout.divider)
                        }
                    })
            }));
        lanes = lanes.child(
            div()
                .absolute()
                .left(label_width + m.space.m)
                .right_0()
                .top_0()
                .bottom_0()
                .child(selection),
        );
        let tooltip = self
            .flyout()
            .w(m.gallery.field_width)
            .px(m.space.m)
            .py(m.space.s)
            .child(
                self.gallery_col(m.space.xxs)
                    .child(
                        self.gallery_row()
                            .gap(m.space.s)
                            .child(self.gallery_app_icon(0, true))
                            .child(
                                div()
                                    .ramp(self, Ramp::BodyStrong)
                                    .truncate()
                                    .child("Visual Studio Code"),
                            )
                            .child(
                                div()
                                    .ml_auto()
                                    .tabular_figures()
                                    .text_color(self.palette.text_secondary)
                                    .child("1 小时 45 分"),
                            ),
                    )
                    .child(
                        self.gallery_label("timeline.rs — quartz — Visual Studio Code")
                            .text_color(self.palette.text_secondary)
                            .truncate(),
                    )
                    .child(self.gallery_label("09:10 – 10:55"))
                    .child(
                        div()
                            .h(m.layout.divider)
                            .my(m.space.xs)
                            .bg(self.palette.stroke_divider),
                    )
                    .child(
                        self.gallery_row()
                            .gap(m.space.s)
                            .ramp(self, Ramp::Caption)
                            .child(self.category_mark(
                                div().size(m.space.s).rounded(m.radius.narrow),
                                category(8),
                            ))
                            .child("开发")
                            .child(
                                div()
                                    .text_color(self.palette.text_secondary)
                                    .truncate()
                                    .child("· 规则：code.exe → 开发"),
                            ),
                    ),
            );
        self.gallery_section("17 · 时间轴",Some("分类主轨 28 px + 应用泳道 16 px；活跃实心、空闲斜纹、锁屏浅灰、缺口中性灰带文字、窄片段固定 3 px 标记、时钟异常顶部 2 px 警告色；选择模式有两个可拖动端点。"),self.gallery_board()
            .child(self.gallery_col(m.space.xs).child(ticks).child(lanes)).child(tooltip))
    }

    fn gallery_track(&self, segments: impl Iterator<Item = GallerySegment>, main: bool) -> Div {
        let m = self.metrics;
        let height = if main {
            m.space.xxl + m.space.xs
        } else {
            m.space.l
        };
        div()
            .relative()
            .flex_1()
            .h(height)
            .children(segments.enumerate().map(|(index, segment)| {
                let rect = div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(f32::from(segment.start - 525) / 510.))
                    .w(relative(f32::from(segment.end - segment.start) / 510.))
                    .min_w(m.layout.indicator_width)
                    .border_r(m.layout.divider)
                    .border_color(self.palette.bg_base)
                    .rounded(m.radius.control);
                let mut block = match segment.state {
                    SegmentState::Off => rect.bg(self.palette.stroke_control).when(main, |body| {
                        body.child(
                            self.gallery_label("锁屏")
                                .text_color(self.palette.text_secondary)
                                .pl(m.components.chip_padding),
                        )
                    }),
                    SegmentState::Gap => {
                        rect.bg(self.palette.status_neutral.opacity(m.opacity.neutral_state))
                    }
                    SegmentState::Active | SegmentState::Idle => self
                        .category_mark(rect, category(segment.slot))
                        .when(segment.state == SegmentState::Idle, |body| {
                            body.opacity(m.opacity.idle).child(
                                crate::app::data_pattern::DataPattern::Diagonal
                                    .canvas(
                                        self.palette.transparent,
                                        self.palette.stroke_control_strong,
                                        self.palette.transparent,
                                        m.pattern,
                                    )
                                    .absolute()
                                    .inset_0(),
                            )
                        }),
                };
                if main && index == 1 {
                    block = block.shadow(vec![gpui_kit::BoxShadow {
                        color: self.palette.text_primary,
                        offset: gpui_kit::point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: m.space.xxs,
                        inset: false,
                    }]);
                }
                block.when(segment.clock, |body| {
                    body.child(
                        div()
                            .absolute()
                            .top(-m.space.xs)
                            .left_0()
                            .right_0()
                            .h(m.space.xxs)
                            .rounded(m.layout.divider)
                            .bg(self.palette.status_caution),
                    )
                })
            }))
    }
}
