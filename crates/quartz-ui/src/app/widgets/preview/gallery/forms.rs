//! Component board fixtures from `docs/design/redesign/src/quartz/docs/components.tsx`.

use super::{
    ButtonContent, ButtonStyle, ChoiceOptions, ControlState, Density, DesignIcon, FieldOptions,
    InputOptions, Ramp, SettingOptions, ToggleOptions, Widgets,
};
use gpui_kit::{
    Div, IntoElement as _, ParentElement as _, Styled, assets::IconName, div,
    prelude::FluentBuilder as _,
};

impl Widgets<'_> {
    pub(super) fn gallery_forms(&self) -> Div {
        let m = self.metrics;
        let header = self
            .gallery_row()
            .gap(m.space.m)
            .child(div().w(m.gallery.label_width).flex_shrink_0())
            .children(
                ["默认", "悬停", "输入中", "错误", "禁用"]
                    .map(|text| self.gallery_label(text).flex_1()),
            );
        let mut board = self.gallery_col(m.space.s).child(header);
        for (row, label) in ["单行文本", "数字", "时间 HH:MM", "紧凑"]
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
                    .children((0..5).map(|column| {
                        let options = InputOptions {
                            density: if row == 3 {
                                Density::Compact
                            } else {
                                Density::Standard
                            },
                            state: match column {
                                1 => ControlState::Hover,
                                4 => ControlState::Disabled,
                                _ => ControlState::Rest,
                            },
                            active: column == 2,
                            invalid: column == 3,
                            mono: row == 1 || row == 2,
                        };
                        let (value, placeholder, width) = match row {
                            0 => (
                                if column == 0 { "" } else { "深度工作" },
                                "名称",
                                m.gallery.input_width,
                            ),
                            1 => ("45", "", m.gallery.number_width),
                            2 => (
                                if column == 3 { "25:10" } else { "15:12" },
                                "",
                                m.gallery.time_width,
                            ),
                            _ => ("", "搜索", m.gallery.input_width),
                        };
                        let content = self
                            .gallery_row()
                            .flex_1()
                            .gap(m.space.s)
                            .when(row == 3, |body| {
                                body.child(self.icon(
                                    IconName::Search,
                                    Density::Standard,
                                    self.palette.text_secondary,
                                ))
                            })
                            .child(self.input_value(value, placeholder))
                            .when(column == 2 && row == 0, |body| {
                                body.child(
                                    div()
                                        .w(m.layout.divider)
                                        .h(self.line_height(Ramp::Body))
                                        .bg(self.palette.text_primary),
                                )
                            })
                            .when(row == 1, |body| body.child(self.gallery_label("分钟")));
                        self.gallery_row().flex_1().child(
                            self.input(("input-state", row * 5 + column), options, content)
                                .w(width),
                        )
                    })),
            );
        }
        let board = self
            .gallery_board()
            .child(board)
            .child(
                self.gallery_row()
                    .flex_wrap()
                    .items_start()
                    .gap(m.space.xxl)
                    .child(
                        self.gallery_spec(
                            "日期按钮（打开日历）",
                            [self
                                .button(
                                    "date",
                                    Density::Standard,
                                    ButtonContent::IconLabel(
                                        IconName::Calendar,
                                        "11月16日 周一".into(),
                                    ),
                                )
                                .child(self.icon(
                                    IconName::ChevronDown,
                                    Density::Compact,
                                    self.palette.text_primary,
                                ))
                                .into_any_element()],
                        ),
                    )
                    .child(
                        self.gallery_spec(
                            "下拉选择 · 默认 / 悬停 / 禁用",
                            [
                                self.select(
                                    "select-default",
                                    Density::Standard,
                                    "跟随系统",
                                    ControlState::Rest,
                                )
                                .into_any_element(),
                                self.select(
                                    "select-hover",
                                    Density::Standard,
                                    "24 小时",
                                    ControlState::Hover,
                                )
                                .into_any_element(),
                                self.select(
                                    "select-disabled",
                                    Density::Standard,
                                    "周一",
                                    ControlState::Disabled,
                                )
                                .into_any_element(),
                            ],
                        ),
                    ),
            )
            .child(
                self.gallery_spec(
                    "开关 · 关 / 开 / 悬停 / 按下 / 禁用 / 保存中",
                    [
                        (false, ControlState::Rest, false),
                        (true, ControlState::Rest, false),
                        (true, ControlState::Hover, false),
                        (false, ControlState::Pressed, false),
                        (true, ControlState::Disabled, false),
                        (true, ControlState::Disabled, true),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (on, state, busy))| {
                        self.toggle(
                            ("toggle", index),
                            ToggleOptions {
                                on,
                                state,
                                busy,
                                label: Some(if on { "开" } else { "关" }),
                            },
                        )
                        .into_any_element()
                    }),
                ),
            )
            .child(
                self.gallery_row()
                    .flex_wrap()
                    .items_start()
                    .gap(m.space.xxl)
                    .child(
                        self.gallery_spec(
                            "复选框",
                            [
                                self.check(
                                    "unchecked",
                                    ChoiceOptions {
                                        label: Some("未选"),
                                        ..Default::default()
                                    },
                                )
                                .into_any_element(),
                                self.check(
                                    "checked",
                                    ChoiceOptions {
                                        on: true,
                                        label: Some("已选"),
                                        ..Default::default()
                                    },
                                )
                                .into_any_element(),
                                self.check(
                                    "check-hover",
                                    ChoiceOptions {
                                        state: ControlState::Hover,
                                        label: Some("悬停"),
                                        ..Default::default()
                                    },
                                )
                                .into_any_element(),
                                self.check(
                                    "check-disabled",
                                    ChoiceOptions {
                                        on: true,
                                        state: ControlState::Disabled,
                                        label: Some("禁用"),
                                        ..Default::default()
                                    },
                                )
                                .into_any_element(),
                            ],
                        ),
                    )
                    .child(
                        self.gallery_spec(
                            "单选组",
                            [
                                self.radio(
                                    "manual",
                                    ChoiceOptions {
                                        label: Some("手动"),
                                        ..Default::default()
                                    },
                                )
                                .into_any_element(),
                                self.radio(
                                    "automatic",
                                    ChoiceOptions {
                                        on: true,
                                        label: Some("自动建议"),
                                        ..Default::default()
                                    },
                                )
                                .into_any_element(),
                                self.radio(
                                    "radio-disabled",
                                    ChoiceOptions {
                                        state: ControlState::Disabled,
                                        label: Some("禁用"),
                                        ..Default::default()
                                    },
                                )
                                .into_any_element(),
                            ],
                        ),
                    ),
            )
            .child(
                self.gallery_spec(
                    "热键录入 · 显示 / 录入中",
                    [
                        self.kbd("Ctrl+Alt+Shift+S").into_any_element(),
                        self.input(
                            "hotkey",
                            InputOptions {
                                active: true,
                                ..Default::default()
                            },
                            self.gallery_row()
                                .gap(m.space.s)
                                .child(self.gallery_design_icon(DesignIcon::Keyboard))
                                .child("请按热键，Esc 取消"),
                        )
                        .into_any_element(),
                    ],
                ),
            )
            .child(
                self.gallery_row()
                    .items_start()
                    .flex_wrap()
                    .gap(m.space.xl)
                    .child(
                        self.field(
                            FieldOptions {
                                label: Some("备注"),
                                help: Some("多行文本带字数计数"),
                                ..Default::default()
                            },
                            self.text_area(
                                "notes",
                                InputOptions::default(),
                                Some(2),
                                div().child("讨论了时间轴缩放方案"),
                                Some("10 / 4096"),
                            ),
                        )
                        .flex_1()
                        .min_w(m.gallery.field_width),
                    )
                    .child(
                        self.gallery_col(m.space.l)
                            .flex_1()
                            .min_w(m.gallery.field_width)
                            .child(self.field(
                                FieldOptions {
                                    label: Some("名称"),
                                    required: true,
                                    help: Some("帮助文字 caption / secondary"),
                                    error: None,
                                },
                                self.input(
                                    "name",
                                    InputOptions::default(),
                                    self.input_value("Study sites", ""),
                                ),
                            ))
                            .child(
                                self.field(
                                    FieldOptions {
                                        label: Some("时间范围"),
                                        error: Some("结束时间必须晚于开始时间。"),
                                        ..Default::default()
                                    },
                                    self.input(
                                        "invalid-time",
                                        InputOptions {
                                            invalid: true,
                                            mono: true,
                                            ..Default::default()
                                        },
                                        self.input_value("15:05", ""),
                                    )
                                    .w(m.gallery.chart_height),
                                ),
                            ),
                    ),
            )
            .child(self.gallery_code());
        self.gallery_section("6 · 输入 & 7 · 表单字段", None, board)
    }

    pub(super) fn gallery_settings(&self) -> Div {
        let m = self.metrics;
        let mut rows = self.card().overflow_hidden().flex().flex_col();
        for (index, (title, description, error, on, sub)) in [
            ("开机自启", Some("登录后在后台开始记录"), None, true, false),
            ("界面常驻", Some("可展开的子设置"), None, false, false),
            ("关闭常驻后的界面预热", None, None, true, true),
            (
                "单项保存失败",
                None,
                Some("无法保存：注册表写入被拒绝。请重试。"),
                false,
                false,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let controls = self
                .gallery_row()
                .gap(m.space.s)
                .child(self.toggle(
                    ("setting-toggle", index),
                    ToggleOptions {
                        on,
                        label: Some(if on { "开" } else { "关" }),
                        ..Default::default()
                    },
                ))
                .when(index == 1, |body| {
                    body.child(
                        self.button_in_state(
                            "expander",
                            Density::Standard,
                            ButtonContent::Label(String::new()),
                            ButtonStyle::Subtle,
                            ControlState::Rest,
                        )
                        .w(m.density(Density::Standard).control_height)
                        .p_0()
                        .accessibility_label("收起")
                        .child(
                            self.icon(
                                IconName::ChevronDown,
                                Density::Compact,
                                self.palette.text_primary,
                            )
                            .rotate(gpui_kit::radians(std::f32::consts::PI)),
                        ),
                    )
                });
            rows = rows.child(
                self.setting(
                    SettingOptions {
                        icon: (!sub).then_some(IconName::Settings),
                        title,
                        description,
                        error,
                        sub,
                        ..Default::default()
                    },
                    controls,
                )
                .when(index != 0, |row| {
                    row.border_t(m.layout.divider)
                        .border_color(self.palette.stroke_divider)
                }),
            );
        }
        self.gallery_section("8 · 设置行", None, rows)
    }
}
