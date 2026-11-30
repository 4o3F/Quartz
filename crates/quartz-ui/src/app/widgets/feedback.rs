//! Chips, notices and data states from `docs/design/redesign/src/quartz/{ui.tsx,components.css}`.

use gpui_kit::{
    Div, ElementId, HighlightStyle, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, PathBuilder, Pixels, Styled, StyledText, assets::IconName, canvas, div,
    point, prelude::FluentBuilder as _, px, relative,
};

use super::Button;
use gpui_kit::base::Button as NativeButton;

use super::{
    ContrastMode, ControlState, Density, InfoBarColors, InfoBarStyle, Ramp, RampExt as _,
    SkeletonTone, Widgets,
};
use crate::model::CategoryColor;

/// `Chip` tones shown in `docs/components.tsx`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ChipTone {
    #[default]
    Neutral,
    Accent,
    Solid,
    Success,
    Caution,
    Critical,
    Outline,
    Muted,
}

/// Text and severity of `InfoBar`; action and dismiss elements carry their own listeners.
#[derive(Debug, Clone, Copy)]
pub(crate) struct InfoBarOptions<'a> {
    pub(crate) style: InfoBarStyle,
    pub(crate) title: Option<&'a str>,
    pub(crate) body: &'a str,
    pub(crate) code: Option<&'a str>,
    pub(crate) page: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct EmptyOptions<'a> {
    pub(crate) title: &'a str,
    pub(crate) description: Option<&'a str>,
    pub(crate) compact: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ProgressWeight {
    Standard,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "The thick variant is specified in ui.tsx and awaits page integration."
        )
    )]
    Thick,
}
#[derive(Debug, Clone, Copy)]
pub(crate) enum RingSize {
    Small,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "The large ring is specified in ui.tsx and awaits page integration."
        )
    )]
    Large,
}
#[derive(Debug, Clone, Copy)]
pub(crate) enum RingTone {
    Accent,
    Muted,
    OnAccent,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StatOptions<'a> {
    pub(crate) label: &'a str,
    pub(crate) clickable: bool,
    pub(crate) state: ControlState,
}

impl Widgets<'_> {
    pub(crate) fn info_bar_colors(&self, style: InfoBarStyle) -> InfoBarColors {
        let p = self.palette;
        let (background, icon) = match style {
            InfoBarStyle::Info => (p.fill_card_secondary, p.accent_fill),
            InfoBarStyle::Neutral => (p.fill_card_secondary, p.status_neutral),
            InfoBarStyle::Success => (p.status_success_bg, p.status_success),
            InfoBarStyle::Caution => (p.status_caution_bg, p.status_caution),
            InfoBarStyle::Critical => (p.status_critical_bg, p.status_critical),
        };
        InfoBarColors {
            background: if p.contrast == ContrastMode::High {
                p.bg_base
            } else {
                background
            },
            border: p.stroke_card,
            foreground: p.text_primary,
            secondary: p.text_secondary,
            icon: if p.contrast == ContrastMode::High {
                p.text_primary
            } else {
                icon
            },
        }
    }

    /// Static `Skel`, including the outlined high contrast treatment.
    pub(crate) fn skeleton_block(&self, _tone: SkeletonTone) -> Div {
        div()
            .flex_shrink_0()
            .rounded(self.metrics.radius.control)
            .bg(self.palette.stroke_control)
            .when(self.palette.contrast == ContrastMode::High, |body| {
                body.bg(self.palette.bg_base)
                    .border(self.metrics.layout.divider)
                    .border_dashed()
                    .border_color(self.palette.text_disabled)
            })
    }

    pub(crate) fn skeleton(&self, width: Pixels, height: Pixels) -> Div {
        self.skeleton_block(SkeletonTone::Strong).w(width).h(height)
    }

    /// `Chip` has a caption face, 20 px minimum height and six pixels of side padding.
    pub(crate) fn chip(&self, tone: ChipTone, label: impl Into<gpui_kit::SharedString>) -> Div {
        let p = self.palette;
        let label = label.into();
        let (background, foreground, border) = match tone {
            ChipTone::Neutral => (p.fill_subtle_hover, p.text_secondary, p.stroke_control),
            ChipTone::Accent => (p.accent_fill_subtle, p.accent_text, p.transparent),
            ChipTone::Solid => (p.accent_fill, p.text_on_accent, p.transparent),
            ChipTone::Success => (p.status_success_bg, p.status_success, p.transparent),
            ChipTone::Caution => (p.status_caution_bg, p.status_caution, p.transparent),
            ChipTone::Critical => (p.status_critical_bg, p.status_critical, p.transparent),
            ChipTone::Outline => (p.transparent, p.text_secondary, p.stroke_control),
            ChipTone::Muted => (p.transparent, p.text_tertiary, p.stroke_control_strong),
        };
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(self.metrics.space.xs)
            .min_h(self.metrics.components.chip_height * self.text_scale.for_gpui())
            .px(self.metrics.components.chip_padding)
            .rounded(self.metrics.radius.control)
            .border(self.metrics.layout.divider)
            .border_color(if p.contrast == ContrastMode::High {
                p.text_primary
            } else {
                border
            })
            .when(tone == ChipTone::Muted, |body| body.border_dashed())
            .bg(background)
            .text_color(foreground)
            .ramp(self, Ramp::Caption)
            .whitespace_nowrap()
            .when(!label.is_empty(), |body| body.child(label))
    }

    /// `CatChip` preserves the existing high contrast category pattern.
    pub(crate) fn category_chip(
        &self,
        category: CategoryColor,
        label: impl Into<gpui_kit::SharedString>,
    ) -> Div {
        self.chip(ChipTone::Neutral, "").children([
            self.category_mark(
                div()
                    .size(self.metrics.space.s)
                    .rounded(self.metrics.radius.narrow)
                    .flex_shrink_0(),
                category,
            )
            .into_any_element(),
            div()
                .text_color(self.palette.text_primary)
                .child(label.into())
                .into_any_element(),
        ])
    }

    /// `InfoBar` uses one wrapping body row with optional title, actions and dismiss control.
    /// InfoBar chrome around structured content such as stacked validation diagnostics.
    pub(crate) fn info_bar_custom(
        &self,
        style: InfoBarStyle,
        content: impl gpui_kit::IntoElement,
    ) -> Div {
        let colors = self.info_bar_colors(style);
        div()
            .flex()
            .items_start()
            .gap(self.metrics.space.m)
            .p(self.metrics.space.l)
            .min_w(px(0.))
            .w_full()
            .rounded(self.metrics.radius.control)
            .border(self.metrics.layout.divider)
            .border_color(colors.border)
            .bg(colors.background)
            .text_color(colors.foreground)
            .child(
                div()
                    .pt(self.metrics.space.xxs)
                    .flex_shrink_0()
                    .child(self.variant_icon(
                        IconName::CircleAlert,
                        Density::Standard,
                        colors.icon,
                        super::IconVariant::Selected,
                    )),
            )
            .child(div().flex_1().min_w(px(0.)).child(content))
    }

    pub(crate) fn info_bar(
        &self,
        options: InfoBarOptions<'_>,
        actions: Option<gpui_kit::AnyElement>,
        dismiss: Option<Button>,
    ) -> Div {
        self.info_bar_with_icon(options, None, actions, dismiss)
    }

    /// InfoBar with the page-specific status glyph from the design.
    pub(crate) fn info_bar_with_icon(
        &self,
        options: InfoBarOptions<'_>,
        custom_icon: Option<gpui_kit::AnyElement>,
        actions: Option<gpui_kit::AnyElement>,
        dismiss: Option<Button>,
    ) -> Div {
        let m = self.metrics;
        let colors = self.info_bar_colors(options.style);
        let icon = match options.style {
            InfoBarStyle::Info | InfoBarStyle::Neutral => IconName::Info,
            InfoBarStyle::Success => IconName::CircleCheck,
            InfoBarStyle::Caution => IconName::TriangleAlert,
            InfoBarStyle::Critical => IconName::CircleAlert,
        };
        div()
            .flex()
            .items_start()
            .gap(m.space.m)
            .min_h(m.components.empty_icon)
            .pl(m.space.l)
            .pr(m.space.s)
            .py(m.space.s)
            .rounded(if options.page {
                m.radius.card
            } else {
                m.radius.control
            })
            .border(m.layout.divider)
            .border_color(colors.border)
            .bg(colors.background)
            .text_color(colors.foreground)
            .ramp(self, Ramp::Body)
            .child(
                div()
                    .mt(m.space.s)
                    .flex_shrink_0()
                    .child(custom_icon.unwrap_or_else(|| {
                        self.variant_icon(
                            icon,
                            Density::Standard,
                            colors.icon,
                            super::IconVariant::Selected,
                        )
                        .into_any_element()
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(m.space.m)
                    .gap_y(m.space.xs)
                    .py(m.components.chip_padding)
                    .child(
                        div()
                            .flex_grow(1.)
                            .flex_basis(m.layout.nav_width + m.space.xl)
                            .min_w(px(0.))
                            .flex()
                            .flex_wrap()
                            .items_baseline()
                            .gap_x(m.space.xs)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .whitespace_normal()
                                    .child(self.info_bar_paragraph(options)),
                            )
                            .when_some(options.code, |body, code| {
                                body.child(
                                    div()
                                        .ramp(self, Ramp::Caption)
                                        .font(self.mono_font())
                                        .text_color(colors.secondary)
                                        .child(code.to_owned()),
                                )
                            }),
                    )
                    .children(actions),
            )
            .when_some(dismiss, |body, dismiss| body.child(dismiss))
    }

    fn info_bar_paragraph(&self, options: InfoBarOptions<'_>) -> StyledText {
        let Some(title) = options.title.filter(|title| !title.is_empty()) else {
            return StyledText::new(options.body.to_owned());
        };
        let text = if options.body.is_empty() {
            title.to_owned()
        } else {
            format!("{title}   {}", options.body)
        };
        StyledText::new(text).with_highlights([(
            0..title.len(),
            HighlightStyle {
                font_weight: Some(self.step(Ramp::BodyStrong).weight),
                ..Default::default()
            },
        )])
    }

    pub(crate) fn empty(
        &self,
        options: EmptyOptions<'_>,
        icon: impl gpui_kit::IntoElement,
        actions: Option<gpui_kit::AnyElement>,
    ) -> Div {
        let m = self.metrics;
        div()
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .gap(m.space.s)
            .py(if options.compact {
                m.space.xxl
            } else {
                m.space.xxxl
            })
            .px(if options.compact {
                m.space.l
            } else {
                m.space.xxl
            })
            .child(
                div()
                    .size(m.components.empty_icon)
                    .rounded_full()
                    .mb(m.space.xs)
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(self.palette.fill_card_secondary)
                    .border(m.layout.divider)
                    .border_color(self.palette.stroke_divider)
                    .text_color(self.palette.text_secondary)
                    .child(icon),
            )
            .child(
                div()
                    .ramp(self, Ramp::BodyStrong)
                    .child(options.title.to_owned()),
            )
            .when_some(options.description, |body, text| {
                body.child(
                    div()
                        .max_w(m.components.empty_description_width)
                        .text_color(self.palette.text_secondary)
                        .child(text.to_owned()),
                )
            })
            .when_some(actions, |body, action| {
                body.child(
                    div()
                        .mt(m.space.s)
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap(m.space.s)
                        .child(action),
                )
            })
    }

    /// `Progress` values are percentages; invalid and out-of-range values keep the track geometry.
    pub(crate) fn progress(&self, value: f32, weight: ProgressWeight) -> Div {
        let m = self.metrics;
        let fraction = if value.is_finite() {
            (value / 100.).clamp(0., 1.)
        } else {
            0.
        };
        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .h(match weight {
                ProgressWeight::Standard => m.components.progress_height,
                ProgressWeight::Thick => m.components.progress_thick_height,
            })
            .rounded(m.radius.narrow)
            .overflow_hidden()
            .bg(self.palette.stroke_control_strong)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(relative(fraction))
                    .rounded(m.radius.narrow)
                    .bg(self.palette.accent_fill),
            )
    }

    /// `Ring` is the static 270 degree arc specified by `components.css`.
    pub(crate) fn ring(
        &self,
        size: RingSize,
        tone: RingTone,
    ) -> impl gpui_kit::IntoElement + use<> {
        let diameter = match size {
            RingSize::Small => self.metrics.space.l,
            RingSize::Large => self.metrics.space.xxxl,
        };
        let stroke = match size {
            RingSize::Small => self.metrics.space.xxs,
            RingSize::Large => self.metrics.layout.indicator_width,
        };
        let color: Hsla = match tone {
            RingTone::Accent => self.palette.accent_fill,
            RingTone::Muted => self.palette.text_disabled,
            RingTone::OnAccent => self.palette.text_on_accent,
        };
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let radius = (diameter - stroke) / 2.;
                let center = bounds.center();
                let mut path = PathBuilder::stroke(stroke);
                for index in 0..=64_u16 {
                    let angle = std::f32::consts::FRAC_PI_2
                        + f32::from(index) / 64. * std::f32::consts::PI * 1.5;
                    let position = center + point(radius * angle.cos(), radius * angle.sin());
                    if index == 0 {
                        path.move_to(position);
                    } else {
                        path.line_to(position);
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            },
        )
        .size(diameter)
        .flex_shrink_0()
    }

    pub(crate) fn stat(
        &self,
        id: impl Into<ElementId>,
        options: StatOptions<'_>,
        parts: impl IntoIterator<Item = (String, String)>,
    ) -> Button {
        let m = self.metrics;
        let body = NativeButton::new(id)
            .role(if options.clickable {
                gpui_kit::Role::Button
            } else {
                gpui_kit::Role::Group
            })
            .focusable(options.clickable)
            .tab_stop(options.clickable)
            .flex()
            .flex_col()
            .items_start()
            .justify_start()
            .text_left()
            .gap(m.space.xxs)
            .py(m.space.xs)
            .pr(m.space.l)
            .when(options.clickable, |body| {
                body.rounded(m.radius.control)
                    .hover(self.subtle_hover())
                    .pl(m.space.s)
                    .ml(-m.space.s)
                    .when(options.state == ControlState::Hover, |body| {
                        body.bg(self.palette.fill_subtle_hover)
                    })
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(m.space.xs)
                    .ramp(self, Ramp::Body)
                    .text_color(if options.clickable {
                        self.palette.accent_text
                    } else {
                        self.palette.text_secondary
                    })
                    .child(options.label.to_owned())
                    .when(options.clickable, |body| {
                        body.child(self.icon(
                            IconName::ChevronRight,
                            Density::Compact,
                            self.palette.accent_text,
                        ))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .flex_wrap()
                    .gap(m.space.xxs)
                    .children(parts.into_iter().map(|(value, unit)| {
                        div()
                            .flex()
                            .items_baseline()
                            .gap(m.space.xxs)
                            .child(div().ramp(self, Ramp::Title).tabular_figures().child(value))
                            .when(!unit.is_empty(), |body| {
                                body.child(
                                    div()
                                        .ramp(self, Ramp::BodyLarge)
                                        .mr(m.space.xs)
                                        .text_color(self.palette.text_secondary)
                                        .child(unit),
                                )
                            })
                    })),
            );
        if options.clickable {
            self.control(body, options.state)
        } else {
            super::control::Control::plain(body)
        }
    }
}
