//! `Seg` and `Tabs` from `docs/design/redesign/src/quartz/{ui.tsx,components.css}`.

use super::ControlDiv;
use gpui_kit::base::Button as NativeButton;

use super::{ChipTone, ContrastMode, ControlState, Density, Ramp, RampExt as _, Segment, Widgets};
use gpui_kit::{
    App, ClickEvent, Div, InteractiveElement as _, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
    relative,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct SegmentOptions {
    pub(crate) density: Density,
    pub(crate) state: ControlState,
    pub(crate) hover_index: Option<usize>,
    pub(crate) icons: &'static [super::DesignIcon],
}
impl Default for SegmentOptions {
    fn default() -> Self {
        Self {
            density: Density::Standard,
            state: ControlState::Rest,
            hover_index: None,
            icons: &[],
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Tab {
    pub(crate) id: &'static str,
    pub(crate) label: String,
    pub(crate) count: Option<u32>,
}

impl Widgets<'_> {
    /// `Seg` with the same callback factory as the existing shared widget.
    pub(crate) fn segmented<V, L>(
        &self,
        id: &'static str,
        items: impl IntoIterator<Item = Segment<V>>,
        selected: V,
        make: impl Fn(V) -> L,
    ) -> ControlDiv
    where
        V: Copy + PartialEq + 'static,
        L: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    {
        self.segmented_in_state(id, items, selected, SegmentOptions::default(), make)
    }

    pub(crate) fn segmented_in_state<V, L>(
        &self,
        id: &'static str,
        items: impl IntoIterator<Item = Segment<V>>,
        selected: V,
        options: SegmentOptions,
        make: impl Fn(V) -> L,
    ) -> ControlDiv
    where
        V: Copy + PartialEq + 'static,
        L: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    {
        let p = self.palette;
        let m = self.metrics;
        let height = m.density(options.density).control_height - m.space.xs;
        let control = div()
            .id(id)
            .min_w(px(0.))
            .max_w_full()
            .flex()
            .items_center()
            .gap(m.layout.divider)
            .p(m.layout.divider)
            .bg(p.fill_card_secondary)
            .border(m.layout.divider)
            .border_color(p.stroke_control)
            .rounded(m.radius.control);
        let control = self.control(control, options.state);
        control.children(items.into_iter().enumerate().map(|(index, item)| {
            let selected = item.value == selected;
            let high = p.contrast == ContrastMode::High && selected;
            let state = if options.state == ControlState::Disabled {
                ControlState::Disabled
            } else {
                ControlState::Rest
            };
            let body = NativeButton::new(item.id)
                .role(gpui_kit::Role::RadioButton)
                .aria_toggled(if selected {
                    gpui_kit::Toggled::True
                } else {
                    gpui_kit::Toggled::False
                })
                .disabled(state == ControlState::Disabled)
                .relative()
                .flex()
                .items_center()
                .gap(m.space.xs)
                .min_h(height.max(self.line_height(Ramp::Body)))
                .px(if options.density == Density::Compact {
                    m.space.s
                } else {
                    m.space.m
                })
                .rounded(m.radius.control - m.layout.divider)
                .ramp(self, Ramp::Body)
                .text_color(if state == ControlState::Disabled {
                    p.text_disabled
                } else if high {
                    p.text_on_accent
                } else if selected {
                    p.text_primary
                } else {
                    p.text_secondary
                })
                .when(!selected && state != ControlState::Disabled, |body| {
                    body.hover(move |style| {
                        style.bg(p.fill_subtle_hover).text_color(p.text_primary)
                    })
                })
                .when(
                    options.hover_index == Some(index) && state != ControlState::Disabled,
                    |body| body.bg(p.fill_subtle_hover).text_color(p.text_primary),
                )
                .when(selected, |body| {
                    body.bg(if high { p.accent_fill } else { p.fill_control })
                        .child(self.outside_outline(
                            p.stroke_control,
                            m.layout.divider,
                            m.radius.control - m.layout.divider,
                        ))
                        .child(
                            div()
                                .absolute()
                                .bottom(m.layout.divider)
                                .left(relative(0.5))
                                .ml(-m.components.segment_indicator_width / 2.)
                                .w(m.components.segment_indicator_width)
                                .h(m.components.segment_indicator_height)
                                .rounded(m.layout.divider)
                                .bg(p.accent_fill),
                        )
                })
                .when(state != ControlState::Disabled, |body| {
                    body.on_click(make(item.value))
                })
                .when_some(options.icons.get(index), |body, icon| {
                    body.child(self.design_icon(
                        *icon,
                        options.density,
                        if state == ControlState::Disabled {
                            p.text_disabled
                        } else if high {
                            p.text_on_accent
                        } else if selected {
                            p.text_primary
                        } else {
                            p.text_secondary
                        },
                    ))
                })
                .child(item.label);
            self.control(body, state)
        }))
    }

    /// `Tabs` underline is 16 × 3 px, centered under the selected label.
    pub(crate) fn tabs<L>(
        &self,
        id: &'static str,
        items: impl IntoIterator<Item = Tab>,
        selected: usize,
        make: impl Fn(usize) -> L,
    ) -> Stateful<Div>
    where
        L: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    {
        let m = self.metrics;
        let p = self.palette;
        div()
            .id(id)
            .role(gpui_kit::Role::TabList)
            .flex()
            .flex_wrap()
            .gap(m.space.xs)
            .ml(-m.space.m)
            .children(items.into_iter().enumerate().map(|(index, item)| {
                let body = NativeButton::new(item.id)
                    .role(gpui_kit::Role::Tab)
                    .aria_selected(index == selected)
                    .relative()
                    .flex()
                    .items_center()
                    .gap(m.space.s)
                    .min_h(m.density(Density::Standard).row_height)
                    .py(m.space.s)
                    .px(m.space.m)
                    .rounded(m.radius.control)
                    .ramp(self, Ramp::Body)
                    .text_color(if index == selected {
                        p.text_primary
                    } else {
                        p.text_secondary
                    })
                    .hover(move |style| style.bg(p.fill_subtle_hover).text_color(p.text_primary))
                    .on_click(make(index))
                    .child(item.label)
                    .when_some(item.count.filter(|count| *count != 0), |body, count| {
                        body.child(self.chip(ChipTone::Caution, count.to_string()))
                    })
                    .when(index == selected, |body| {
                        body.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left(relative(0.5))
                                .ml(-m.layout.indicator_height / 2.)
                                .w(m.layout.indicator_height)
                                .h(m.layout.indicator_width)
                                .rounded(m.radius.narrow)
                                .bg(p.accent_fill),
                        )
                    });
                self.control(body, ControlState::Rest)
            }))
    }
}
