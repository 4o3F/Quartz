//! Component board fixtures from `docs/design/redesign/src/quartz/docs/components.tsx`.

use super::{ButtonContent, ButtonStyle, ControlState, Density, STATES, SegmentOptions, Widgets};
use gpui_kit::{Div, IntoElement as _, ParentElement as _, Styled, assets::IconName, div};

impl Widgets<'_> {
    pub(super) fn gallery_buttons(&self) -> Div {
        let m = self.metrics;
        let header = self
            .gallery_row()
            .gap(m.space.m)
            .child(div().w(m.gallery.label_width).flex_shrink_0())
            .children(STATES.map(|(_, label)| self.gallery_label(label).flex_1()));
        let mut board = self.gallery_col(m.space.s).child(header);
        for (index, (label, style, content)) in [
            (
                "主按钮",
                ButtonStyle::Accent,
                ButtonContent::Label("开始任务".into()),
            ),
            (
                "普通",
                ButtonStyle::Standard,
                ButtonContent::Label("预约".into()),
            ),
            (
                "无边框 subtle",
                ButtonStyle::Subtle,
                ButtonContent::IconLabel(IconName::Copy, "复制".into()),
            ),
            (
                "仅图标",
                ButtonStyle::Subtle,
                ButtonContent::Icon(IconName::Ellipsis),
            ),
            (
                "危险确认",
                ButtonStyle::Danger,
                ButtonContent::Label("删除 5 天记录".into()),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            board = board.child(
                self.gallery_row()
                    .gap(m.space.m)
                    .min_h(m.density(Density::Standard).row_height)
                    .child(
                        self.gallery_label(label)
                            .w(m.gallery.label_width)
                            .flex_shrink_0(),
                    )
                    .children(STATES.into_iter().enumerate().map(|(column, (state, _))| {
                        self.gallery_row().flex_1().child(self.button_in_state(
                            ("button-state", index * STATES.len() + column),
                            Density::Standard,
                            content.clone(),
                            style,
                            state,
                        ))
                    })),
            );
        }
        board = board.child(
            self.gallery_row()
                .gap(m.space.m)
                .child(
                    self.gallery_label("紧凑 24")
                        .w(m.gallery.label_width)
                        .flex_shrink_0(),
                )
                .children(STATES.into_iter().enumerate().map(|(column, (state, _))| {
                    self.gallery_row()
                        .flex_1()
                        .gap(m.space.xs)
                        .child(self.button_in_state(
                            ("compact-secondary", column),
                            Density::Compact,
                            ButtonContent::Label("休息".into()),
                            ButtonStyle::Standard,
                            state,
                        ))
                        .child(self.button_in_state(
                            ("compact-primary", column),
                            Density::Compact,
                            ButtonContent::Label("创建".into()),
                            ButtonStyle::Accent,
                            state,
                        ))
                })),
        );
        let board = self.gallery_board().child(board).child(
            self.gallery_spec(
                "带进度（加载）",
                [
                    self.loading_button(
                        "starting",
                        Density::Standard,
                        "正在启动核心…",
                        ButtonStyle::Accent,
                    )
                    .into_any_element(),
                    self.loading_button(
                        "saving",
                        Density::Standard,
                        "正在保存…",
                        ButtonStyle::Standard,
                    )
                    .into_any_element(),
                    self.loading_button(
                        "previewing",
                        Density::Compact,
                        "预览中",
                        ButtonStyle::Standard,
                    )
                    .into_any_element(),
                ],
            ),
        );
        self.gallery_section(
            "4 · 按钮",
            Some("危险按钮只出现在确认对话框中；判失败、熄灭不用危险样式。"),
            board,
        )
    }

    pub(super) fn gallery_segments(&self) -> Div {
        self.gallery_section(
            "5 · 分段控件 & 子页标签",
            None,
            self.gallery_board().child(
                self.gallery_row()
                    .flex_wrap()
                    .gap(self.metrics.space.xxl)
                    .children([
                        self.gallery_spec(
                            "2 项 · 标准",
                            [self
                                .gallery_seg(
                                    "two-segments",
                                    &["固定时长", "开放式"],
                                    0,
                                    SegmentOptions::default(),
                                )
                                .into_any_element()],
                        ),
                        self.gallery_spec(
                            "3 项 · 悬停第 2 项",
                            [self
                                .gallery_seg(
                                    "three-segments",
                                    &["应用", "网站", "文档"],
                                    0,
                                    SegmentOptions {
                                        hover_index: Some(1),
                                        ..Default::default()
                                    },
                                )
                                .into_any_element()],
                        ),
                        self.gallery_spec(
                            "4 项 · 紧凑",
                            [self
                                .gallery_seg(
                                    "four-segments",
                                    &["日", "周", "月", "年"],
                                    2,
                                    SegmentOptions {
                                        density: Density::Compact,
                                        ..Default::default()
                                    },
                                )
                                .into_any_element()],
                        ),
                        self.gallery_spec(
                            "聚焦 / 禁用",
                            [
                                self.gallery_seg(
                                    "focus-segments",
                                    &["专注", "中性", "分心"],
                                    0,
                                    SegmentOptions {
                                        state: ControlState::Focus,
                                        ..Default::default()
                                    },
                                )
                                .into_any_element(),
                                self.gallery_seg(
                                    "disabled-segments",
                                    &["满足", "未满足"],
                                    1,
                                    SegmentOptions {
                                        state: ControlState::Disabled,
                                        ..Default::default()
                                    },
                                )
                                .into_any_element(),
                            ],
                        ),
                    ]),
            ),
        )
    }
}
