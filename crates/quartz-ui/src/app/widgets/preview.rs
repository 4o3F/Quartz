//! Gallery layouts and fixture-only component adapters.
use super::*;
use gpui_kit::base::Button as NativeButton;
use gpui_kit::{ElementId, prelude::FluentBuilder as _};
mod gallery;
mod templates;
#[derive(Debug, Clone, Copy)]
pub(crate) struct StatOptions<'a> {
    pub(crate) label: &'a str,
    pub(crate) clickable: bool,
    pub(crate) state: ControlState,
}

impl Widgets<'_> {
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
    pub(crate) fn menu_separator(&self) -> Div {
        div()
            .h(self.metrics.layout.divider)
            .my(self.metrics.space.xs)
            .mx(-self.metrics.space.xs)
            .bg(self.palette.stroke_divider)
    }
    pub(crate) fn kv(&self, rows: impl IntoIterator<Item = (String, String)>) -> Div {
        let m = self.metrics;
        div()
            .flex()
            .flex_col()
            .gap(m.space.xs)
            .children(rows.into_iter().map(|(key, value)| {
                div()
                    .flex()
                    .items_baseline()
                    .flex_wrap()
                    .gap(m.space.m)
                    .child(
                        div()
                            .flex_shrink_0()
                            .min_w(m.components.kv_key_width)
                            .text_color(self.palette.text_secondary)
                            .child(key),
                    )
                    .child(
                        div()
                            .flex_grow(1.)
                            .flex_basis(m.components.kv_value_width)
                            .min_w(px(0.))
                            .child(value),
                    )
            }))
    }
}
