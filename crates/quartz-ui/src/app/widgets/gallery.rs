//! Native fixture in the section/state order of `docs/design/redesign/src/quartz/docs/components.tsx`.

mod charts;
mod controls;
mod data;
mod forms;
mod timeline;

use super::{Button, ControlDiv};

use super::{
    ButtonContent, ButtonStyle, CardOptions, ChipTone, ChoiceOptions, ControlState, Density,
    EmptyOptions, FieldOptions, HeaderOptions, InfoBarOptions, InfoBarStyle, InputOptions,
    MenuItem, ProgressWeight, Ramp, RampExt as _, RingSize, RingTone, Segment, SegmentOptions,
    SettingOptions, StatOptions, Tab, ToggleOptions, Widgets,
};
use crate::{
    app::icons::DesignIcon,
    model::{CategoryColor, PaletteSlot},
};
use gpui_kit::{
    AnyElement, Div, InteractiveElement as _, IntoElement, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled, assets::IconName, component::Icon, div,
    prelude::FluentBuilder as _, px,
};

const STATES: [(ControlState, &str); 5] = [
    (ControlState::Rest, "默认"),
    (ControlState::Hover, "悬停"),
    (ControlState::Pressed, "按下"),
    (ControlState::Focus, "聚焦"),
    (ControlState::Disabled, "禁用"),
];

impl Widgets<'_> {
    /// Independent scrollable `components` scenario from `docs/components.tsx`.
    pub(crate) fn component_gallery(&self) -> Stateful<Div> {
        let m = self.metrics;
        let introduction = self.gallery_col(m.space.xs)
            .child(div().ramp(self, Ramp::Title).child("组件库"))
            .child(div().text_color(self.palette.text_secondary).child("20 个首批组件。所有状态用静态类名（is-hover / is-pressed / is-focus / is-disabled）画出，便于逐一对照实现。用顶部开关查看深色、高对比度与文字缩放。"));
        let page = self
            .gallery_col(m.gallery.doc_gap)
            .max_w(m.layout.max_content_width)
            .mx_auto()
            .child(introduction)
            .child(self.gallery_headers())
            .child(self.gallery_cards())
            .child(self.gallery_buttons())
            .child(self.gallery_segments())
            .child(self.gallery_forms())
            .child(self.gallery_settings())
            .child(self.gallery_lists())
            .child(self.gallery_chips())
            .child(self.gallery_notices())
            .child(self.gallery_data_states())
            .child(self.gallery_charts())
            .child(self.gallery_timeline())
            .child(self.gallery_overlays());
        div()
            .id("components-gallery")
            .size_full()
            .p(m.space.xxxl)
            .pb(m.components.empty_icon)
            .overflow_y_scroll()
            .bg(self.palette.bg_base)
            .ramp(self, Ramp::Body)
            .tabular_figures()
            .text_color(self.palette.text_primary)
            .child(page)
    }

    fn gallery_row(&self) -> Div {
        div().flex().items_center().min_w(px(0.))
    }
    fn gallery_col(&self, gap: gpui_kit::Pixels) -> Div {
        div().flex().flex_col().min_w(px(0.)).gap(gap)
    }
    fn gallery_label(&self, text: &str) -> Div {
        div()
            .ramp(self, Ramp::Caption)
            .text_color(self.palette.text_tertiary)
            .child(text.to_owned())
    }
    fn gallery_board(&self) -> Div {
        self.gallery_col(self.metrics.space.l)
            .p(self.metrics.space.xxl)
            .bg(self.palette.fill_layer)
            .border(self.metrics.layout.divider)
            .border_color(self.palette.stroke_card)
            .rounded(self.metrics.radius.card)
    }
    fn gallery_section(
        &self,
        title: &str,
        description: Option<&str>,
        content: impl IntoElement,
    ) -> Div {
        self.gallery_col(self.metrics.space.l)
            .child(
                self.gallery_col(self.metrics.space.xs)
                    .child(div().ramp(self, Ramp::Subtitle).child(title.to_owned()))
                    .when_some(description, |body, description| {
                        body.child(
                            div()
                                .text_color(self.palette.text_secondary)
                                .child(description.to_owned()),
                        )
                    }),
            )
            .child(content)
    }
    fn gallery_spec(&self, label: &str, items: impl IntoIterator<Item = AnyElement>) -> Div {
        self.gallery_col(self.metrics.space.s)
            .child(self.gallery_label(label))
            .child(
                self.gallery_row()
                    .flex_wrap()
                    .gap(self.metrics.space.m)
                    .children(items),
            )
    }
    fn gallery_btn(&self, id: &'static str, label: &str, style: ButtonStyle) -> Button {
        self.button_in_state(
            id,
            Density::Standard,
            ButtonContent::Label(label.to_owned()),
            style,
            ControlState::Rest,
        )
    }
    fn gallery_seg(
        &self,
        id: &'static str,
        labels: &[&str],
        value: usize,
        options: SegmentOptions,
    ) -> ControlDiv {
        let ids = ["segment-0", "segment-1", "segment-2", "segment-3"];
        self.segmented_in_state(
            id,
            labels
                .iter()
                .zip(ids)
                .enumerate()
                .map(|(value, (label, id))| Segment {
                    id,
                    label: (*label).to_owned(),
                    value,
                }),
            value,
            options,
            |_| |_, _, _| {},
        )
    }
    fn gallery_app_icon(&self, app: u8, small: bool) -> Div {
        let m = self.metrics;
        let (short, background) = match app {
            0 => ("</>", self.palette.sample_editor),
            1 => ("e", self.palette.sample_browser),
            2 => ("飞", self.palette.sample_chat),
            3 => ("微", self.palette.sample_messenger),
            4 => (">_", self.palette.sample_terminal),
            _ => ("N", self.palette.sample_notion),
        };
        let size = if small { m.space.l } else { m.space.xl };
        let font_size = m.ramp(Ramp::Caption).font_size
            - if small {
                m.layout.indicator_width
            } else {
                m.layout.divider
            };
        div()
            .size(size)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(m.radius.control)
            .bg(background)
            .text_color(self.palette.text_on_color_white)
            .ramp(self, Ramp::Caption)
            .text_size(font_size)
            .line_height(font_size)
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .when(self.palette.contrast == super::ContrastMode::High, |body| {
                body.border(m.layout.divider)
                    .border_color(self.palette.text_primary)
            })
            .child(short)
    }

    fn gallery_design_icon(&self, icon: DesignIcon) -> Icon {
        let density = if matches!(icon, DesignIcon::Edit) {
            Density::Compact
        } else {
            Density::Standard
        };
        Icon::default()
            .path(icon.path(density))
            .size(self.metrics.density(density).icon_size)
    }

    fn gallery_headers(&self) -> Div {
        let m = self.metrics;
        let tabs = self.tabs(
            "gallery-tabs",
            [
                Tab {
                    id: "rules-tab",
                    label: "规则集".into(),
                    count: None,
                },
                Tab {
                    id: "categories-tab",
                    label: "分类".into(),
                    count: None,
                },
                Tab {
                    id: "unclassified-tab",
                    label: "未分类".into(),
                    count: Some(4),
                },
            ],
            0,
            |_| |_, _, _| {},
        );
        let actions = self
            .gallery_row()
            .gap(m.space.s)
            .child(self.gallery_btn("secondary", "次要", ButtonStyle::Standard))
            .child(self.accent_button(
                "new-rule",
                Density::Standard,
                ButtonContent::IconLabel(IconName::Plus, "新建规则集".into()),
            ));
        let head = self.page_head(
            HeaderOptions {
                title: "分类与规则",
                description: None,
                meta: Some("副信息 · 11月10日 – 11月16日"),
            },
            actions,
            Some(tabs),
        );
        let navigation = self
            .gallery_col(m.space.xxs)
            .w(m.layout.nav_width)
            .child(self.gallery_label("侧边栏 240 · 项高 36"))
            .child(self.gallery_nav("nav-menu", IconName::Menu, None, false, ControlState::Rest))
            .child(self.gallery_nav(
                "nav-today",
                IconName::Calendar,
                Some("今天（选中，Filled 图标）"),
                true,
                ControlState::Rest,
            ))
            .child(self.gallery_nav(
                "nav-week",
                IconName::CalendarRange,
                Some("本周（悬停）"),
                false,
                ControlState::Hover,
            ))
            .child(self.gallery_nav(
                "nav-selfreg",
                IconName::Shield,
                Some("自控"),
                false,
                ControlState::Rest,
            ))
            .child(self.gallery_nav(
                "nav-settings",
                IconName::Settings,
                Some("设置（聚焦）"),
                false,
                ControlState::Focus,
            ));
        let rail = self
            .gallery_col(m.space.xxs)
            .w(m.layout.rail_width)
            .child(self.gallery_label("48"))
            .child(self.gallery_nav("rail-menu", IconName::Menu, None, false, ControlState::Rest))
            .child(self.gallery_nav(
                "rail-today",
                IconName::Calendar,
                None,
                true,
                ControlState::Rest,
            ))
            .child(self.gallery_nav(
                "rail-selfreg",
                IconName::Shield,
                None,
                false,
                ControlState::Rest,
            ));
        self.gallery_section(
            "1 · 页面头部 & 20 · 导航",
            None,
            self.gallery_board().child(head).child(
                self.gallery_row()
                    .items_start()
                    .flex_wrap()
                    .gap(m.space.xxl)
                    .child(navigation)
                    .child(rail),
            ),
        )
    }

    fn gallery_nav(
        &self,
        id: &'static str,
        icon: IconName,
        label: Option<&str>,
        selected: bool,
        state: ControlState,
    ) -> ControlDiv {
        let m = self.metrics;
        let body = div()
            .id(id)
            .relative()
            .flex()
            .items_center()
            .gap(m.space.m)
            .min_h(m.density(Density::Standard).control_height + m.space.xs)
            .py(m.space.s)
            .px(m.space.m)
            .rounded(m.radius.control)
            .when(selected || state == ControlState::Hover, |body| {
                body.bg(self.palette.fill_subtle_hover)
            })
            .when(selected, |body| {
                body.child(self.indicator_bar(
                    self.palette.accent_fill,
                    m.density(Density::Standard).control_height + m.space.xs,
                ))
            })
            .child(if icon == IconName::Shield {
                self.gallery_design_icon(DesignIcon::Target)
            } else {
                self.variant_icon(
                    icon,
                    Density::Standard,
                    self.palette.text_primary,
                    if selected {
                        super::super::icons::IconVariant::Selected
                    } else {
                        super::super::icons::IconVariant::Regular
                    },
                )
            })
            .when_some(label, |body, label| body.child(label.to_owned()))
            .when(icon == IconName::Shield, |body| {
                body.child(
                    div()
                        .ramp(self, Ramp::Caption)
                        .bg(self.palette.accent_fill)
                        .text_color(self.palette.text_on_accent)
                        .min_w(m.space.l)
                        .h(m.space.l * self.text_scale.for_gpui())
                        .px(m.space.xs + m.layout.divider)
                        .rounded(m.space.s)
                        .ml_auto()
                        .text_center()
                        .child("2")
                        .when(label.is_none(), |badge| {
                            badge
                                .absolute()
                                .top(m.space.xs)
                                .right(m.space.xs)
                                .size(m.space.s)
                                .min_w(m.space.s)
                                .p_0()
                                .text_size(px(0.))
                        }),
                )
            });
        self.control(body, state)
    }

    fn gallery_cards(&self) -> Div {
        let m = self.metrics;
        let actions = self
            .gallery_row()
            .gap(m.space.s)
            .child(self.gallery_seg(
                "card-seg",
                &["平移", "选择"],
                0,
                SegmentOptions {
                    density: Density::Compact,
                    ..Default::default()
                },
            ))
            .child(self.button_in_state(
                "text-button",
                Density::Compact,
                ButtonContent::Label("文字按钮".into()),
                ButtonStyle::Link,
                ControlState::Rest,
            ));
        let head = self.section_head(
            HeaderOptions {
                title: "时间轴",
                meta: Some("08:45 – 17:15"),
                description: Some("可选说明 caption"),
            },
            actions,
        );
        let cards = self
            .gallery_row()
            .items_stretch()
            .gap(m.rhythm.card_gap)
            .children([
                self.card_with(
                    "plain-card",
                    CardOptions {
                        title: Some("普通卡片"),
                        description: Some("静止无阴影"),
                        ..Default::default()
                    },
                    None,
                )
                .flex_1()
                .child(
                    div()
                        .text_color(self.palette.text_secondary)
                        .child("fill.card + 1 px stroke.card"),
                ),
                self.card_with(
                    "hover-card",
                    CardOptions {
                        title: Some("可点击 · 悬停"),
                        clickable: true,
                        state: ControlState::Hover,
                        ..Default::default()
                    },
                    None,
                )
                .flex_1()
                .child(
                    div()
                        .text_color(self.palette.text_secondary)
                        .child("悬停时 shadow.8"),
                ),
                self.card_with(
                    "selected-card",
                    CardOptions {
                        title: Some("选中"),
                        selected: true,
                        ..Default::default()
                    },
                    None,
                )
                .flex_1()
                .child(
                    div()
                        .text_color(self.palette.text_secondary)
                        .child("2 px 强调色描边（1 px 边框 + 1 px 内阴影）"),
                ),
            ]);
        self.gallery_section(
            "2 · 区块标题 & 3 · 卡片",
            None,
            self.gallery_board().child(head).child(cards),
        )
    }

    fn gallery_chips(&self) -> Div {
        let m = self.metrics;
        let chips = self
            .gallery_col(m.space.m)
            .child(
                self.gallery_row().flex_wrap().gap(m.space.s).children(
                    [
                        (ChipTone::Neutral, "中性 · 内置"),
                        (ChipTone::Accent, "强调 · 新增"),
                        (ChipTone::Solid, "专注中"),
                        (ChipTone::Success, "成功 · 生效"),
                        (ChipTone::Caution, "警告 · 待裁决"),
                        (ChipTone::Critical, "错误 · 注册失败（仅系统）"),
                        (ChipTone::Muted, "已停用"),
                        (ChipTone::Outline, "已被覆盖"),
                    ]
                    .map(|(tone, label)| self.chip(tone, label)),
                ),
            )
            .child(
                self.gallery_row().flex_wrap().gap(m.space.s).children(
                    [
                        (CategoryColor::Palette(PaletteSlot::numbered(2)), "开发"),
                        (CategoryColor::Palette(PaletteSlot::numbered(3)), "沟通"),
                        (CategoryColor::Palette(PaletteSlot::numbered(5)), "娱乐"),
                        (CategoryColor::Neutral, "未分类"),
                    ]
                    .map(|(color, label)| self.category_chip(color, label)),
                ),
            );
        self.gallery_section(
            "10 · 树节点 & 11 · 状态标签",
            None,
            self.gallery_board().child(
                self.gallery_row()
                    .items_start()
                    .flex_wrap()
                    .gap(m.space.xxl)
                    .child(self.gallery_tree())
                    .child(chips),
            ),
        )
    }

    fn gallery_notices(&self) -> Div {
        let mut board = self.gallery_board();
        for (index, (style, title, body, code, action, closable)) in [
            (
                InfoBarStyle::Info,
                "待裁决：2 条",
                "最近一条 21:02 · 监视器",
                None,
                Some("打开裁决…"),
                false,
            ),
            (
                InfoBarStyle::Neutral,
                "记录已暂停",
                "将于 15:30 自动恢复。",
                None,
                Some("恢复"),
                true,
            ),
            (
                InfoBarStyle::Success,
                "已导入",
                "Study sites v4 已生效。",
                None,
                None,
                true,
            ),
            (
                InfoBarStyle::Caution,
                "规则集已更新",
                "Study sites 在别处被修改。",
                None,
                Some("重新加载"),
                false,
            ),
            (
                InfoBarStyle::Critical,
                "无法加载这一天的数据",
                "核心返回了无法识别的结果。",
                Some("invalid_response"),
                Some("重试"),
                false,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let actions = action.map(|label| {
                self.button_in_state(
                    ("notice-action", index),
                    Density::Compact,
                    ButtonContent::Label(label.into()),
                    if index == 0 {
                        ButtonStyle::Accent
                    } else {
                        ButtonStyle::Standard
                    },
                    ControlState::Rest,
                )
                .into_any_element()
            });
            let dismiss = closable.then(|| {
                self.icon_button(
                    ("dismiss-notice", index),
                    Density::Standard,
                    IconName::Close,
                    "关闭",
                    ControlState::Rest,
                )
            });
            board = board.child(self.info_bar(
                InfoBarOptions {
                    style,
                    title: Some(title),
                    body,
                    code,
                    page: index == 4,
                },
                actions,
                dismiss,
            ));
        }
        self.gallery_section(
            "12 · 提示条 InfoBar",
            Some("全站唯一的状态提示组件。行内：圆角 4；页面级：圆角 8、宽度等于内容宽度。"),
            board,
        )
    }

    fn gallery_data_states(&self) -> Div {
        let m = self.metrics;
        let empty = self
            .card_with("empty-card", CardOptions::default(), None)
            .flex_1()
            .min_w(m.gallery.tile_width)
            .child(
                self.empty(
                    EmptyOptions {
                        title: "今天还没有活动记录",
                        description: Some("Quartz 正在记录。"),
                        compact: true,
                    },
                    self.gallery_design_icon(DesignIcon::Bed),
                    Some(
                        self.gallery_btn("empty-action", "主操作（可选）", ButtonStyle::Accent)
                            .into_any_element(),
                    ),
                ),
            );
        let mut skeleton = self
            .card_with("skeleton-card", CardOptions::default(), None)
            .flex_1()
            .min_w(m.gallery.tile_width)
            .child(self.gallery_label("静态灰块，不闪烁，保持最终几何"))
            .child(self.skeleton(m.gallery.label_width, self.step(Ramp::Body).font_size))
            .child(self.skeleton(m.components.kv_value_width, m.space.xxxl));
        for _ in 0..2 {
            skeleton = skeleton.child(
                self.gallery_row()
                    .gap(m.space.m)
                    .child(self.skeleton(m.space.xl, m.space.xl))
                    .child(
                        self.skeleton_block(super::SkeletonTone::Strong)
                            .h(m.space.m)
                            .flex_1(),
                    )
                    .child(self.skeleton(m.components.empty_icon, m.space.m)),
            );
        }
        let stats = self
            .gallery_col(m.space.m)
            .flex_1()
            .min_w(m.gallery.tile_width)
            .child(self.stat(
                "active-stat",
                StatOptions {
                    label: "活跃时长",
                    clickable: false,
                    state: ControlState::Rest,
                },
                [("7".into(), "小时".into()), ("27".into(), "分".into())],
            ))
            .child(self.stat(
                "unknown-stat",
                StatOptions {
                    label: "未分类",
                    clickable: true,
                    state: ControlState::Rest,
                },
                [("15".into(), "分".into())],
            ))
            .child(self.stat(
                "unknown-hover-stat",
                StatOptions {
                    label: "未分类（悬停）",
                    clickable: true,
                    state: ControlState::Hover,
                },
                [("15".into(), "分".into())],
            ));
        self.gallery_section(
            "13 · 空状态 & 14 · 加载骨架 & 15 · 统计数字块",
            None,
            self.gallery_board().child(
                self.gallery_row()
                    .items_start()
                    .flex_wrap()
                    .gap(m.space.xl)
                    .child(empty)
                    .child(skeleton)
                    .child(stats),
            ),
        )
    }

    fn gallery_overlays(&self) -> Div {
        let m = self.metrics;
        let menu = self
            .menu()
            .w(m.gallery.menu_width)
            .child(self.menu_header("将这一段归类为"))
            .children(
                [
                    ("开发", true, ControlState::Rest),
                    ("学习", false, ControlState::Hover),
                    ("沟通", false, ControlState::Rest),
                ]
                .into_iter()
                .enumerate()
                .map(|(index, (label, checked, state))| {
                    self.menu_item(
                        ("menu-choice", index),
                        MenuItem {
                            label,
                            check: Some(checked),
                            state,
                            ..Default::default()
                        },
                    )
                }),
            )
            .child(self.menu_separator())
            .child(self.menu_item(
                "menu-other",
                MenuItem {
                    label: "其他…",
                    check: Some(false),
                    ..Default::default()
                },
            ))
            .child(self.menu_item(
                "menu-disabled",
                MenuItem {
                    label: "不可用项",
                    check: Some(false),
                    state: ControlState::Disabled,
                    hint: Some("原因"),
                    ..Default::default()
                },
            ));
        let tooltip = self
            .flyout()
            .ramp(self, Ramp::Caption)
            .px(m.space.s)
            .pt(m.space.xs + m.layout.divider)
            .pb(m.space.s - m.layout.divider)
            .max_w(m.gallery.tooltip_width)
            .child("tooltip · 12/16 · 圆角 4 · shadow.16");
        let dialog = self
            .dialog(
                "确认熄灭国策",
                div()
                    .text_color(self.palette.text_secondary)
                    .child("以下国策将移回国策库，累计满足天数保留。"),
                [
                    self.gallery_btn("dialog-cancel", "取消", ButtonStyle::Standard)
                        .w_full(),
                    self.gallery_btn("dialog-confirm", "熄灭 2 个国策", ButtonStyle::Accent)
                        .w_full(),
                ],
            )
            .max_w(m.gallery.dialog_width);
        self.gallery_section(
            "18 · 浮层 & 19 · 对话框",
            None,
            self.gallery_board().child(
                self.gallery_row()
                    .items_start()
                    .flex_wrap()
                    .gap(m.space.xl)
                    .child(menu)
                    .child(tooltip)
                    .child(self.gallery_calendar())
                    .child(dialog),
            ),
        )
        .child(
            self.gallery_spec(
                "键值列表",
                [self
                    .kv([
                        ("应用".into(), "Visual Studio Code".into()),
                        ("状态".into(), "活跃".into()),
                    ])
                    .into_any_element()],
            ),
        )
    }
}
