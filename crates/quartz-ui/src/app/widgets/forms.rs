//! Form presentation from `docs/design/redesign/src/quartz/{ui.tsx,components.css}`.
//! Input content may be a GPUI editor entity; its owner retains editing and validation state.

use super::{Button, ControlDiv};
use gpui_kit::base::Button as NativeButton;

use super::{
    ButtonContent, ButtonStyle, ControlState, Density, Ramp, RampExt as _, RingSize, RingTone,
    Widgets,
};
use gpui_kit::{
    Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, assets::IconName, div, prelude::FluentBuilder as _,
    px,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct InputOptions {
    pub(crate) density: Density,
    pub(crate) state: ControlState,
    pub(crate) active: bool,
    pub(crate) invalid: bool,
    pub(crate) mono: bool,
}
impl Default for InputOptions {
    fn default() -> Self {
        Self {
            density: Density::Standard,
            state: ControlState::Rest,
            active: false,
            invalid: false,
            mono: false,
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ToggleOptions<'a> {
    pub(crate) on: bool,
    pub(crate) state: ControlState,
    pub(crate) label: Option<&'a str>,
    pub(crate) busy: bool,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ChoiceOptions<'a> {
    pub(crate) on: bool,
    pub(crate) state: ControlState,
    pub(crate) label: Option<&'a str>,
    pub(crate) description: Option<&'a str>,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct FieldOptions<'a> {
    pub(crate) label: Option<&'a str>,
    pub(crate) required: bool,
    pub(crate) help: Option<&'a str>,
    pub(crate) error: Option<&'a str>,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct SettingOptions<'a> {
    pub(crate) icon: Option<IconName>,
    pub(crate) title: &'a str,
    pub(crate) description: Option<&'a str>,
    pub(crate) mono_description: bool,
    pub(crate) error: Option<&'a str>,
    pub(crate) sub: bool,
}

impl Widgets<'_> {
    /// `Input` chrome; place an appearance-free GPUI input or fixture content inside it.
    pub(crate) fn input(
        &self,
        id: impl Into<ElementId>,
        options: InputOptions,
        content: impl IntoElement,
    ) -> ControlDiv {
        let m = self.metrics;
        let p = self.palette;
        let compact = options.density == Density::Compact;
        let padding_y = if compact {
            m.layout.divider
        } else {
            m.space.xs + m.layout.divider
        };
        let padding_x = if compact { m.space.s } else { m.space.m } - m.layout.divider;
        let disabled = options.state == ControlState::Disabled;
        let active = !disabled && options.active;
        let invalid = options.invalid && !disabled;
        let background = if disabled {
            p.fill_control_disabled
        } else if active {
            p.bg_flyout
        } else if options.state == ControlState::Hover {
            p.fill_control_hover
        } else {
            p.fill_control
        };
        let body = div()
            .id(id)
            .relative()
            .flex()
            .items_center()
            .min_w(px(0.))
            .gap(m.space.s)
            .min_h(m.density(options.density).control_height)
            .px(padding_x)
            .py(padding_y)
            .rounded(m.radius.control)
            .bg(background)
            .border(m.layout.divider)
            .border_color(p.stroke_control)
            .child(self.bottom_rule(
                if disabled {
                    p.stroke_control
                } else {
                    p.stroke_control_strong
                },
                m.layout.divider,
            ))
            .text_color(if disabled {
                p.text_disabled
            } else {
                p.text_primary
            })
            .ramp(self, Ramp::Body)
            .when(!disabled, |body| {
                body.hover(move |style| {
                    style.bg(if active {
                        p.bg_flyout
                    } else {
                        p.fill_control_hover
                    })
                })
            })
            .when(active || invalid, |body| {
                body.border_b(m.space.xxs)
                    .child(self.bottom_rule(
                        if invalid {
                            p.status_critical
                        } else {
                            p.accent_fill
                        },
                        m.space.xxs,
                    ))
                    .pb(if invalid && compact && !active {
                        m.space.xs
                    } else {
                        (padding_y - m.layout.divider).max(px(0.))
                    })
            })
            .when(options.mono, |body| body.font(self.mono_font()))
            .child(content);
        self.control(body, options.state)
    }

    #[cfg(feature = "preview")]
    pub(crate) fn input_value(&self, value: &str, placeholder: &str) -> Div {
        div()
            .flex_1()
            .min_w(px(0.))
            .truncate()
            .when(value.is_empty(), |body| {
                body.text_color(self.palette.text_tertiary)
            })
            .child(if value.is_empty() { placeholder } else { value }.to_owned())
    }

    /// `TextArea` shares the input border and accepts live multiline editor content.
    pub(crate) fn text_area(
        &self,
        id: impl Into<ElementId>,
        options: InputOptions,
        rows: Option<u16>,
        content: impl IntoElement,
        counter: Option<&str>,
    ) -> ControlDiv {
        self.input(id, options, div().flex_1().w_full().child(content))
            .flex_col()
            .items_start()
            .min_h(match rows {
                Some(rows) => {
                    self.line_height(Ramp::Body) * f32::from(rows)
                        + self.metrics.components.textarea_extra
                }
                None => self.line_height(Ramp::Body) * 3. + self.metrics.space.m,
            })
            .when_some(counter, |body, counter| {
                body.child(
                    div()
                        .self_end()
                        .ramp(self, Ramp::Caption)
                        .tabular_figures()
                        .text_color(self.palette.text_tertiary)
                        .child(counter.to_owned()),
                )
            })
    }

    /// `Select` trigger; attach the owner's popup action to this element.
    pub(crate) fn select(
        &self,
        id: impl Into<ElementId>,
        density: Density,
        value: &str,
        state: ControlState,
    ) -> Button {
        self.button_in_state(
            id,
            density,
            ButtonContent::Label(value.to_owned()),
            ButtonStyle::Standard,
            state,
        )
        .min_w(self.metrics.components.select_min_width)
        .justify_between()
        .child(
            gpui_kit::component::Icon::default()
                .path(super::AppAssets::icon_path(
                    IconName::ChevronDown,
                    Density::Compact,
                    super::IconVariant::Regular,
                ))
                .size(self.metrics.density(Density::Compact).icon_size),
        )
    }

    /// `Toggle`: a 40 × 20 track with a static busy ring and a 17 px pressed knob.
    pub(crate) fn toggle(&self, id: impl Into<ElementId>, options: ToggleOptions<'_>) -> Button {
        let m = self.metrics;
        let p = self.palette;
        let disabled = options.busy || options.state == ControlState::Disabled;
        let state = if disabled {
            ControlState::Disabled
        } else {
            options.state
        };
        let background = if disabled {
            if options.on {
                p.accent_fill_disabled
            } else {
                p.transparent
            }
        } else if options.on {
            if state == ControlState::Hover {
                p.accent_fill_hover
            } else {
                p.accent_fill
            }
        } else if state == ControlState::Hover {
            p.fill_control_hover
        } else {
            p.fill_control
        };
        let border = if disabled {
            if options.on {
                p.transparent
            } else {
                p.text_disabled
            }
        } else if options.on {
            p.accent_fill
        } else {
            p.text_secondary
        };
        let pressed_knob = m.components.toggle_pressed_knob;
        let knob = if disabled {
            p.text_disabled
        } else if options.on {
            p.text_on_accent
        } else {
            p.text_secondary
        };
        let body = NativeButton::new(id)
            .role(gpui_kit::Role::Switch)
            .aria_toggled(if options.on {
                gpui_kit::Toggled::True
            } else {
                gpui_kit::Toggled::False
            })
            .disabled(disabled)
            .group("quartz-toggle")
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(m.space.m)
            .ramp(self, Ramp::Body)
            .text_color(if disabled {
                p.text_disabled
            } else {
                p.text_primary
            })
            .when_some(options.label, |body, label| {
                body.child(
                    div()
                        .min_w(m.space.xxl)
                        .text_right()
                        .child(label.to_owned()),
                )
            })
            .when(options.busy, |body| {
                body.child(self.ring(RingSize::Small, RingTone::Muted))
            })
            .child(
                div()
                    .id("track")
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .w(m.components.toggle_width)
                    .h(m.components.toggle_height)
                    .rounded_full()
                    .border(m.layout.divider)
                    .border_color(border)
                    .bg(background)
                    .px(m.components.toggle_inset)
                    .when(options.on, |body| body.justify_end())
                    .when(!disabled, |body| {
                        body.group_hover("quartz-toggle", move |style| {
                            style.bg(if options.on {
                                p.accent_fill_hover
                            } else {
                                p.fill_control_hover
                            })
                        })
                    })
                    .child(
                        div()
                            .id("knob")
                            .h(m.components.toggle_knob)
                            .w(if state == ControlState::Pressed {
                                m.components.toggle_pressed_knob
                            } else {
                                m.components.toggle_knob
                            })
                            .rounded_full()
                            .bg(knob)
                            .when(!disabled, |body| {
                                body.group_active("quartz-toggle", move |style| {
                                    style.w(pressed_knob)
                                })
                            }),
                    ),
            );
        self.control(body, state)
    }

    pub(crate) fn check(&self, id: impl Into<ElementId>, options: ChoiceOptions<'_>) -> Button {
        self.choice(id, options, false)
    }

    pub(crate) fn radio(&self, id: impl Into<ElementId>, options: ChoiceOptions<'_>) -> Button {
        self.choice(id, options, true)
    }

    fn choice(&self, id: impl Into<ElementId>, options: ChoiceOptions<'_>, radio: bool) -> Button {
        let m = self.metrics;
        let p = self.palette;
        let disabled = options.state == ControlState::Disabled;
        let border = if radio && options.on {
            if disabled {
                p.accent_fill_disabled
            } else {
                p.accent_fill
            }
        } else if disabled {
            p.text_disabled
        } else if options.on {
            p.accent_fill
        } else {
            p.text_secondary
        };
        let background = if options.state == ControlState::Hover {
            p.fill_control_hover
        } else if radio && options.on {
            p.text_on_accent
        } else if options.on {
            p.accent_fill
        } else {
            p.fill_control
        };
        let mark = div()
            .id("mark")
            .size(m.components.choice_size)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .mt((self.line_height(Ramp::Body) - m.components.choice_size) / 2.)
            .rounded(if radio {
                m.components.choice_size / 2.
            } else {
                m.radius.control
            })
            .border(if radio && options.on {
                m.components.radio_border
            } else {
                m.layout.divider
            })
            .border_color(border)
            .bg(background)
            .when(!disabled, |body| {
                body.hover(move |style| style.bg(p.fill_control_hover))
            })
            .when(options.on && !radio, |body| {
                body.child(self.icon(IconName::Check, Density::Compact, p.text_on_accent))
            });
        let body = NativeButton::new(id)
            .role(if radio {
                gpui_kit::Role::RadioButton
            } else {
                gpui_kit::Role::CheckBox
            })
            .aria_toggled(if options.on {
                gpui_kit::Toggled::True
            } else {
                gpui_kit::Toggled::False
            })
            .disabled(disabled)
            .flex()
            .items_start()
            .min_w(px(0.))
            .max_w_full()
            .justify_start()
            .gap(m.space.s)
            .min_h(m.density(Density::Standard).control_height)
            .py(m.components.chip_padding)
            .ramp(self, Ramp::Body)
            .text_color(if disabled {
                p.text_disabled
            } else {
                p.text_primary
            })
            .child(mark)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .whitespace_normal()
                    .when_some(options.label, |body, label| body.child(label.to_owned()))
                    .when_some(options.description, |body, description| {
                        body.child(
                            div()
                                .ramp(self, Ramp::Caption)
                                .w_full()
                                .whitespace_normal()
                                .text_color(p.text_secondary)
                                .child(description.to_owned()),
                        )
                    }),
            );
        self.control(body, options.state)
    }

    pub(crate) fn kbd(&self, keys: &str) -> Div {
        let m = self.metrics;
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(m.space.xs)
            .children(keys.split('+').map(|key| {
                div()
                    .relative()
                    .min_h(m.components.chip_height * self.text_scale.for_gpui())
                    .px(m.components.chip_padding)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(m.radius.control)
                    .border(m.layout.divider)
                    .border_color(self.palette.stroke_control)
                    .child(self.bottom_rule(self.palette.stroke_control_strong, m.layout.divider))
                    .bg(self.palette.fill_control)
                    .ramp(self, Ramp::Caption)
                    .child(key.to_owned())
            }))
    }

    pub(crate) fn field(&self, options: FieldOptions<'_>, content: impl IntoElement) -> Div {
        let m = self.metrics;
        div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .gap(m.space.xs)
            .when_some(options.label, |body, label| {
                body.child(
                    div()
                        .flex()
                        .ramp(self, Ramp::Body)
                        .child(label.to_owned())
                        .when(options.required, |body| {
                            body.child(
                                div()
                                    .ml(m.space.xxs)
                                    .text_color(self.palette.text_secondary)
                                    .child("*"),
                            )
                        }),
                )
            })
            .child(content)
            .map(|body| {
                if let Some(error) = options.error {
                    body.child(self.field_error(error))
                } else if let Some(help) = options.help {
                    body.child(
                        div()
                            .ramp(self, Ramp::Caption)
                            .text_color(self.palette.text_secondary)
                            .child(help.to_owned()),
                    )
                } else {
                    body
                }
            })
    }

    fn field_error(&self, error: &str) -> Div {
        div()
            .flex()
            .items_start()
            .gap(self.metrics.space.xs)
            .ramp(self, Ramp::Caption)
            .text_color(self.palette.status_critical)
            .child(self.icon(
                IconName::CircleAlert,
                Density::Compact,
                self.palette.status_critical,
            ))
            .child(error.to_owned())
    }

    pub(crate) fn setting(&self, options: SettingOptions<'_>, control: impl IntoElement) -> Div {
        self.setting_with_title(options, options.title.to_owned(), control)
    }

    pub(crate) fn setting_with_title(
        &self,
        options: SettingOptions<'_>,
        title: impl IntoElement,
        control: impl IntoElement,
    ) -> Div {
        let m = self.metrics;
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_x(m.space.l)
            .gap_y(m.space.s)
            .min_h(if options.sub {
                m.components.setting_sub_height
            } else {
                m.components.setting_height
            })
            .py(m.space.m)
            .px(m.rhythm.card_padding)
            .when(options.sub, |body| {
                body.pl(m.rhythm.card_padding + m.density(Density::Standard).icon_size + m.space.l)
                    .bg(self.palette.fill_card_secondary)
            })
            .when_some(options.icon, |body, icon| {
                body.child(self.icon(icon, Density::Standard, self.palette.text_primary))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_grow(1.)
                    .flex_basis(m.components.setting_text_width)
                    .min_w(px(0.))
                    .child(title)
                    .when_some(options.description, |body, text| {
                        body.child(
                            div()
                                .ramp(self, Ramp::Caption)
                                .when(options.mono_description, |text| text.font(self.mono_font()))
                                .text_color(self.palette.text_secondary)
                                .child(text.to_owned()),
                        )
                    })
                    .when_some(options.error, |body, error| {
                        body.child(self.field_error(error).mt(m.space.xxs))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(m.space.s)
                    .ml_auto()
                    .child(control),
            )
    }
}
