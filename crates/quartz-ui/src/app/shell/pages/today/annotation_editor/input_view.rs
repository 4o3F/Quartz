//! Presentation of annotation text inputs and read-only endpoints.
use crate::app::{
    metrics::{Density, Ramp},
    widgets::{RampExt as _, Widgets},
};
use gpui_kit::{
    AnyElement, IntoElement as _, ParentElement as _, Styled as _,
    component::input::{Input, InputState},
    div,
    prelude::FluentBuilder as _,
};

pub(super) fn render_readonly_endpoint(ui: &Widgets<'_>, text: &str) -> AnyElement {
    let space = &ui.metrics.space;
    let palette = ui.palette;
    div()
        .w_full()
        .min_h(ui.metrics.density(Density::Standard).control_height)
        .px(space.s)
        .py(space.xs)
        .rounded(ui.metrics.radius.control)
        .bg(palette.fill_card_secondary)
        .border_1()
        .border_color(palette.stroke_control)
        .flex()
        .items_center()
        .ramp(ui, Ramp::Body)
        .text_color(palette.text_secondary)
        .child(text.to_owned())
        .into_any_element()
}

pub(super) fn annotation_input_content(
    ui: &Widgets<'_>,
    input: Option<&gpui_kit::Entity<InputState>>,
    value: &str,
    busy: bool,
    mono: bool,
) -> AnyElement {
    match input {
        Some(state) => Input::new(state)
            .appearance(false)
            .bordered(false)
            .p_0()
            .h(ui.line_height(Ramp::Body))
            .ramp(ui, Ramp::Body)
            .disabled(busy)
            .when(mono, |input| input.font(ui.mono_font()))
            .into_any_element(),
        None => div()
            .flex_1()
            .ramp(ui, Ramp::Body)
            .when(mono, |input| input.font(ui.mono_font()))
            .child(value.to_owned())
            .into_any_element(),
    }
}
