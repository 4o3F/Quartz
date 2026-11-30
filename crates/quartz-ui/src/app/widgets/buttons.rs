//! `Btn`, `IconBtn` and forced gallery states from `docs/design/redesign/src/quartz/ui.tsx`.

use gpui_kit::{
    Div, ElementId, Hsla, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled, assets::IconName, component::Icon, div,
    prelude::FluentBuilder as _, px,
};

use super::Button;
use gpui_kit::base::Button as NativeButton;

use super::{ButtonContent, Density, Palette, Ramp, RampExt as _, Widgets};

/// Static counterparts of the web gallery's `is-*` classes; live pointer states remain available.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ControlState {
    #[default]
    Rest,
    Hover,
    Pressed,
    Focus,
    Disabled,
}

/// Only the button kinds present in `ui.tsx`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonStyle {
    #[default]
    Standard,
    Accent,
    Subtle,
    Danger,
    Link,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ButtonColors {
    pub(super) rest: Hsla,
    pub(super) hover: Hsla,
    pub(super) pressed: Hsla,
    pub(super) foreground: Hsla,
    pub(super) border: Hsla,
}

impl ButtonStyle {
    pub(super) fn colors(self, p: &Palette, state: ControlState) -> ButtonColors {
        let mut colors = match self {
            Self::Standard => ButtonColors {
                rest: p.fill_control,
                hover: p.fill_control_hover,
                pressed: p.fill_control_pressed,
                foreground: p.text_primary,
                border: p.stroke_control,
            },
            Self::Accent => ButtonColors {
                rest: p.accent_fill,
                hover: p.accent_fill_hover,
                pressed: p.accent_fill_pressed,
                foreground: p.text_on_accent,
                border: p.transparent,
            },
            Self::Subtle | Self::Link => ButtonColors {
                rest: p.transparent,
                hover: p.fill_subtle_hover,
                pressed: if self == Self::Link {
                    p.fill_control_pressed
                } else {
                    p.fill_subtle_pressed
                },
                foreground: if self == Self::Link {
                    p.accent_text
                } else {
                    p.text_primary
                },
                border: p.transparent,
            },
            Self::Danger => ButtonColors {
                rest: p.status_critical,
                hover: p.status_critical,
                pressed: p.status_critical,
                foreground: p.text_on_critical,
                border: p.transparent,
            },
        };
        if state == ControlState::Disabled {
            colors.rest = match self {
                Self::Accent => p.accent_fill_disabled,
                Self::Subtle => p.transparent,
                _ => p.fill_control_disabled,
            };
            if matches!(self, Self::Danger | Self::Link) {
                colors.border = p.stroke_control;
            }
            colors.hover = colors.rest;
            colors.pressed = colors.rest;
            colors.foreground = if self == Self::Accent {
                p.text_on_accent
            } else {
                p.text_disabled
            };
        }
        colors
    }
}

impl Widgets<'_> {
    /// GPUI paints one border color per quad; a separate bottom edge reproduces CSS controls.
    pub(super) fn bottom_rule(&self, color: Hsla, thickness: gpui_kit::Pixels) -> Div {
        let d = self.metrics.layout.divider;
        let radius = self.metrics.radius.control;
        div()
            .absolute()
            .top(-d)
            .bottom(-d)
            .left(-d)
            .right(-d)
            .text_color(color)
            .child(
                gpui_kit::canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let mut quad = gpui_kit::outline(
                            bounds,
                            window.text_style().color,
                            Default::default(),
                        )
                        .corner_radii(radius);
                        quad.border_widths = gpui_kit::Edges {
                            bottom: thickness,
                            ..Default::default()
                        };
                        window.paint_quad(quad);
                    },
                )
                .size_full(),
            )
    }

    /// Standard `Btn`; callers attach the action with `on_click`.
    pub(crate) fn button(
        &self,
        id: impl Into<ElementId>,
        density: Density,
        content: ButtonContent,
    ) -> Button {
        self.button_in_state(
            id,
            density,
            content,
            ButtonStyle::Standard,
            ControlState::Rest,
        )
    }

    pub(crate) fn disabled_button(
        &self,
        id: impl Into<ElementId>,
        density: Density,
        content: ButtonContent,
    ) -> Button {
        self.button_in_state(
            id,
            density,
            content,
            ButtonStyle::Standard,
            ControlState::Disabled,
        )
    }

    pub(crate) fn accent_button(
        &self,
        id: impl Into<ElementId>,
        density: Density,
        content: ButtonContent,
    ) -> Button {
        self.button_in_state(
            id,
            density,
            content,
            ButtonStyle::Accent,
            ControlState::Rest,
        )
    }

    /// Subtle action without a filled control background.
    pub(crate) fn subtle_button(
        &self,
        id: impl Into<ElementId>,
        density: Density,
        content: ButtonContent,
    ) -> Button {
        self.button_in_state(
            id,
            density,
            content,
            ButtonStyle::Subtle,
            ControlState::Rest,
        )
    }

    /// `IconBtn` defaults to subtle, with a square hit area matching its density.
    pub(crate) fn icon_button(
        &self,
        id: impl Into<ElementId>,
        density: Density,
        icon: IconName,
        title: impl Into<gpui_kit::SharedString>,
        state: ControlState,
    ) -> Button {
        self.button_in_state(
            id,
            density,
            ButtonContent::Icon(icon),
            ButtonStyle::Subtle,
            state,
        )
        .accessibility_label(title)
    }

    /// `Btn` with the forced state used in `docs/components.tsx`.
    pub(crate) fn button_in_state(
        &self,
        id: impl Into<ElementId>,
        density: Density,
        content: ButtonContent,
        appearance: ButtonStyle,
        state: ControlState,
    ) -> Button {
        let p = self.palette;
        let m = self.metrics;
        let colors = appearance.colors(p, state);
        let foreground = if state == ControlState::Pressed
            && !matches!(appearance, ButtonStyle::Accent | ButtonStyle::Danger)
        {
            p.text_secondary
        } else {
            colors.foreground
        };
        let parts = content.into_parts();
        let compact = density == Density::Compact;
        let height = m.density(density).control_height;
        let padding = if compact { m.space.s } else { m.space.m } - m.layout.divider;
        let background = match state {
            ControlState::Hover => colors.hover,
            ControlState::Pressed => colors.pressed,
            _ => colors.rest,
        };
        let active_foreground = if matches!(appearance, ButtonStyle::Accent | ButtonStyle::Danger) {
            colors.foreground
        } else {
            p.text_secondary
        };
        let body = NativeButton::new(id)
            .disabled(state == ControlState::Disabled)
            .group("quartz-button")
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .gap(if compact { m.space.xs } else { m.space.s })
            .min_h(height)
            .px(padding)
            .py(((height - m.ramp(Ramp::Body).line_height) / 2. - m.layout.divider).max(px(0.)))
            .when(parts.label.is_none(), |body| {
                body.w(height).min_w(height).p_0()
            })
            .when(appearance == ButtonStyle::Link, |body| body.px(m.space.xs))
            .bg(background)
            .border(m.layout.divider)
            .border_color(
                if p.contrast == super::ContrastMode::High
                    && (appearance == ButtonStyle::Accent
                        || (appearance == ButtonStyle::Danger && state != ControlState::Disabled))
                {
                    background
                } else {
                    colors.border
                },
            )
            .when(
                appearance == ButtonStyle::Standard
                    && state != ControlState::Disabled
                    && state != ControlState::Pressed,
                |body| {
                    body.child(
                        self.bottom_rule(p.stroke_control_strong, m.layout.divider)
                            .id("button-bottom-rule")
                            .group_active("quartz-button", move |style| {
                                style.text_color(p.stroke_control)
                            }),
                    )
                },
            )
            .rounded(m.radius.control)
            .ramp(self, Ramp::Body)
            .text_color(foreground)
            .when(
                appearance == ButtonStyle::Accent
                    && !matches!(state, ControlState::Disabled | ControlState::Pressed),
                |body| {
                    body.child(
                        self.outside_shadow(&m.shadow.button, m.radius.control)
                            .id("button-shadow")
                            .group_active("quartz-button", |style| style.opacity(0.)),
                    )
                },
            )
            .when(state != ControlState::Disabled, |body| {
                body.hover(move |style| {
                    let style = style.bg(colors.hover);
                    if appearance == ButtonStyle::Danger {
                        style.opacity(0.9)
                    } else {
                        style
                    }
                })
                .active(move |style| {
                    let style = style.bg(colors.pressed).text_color(active_foreground);
                    match appearance {
                        ButtonStyle::Accent => style.shadow(Vec::new()),
                        ButtonStyle::Danger => style.opacity(0.8),
                        _ => style,
                    }
                })
            })
            .when(
                appearance == ButtonStyle::Danger && state == ControlState::Hover,
                |body| body.opacity(0.9),
            )
            .when(
                appearance == ButtonStyle::Danger && state == ControlState::Pressed,
                |body| body.opacity(0.8),
            )
            .when_some(parts.icon, |body, name| {
                body.child(
                    Icon::default()
                        .path(super::AppAssets::icon_path(
                            name,
                            density,
                            super::IconVariant::Regular,
                        ))
                        .size(m.density(density).icon_size)
                        .flex_shrink_0(),
                )
            })
            .when_some(parts.design_icon, |body, icon| {
                body.child(self.design_icon(icon, density, foreground))
            })
            .when_some(
                parts.label.filter(|label| !label.is_empty()),
                |body, label| body.child(div().min_w(px(0.)).truncate().child(label)),
            );
        self.control(body, state)
    }

    /// Loading `Btn` keeps a static ring in the icon slot and uses the disabled colors.
    pub(crate) fn loading_button(
        &self,
        id: impl Into<ElementId>,
        density: Density,
        label: impl Into<gpui_kit::SharedString>,
        style: ButtonStyle,
    ) -> Button {
        self.button_in_state(
            id,
            density,
            ButtonContent::Label(String::new()),
            style,
            ControlState::Disabled,
        )
        .children([
            self.ring(
                super::RingSize::Small,
                if style == ButtonStyle::Accent {
                    super::RingTone::OnAccent
                } else {
                    super::RingTone::Muted
                },
            )
            .into_any_element(),
            div().child(label.into()).into_any_element(),
        ])
    }
}

use gpui_kit::IntoElement as _;
