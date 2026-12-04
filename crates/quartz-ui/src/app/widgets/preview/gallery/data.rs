//! Supporting examples in the component board; page integration follows in later redesign phases.

use super::super::RampExt as _;
use super::{
    ButtonContent, ButtonStyle, CategoryColor, ChipTone, ControlState, Density, DesignIcon,
    PaletteSlot, Ramp, Widgets,
};

use gpui_kit::{
    Div, InteractiveElement as _, IntoElement as _, ParentElement as _, Styled, assets::IconName,
    div, prelude::FluentBuilder as _, px, relative,
};

impl Widgets<'_> {
    pub(super) fn gallery_code(&self) -> Div {
        let m = self.metrics;
        let code = div().relative().flex().flex_col().w_full().max_w(m.gallery.code_width).py(m.space.xs)
            .bg(self.palette.fill_control).border(m.layout.divider).border_color(self.palette.stroke_control)
            .rounded(m.radius.control).overflow_hidden().font(self.mono_font())
            .text_size((m.ramp(Ramp::Body).font_size-m.layout.divider)*self.text_scale.for_gpui())
            .line_height(self.line_height(Ramp::Body))
            .child(self.bottom_rule(self.palette.stroke_control_strong,m.layout.divider))
            .children([
                ("14","when = [",false),
                ("15","  { field = \"web.domain\", op = \"domain_suffix\", value = \"docs.example\" },",false),
                ("16","  { field = \"web.domian\", op = \"equals\", value = \"x\" },",true),
                ("17","]",false),
            ].map(|(number,line,error)| self.gallery_row()
                .when(error, |body| body.bg(self.palette.status_critical_bg))
                .child(div().w(m.gallery.doc_gap+m.space.xs).pr(m.space.m).text_right().flex_shrink_0()
                    .border_l(m.layout.indicator_width).border_color(if error {self.palette.status_critical}else{self.palette.transparent})
                    .text_color(if error {self.palette.status_critical}else{self.palette.text_tertiary}).child(number))
                .child(div().min_w(px(0.)).truncate().pr(m.space.m).child(line))));
        self.gallery_spec(
            "等宽代码编辑区 · 行号 + 错误行标记（13/20 Cascadia Mono）",
            [code.into_any_element()],
        )
    }

    pub(super) fn gallery_lists(&self) -> Div {
        let m = self.metrics;
        let mut ranks = self
            .card()
            .flex()
            .flex_col()
            .gap(m.space.xxs)
            .p(m.space.xs)
            .flex_1()
            .min_w(m.gallery.tree_width);
        for (index, (_icon, name, duration, fraction)) in [
            (IconName::Code, "Visual Studio Code", "4 小时 5 分", 1.),
            (
                IconName::Globe,
                "Microsoft Edge",
                "1 小时 35 分",
                95. / 245.,
            ),
            (IconName::MessageCircle, "飞书", "1 小时 7 分", 67. / 245.),
            (IconName::Send, "微信", "30 分", 30. / 245.),
        ]
        .into_iter()
        .enumerate()
        {
            let state = match index {
                1 => ControlState::Hover,
                2 => ControlState::Pressed,
                3 => ControlState::Focus,
                _ => ControlState::Rest,
            };
            let body = div()
                .id(("rank-row", index))
                .flex()
                .items_center()
                .gap(m.space.m)
                .min_h(m.density(Density::Compact).row_height)
                .px(m.space.m)
                .py(m.space.xxs)
                .rounded(m.radius.control)
                .when(state == ControlState::Hover, |body| {
                    body.bg(self.palette.fill_subtle_hover)
                })
                .when(state == ControlState::Pressed, |body| {
                    body.bg(self.palette.fill_subtle_pressed)
                })
                .child(self.gallery_app_icon(
                    match index {
                        0 => 0,
                        1 => 1,
                        2 => 2,
                        _ => 3,
                    },
                    false,
                ))
                .child(div().flex_1().min_w(px(0.)).truncate().child(name))
                .child(
                    div()
                        .w(relative(0.4))
                        .min_w(m.components.setting_height)
                        .flex()
                        .child(self.gallery_rank_bar(index, fraction)),
                )
                .child(
                    div()
                        .tabular_figures()
                        .text_color(self.palette.text_secondary)
                        .child(duration),
                );
            ranks = ranks.child(self.control(body, state));
        }
        let mut objects = self
            .card()
            .flex()
            .flex_col()
            .gap(m.space.xxs)
            .p(m.space.xs)
            .flex_1()
            .min_w(m.gallery.tree_width);
        for (index, (name, slot)) in [("开发", 8), ("学习", 1), ("Research", 14)]
            .into_iter()
            .enumerate()
        {
            objects = objects.child(
                self.gallery_row()
                    .relative()
                    .px(m.space.m)
                    .py(m.space.xs)
                    .gap(m.space.m)
                    .min_h(m.density(Density::Standard).row_height)
                    .rounded(m.radius.control)
                    .when(index > 0, |body| body.bg(self.palette.fill_subtle_hover))
                    .when(index == 2, |body| {
                        body.child(self.indicator_bar(
                            self.palette.accent_fill,
                            m.density(Density::Standard).row_height,
                        ))
                    })
                    .child(
                        div()
                            .size(m.space.xl)
                            .flex_shrink_0()
                            .ml(-m.space.xs)
                            .mr(-m.space.s)
                            .when(index == 1, |body| {
                                body.child(self.gallery_design_icon(DesignIcon::Handle))
                            }),
                    )
                    .child(self.category_mark(
                        div().size(m.space.l).rounded(m.radius.narrow),
                        CategoryColor::Palette(PaletteSlot::numbered(slot)),
                    ))
                    .child(div().flex_1().min_w(px(0.)).truncate().child(name))
                    .child(self.chip(
                        if index == 2 {
                            ChipTone::Accent
                        } else {
                            ChipTone::Neutral
                        },
                        if index == 2 { "用户" } else { "内置" },
                    ))
                    .when(index == 1, |body| {
                        body.child(
                            self.button_in_state(
                                "edit-category",
                                Density::Compact,
                                ButtonContent::Label(String::new()),
                                ButtonStyle::Subtle,
                                ControlState::Rest,
                            )
                            .p_0()
                            .child(self.gallery_design_icon(DesignIcon::Edit)),
                        )
                    })
                    .child(self.icon_button(
                        ("category-more", index),
                        Density::Compact,
                        IconName::Ellipsis,
                        "更多",
                        ControlState::Rest,
                    )),
            );
        }
        let queue = self
            .card()
            .flex()
            .flex_col()
            .p(m.space.xs)
            .gap(m.space.xxs)
            .flex_1()
            .min_w(m.gallery.tree_width)
            .child(
                self.gallery_row()
                    .gap(m.space.m)
                    .px(m.space.m)
                    .py(m.space.xxs)
                    .min_h(m.density(Density::Compact).row_height)
                    .child(self.gallery_app_icon(5, false))
                    .child(
                        self.gallery_col(px(0.))
                            .flex_1()
                            .child("Notion")
                            .child(self.gallery_label("notion.exe").font(self.mono_font())),
                    )
                    .child(
                        div()
                            .tabular_figures()
                            .text_color(self.palette.text_secondary)
                            .child("1 小时 20 分"),
                    )
                    .child(self.button(
                        "queue-create",
                        Density::Compact,
                        ButtonContent::Label("创建规则…".into()),
                    )),
            )
            .child(
                self.gallery_row()
                    .gap(m.space.m)
                    .px(m.space.m)
                    .py(m.space.xxs)
                    .min_h(m.density(Density::Compact).row_height)
                    .text_color(self.palette.text_disabled)
                    .child(div().w(m.space.xl))
                    .child(div().flex_1().child("已隐藏应用 · 不可操作"))
                    .child("12 分"),
            );
        self.gallery_section(
            "9 · 列表行（一种组件，三种变体）",
            Some("文字一律从卡片边缘 16 px 起；名称列省略号，数值列按内容宽度。"),
            self.gallery_board().child(
                self.gallery_row()
                    .items_start()
                    .flex_wrap()
                    .gap(m.space.l)
                    .child(
                        self.gallery_col(m.space.s)
                            .flex_1()
                            .child(
                                self.gallery_label("排行行 · 紧凑 32 · 默认 / 悬停 / 按下 / 聚焦"),
                            )
                            .child(ranks),
                    )
                    .child(
                        self.gallery_col(m.space.s)
                            .flex_1()
                            .child(
                                self.gallery_label("对象行 · 标准 40 · 悬停才出现行内操作 / 选中"),
                            )
                            .child(objects),
                    )
                    .child(
                        self.gallery_col(m.space.s)
                            .flex_1()
                            .child(self.gallery_label("队列行 · 名称 / 时长 / 主操作"))
                            .child(queue),
                    ),
            ),
        )
    }

    fn gallery_rank_bar(&self, index: usize, fraction: f32) -> Div {
        let m = self.metrics;
        let split: &[(u8, u16)] = match index {
            0 => &[(8, 230), (0, 15)],
            1 => &[(8, 25), (2, 30), (13, 40)],
            2 => &[(3, 67)],
            _ => &[(3, 30)],
        };
        self.gallery_row()
            .h(m.space.s)
            .w(relative(fraction))
            .min_w(m.space.xs)
            .gap(m.layout.divider)
            .rounded(m.radius.narrow)
            .overflow_hidden()
            .children(split.iter().map(|&(slot, minutes)| {
                self.category_mark(
                    div()
                        .h_full()
                        .flex_grow(f32::from(minutes))
                        .flex_basis(px(0.))
                        .min_w(m.space.xxs),
                    category(slot),
                )
            }))
    }

    pub(super) fn gallery_tree(&self) -> Div {
        let m = self.metrics;
        self.gallery_col(px(0.)).w(m.gallery.tree_width).children(
            [
                ("内置分类", false, true, ControlState::Rest),
                ("Study sites", true, false, ControlState::Rest),
                ("Weekend mode", true, false, ControlState::Hover),
                ("内置隐私", false, false, ControlState::Focus),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (name, indent, open, state))| {
                let row = div()
                    .id(("tree-row", index))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(m.space.s)
                    .min_h(m.density(Density::Compact).row_height)
                    .pr(m.space.s)
                    .py(m.space.xxs)
                    .pl(m.space.xs + if indent { m.space.xl } else { px(0.) })
                    .rounded(m.radius.control)
                    .when(index == 1 || state == ControlState::Hover, |body| {
                        body.bg(self.palette.fill_subtle_hover)
                    })
                    .when(index == 1, |body| {
                        body.child(self.indicator_bar(
                            self.palette.accent_fill,
                            m.density(Density::Compact).row_height,
                        ))
                    })
                    .child(
                        div()
                            .size(m.space.xxl)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(!indent, |body| {
                                body.child(self.icon(
                                    if open {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    },
                                    Density::Compact,
                                    self.palette.text_secondary,
                                ))
                            }),
                    )
                    .child(div().flex_1().min_w(px(0.)).truncate().child(name))
                    .map(|body| {
                        if index == 2 {
                            body.child(self.chip(ChipTone::Muted, "已停用"))
                        } else if !indent {
                            body.child(self.chip(ChipTone::Neutral, "内置"))
                        } else {
                            body.child(self.gallery_label("+2 ~1 −1"))
                        }
                    })
                    .child(self.gallery_label(if indent { "3" } else { "12" }));
                self.control(row, state)
            }),
        )
    }

    pub(super) fn gallery_calendar(&self) -> Div {
        let m = self.metrics;
        let mut calendar = self
            .menu()
            .w(m.gallery.tile_width)
            .child(
                self.gallery_row()
                    .pl(m.space.m)
                    .py(m.space.xs)
                    .child(
                        div()
                            .ramp(self, Ramp::BodyStrong)
                            .flex_1()
                            .child("2026年11月"),
                    )
                    .child(self.icon_button(
                        "previous-month",
                        Density::Compact,
                        IconName::ChevronLeft,
                        "上个月",
                        ControlState::Rest,
                    ))
                    .child(self.icon_button(
                        "next-month",
                        Density::Compact,
                        IconName::ChevronRight,
                        "下个月",
                        ControlState::Disabled,
                    )),
            )
            .child(
                self.gallery_row().children(
                    ["一", "二", "三", "四", "五", "六", "日"]
                        .map(|day| self.gallery_label(day).flex_1().text_center()),
                ),
            );
        for week in 0..6_u16 {
            calendar = calendar.child(self.gallery_row().children((0..7_u16).map(|weekday| {
                let index = week * 7 + weekday;
                let day = if index < 6 {
                    index + 26
                } else if index < 36 {
                    index - 5
                } else {
                    index - 35
                };
                let outside = !(6..36).contains(&index);
                let selected = !outside && day == 16;
                self.gallery_row()
                    .flex_1()
                    .h(m.gallery.doc_gap)
                    .justify_center()
                    .child(
                        div()
                            .size(m.space.xxxl + m.space.xs)
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .text_color(if selected {
                                self.palette.text_on_accent
                            } else if outside {
                                self.palette.text_tertiary
                            } else if day > 16 {
                                self.palette.text_disabled
                            } else {
                                self.palette.text_primary
                            })
                            .when(selected, |body| body.bg(self.palette.accent_fill))
                            .child(day.to_string()),
                    )
            })));
        }
        calendar
    }
}

pub(super) fn category(slot: u8) -> CategoryColor {
    if slot == 0 {
        CategoryColor::Neutral
    } else {
        CategoryColor::Palette(PaletteSlot::numbered(slot))
    }
}
