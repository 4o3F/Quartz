//! Cards, headers, menus and dialog surfaces from `docs/design/redesign/src/quartz/ui.tsx`.

use super::{Button, ControlDiv};
use gpui_kit::base::Button as NativeButton;

use super::{ControlState, Density, Ramp, RampExt as _, Widgets};
use gpui_kit::{
    AnyElement, BoxShadow, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled, assets::IconName, div,
    point, prelude::FluentBuilder as _, px,
};

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct CardOptions<'a> {
    pub(crate) title: Option<&'a str>,
    pub(crate) description: Option<&'a str>,
    pub(crate) list: bool,
    pub(crate) clickable: bool,
    pub(crate) selected: bool,
    pub(crate) state: ControlState,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct HeaderOptions<'a> {
    pub(crate) title: &'a str,
    pub(crate) description: Option<&'a str>,
    pub(crate) meta: Option<&'a str>,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct MenuItem<'a> {
    pub(crate) label: &'a str,
    pub(crate) icon: Option<IconName>,
    pub(crate) check: Option<bool>,
    pub(crate) hint: Option<&'a str>,
    pub(crate) sub: bool,
    pub(crate) state: ControlState,
}

impl Widgets<'_> {
    /// Full `Card`; the bare `card` surface remains available to existing composed widgets.
    pub(crate) fn card_with(
        &self,
        id: impl Into<ElementId>,
        options: CardOptions<'_>,
        actions: Option<AnyElement>,
    ) -> ControlDiv {
        let m = self.metrics;
        let p = self.palette;
        let body = self
            .card()
            .id(id)
            .flex()
            .flex_col()
            .min_w(px(0.))
            .p(m.rhythm.card_padding)
            .gap(m.rhythm.card_inner_gap)
            .when(options.list, |body| body.p_0().gap_0())
            .group("quartz-card")
            .when(options.clickable, |body| {
                body.child(
                    self.outside_shadow(&m.shadow.card, m.radius.card)
                        .id("card-shadow")
                        .opacity(if options.state == ControlState::Hover {
                            1.
                        } else {
                            0.
                        })
                        .group_hover("quartz-card", |style| style.opacity(1.)),
                )
            })
            .when(options.selected, |body| {
                body.border_color(p.accent_fill).shadow(vec![BoxShadow {
                    color: p.accent_fill,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: m.layout.divider,
                    inset: true,
                }])
            })
            .when(options.title.is_some() || actions.is_some(), |body| {
                body.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap_x(m.space.m)
                        .gap_y(m.space.s)
                        .min_h(m.density(Density::Standard).control_height)
                        .when(options.list, |head| {
                            head.pt(m.space.m).px(m.rhythm.card_padding).pb(m.space.xs)
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.))
                                .when_some(options.title, |head, title| {
                                    head.child(
                                        div().ramp(self, Ramp::BodyStrong).child(title.to_owned()),
                                    )
                                })
                                .when_some(options.description, |head, text| {
                                    head.child(
                                        div()
                                            .ramp(self, Ramp::Caption)
                                            .text_color(p.text_secondary)
                                            .child(text.to_owned()),
                                    )
                                }),
                        )
                        .children(actions),
                )
            });
        if options.clickable || options.state == ControlState::Focus {
            self.control(body, options.state)
        } else {
            super::control::Control::plain(body)
        }
    }

    pub(crate) fn section_head(
        &self,
        options: HeaderOptions<'_>,
        actions: impl IntoElement,
    ) -> Div {
        let m = self.metrics;
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_x(m.space.m)
            .gap_y(m.space.s)
            .min_h(m.density(Density::Standard).control_height)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_grow(1.)
                    .min_w(px(0.))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .flex_wrap()
                            .gap(m.space.m)
                            .child(
                                div()
                                    .ramp(self, Ramp::Subtitle)
                                    .child(options.title.to_owned()),
                            )
                            .when_some(options.meta, |body, meta| {
                                body.child(
                                    div()
                                        .tabular_figures()
                                        .text_color(self.palette.text_secondary)
                                        .child(meta.to_owned()),
                                )
                            }),
                    )
                    .when_some(options.description, |body, description| {
                        body.child(
                            div()
                                .ramp(self, Ramp::Caption)
                                .text_color(self.palette.text_secondary)
                                .child(description.to_owned()),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(m.space.s)
                    .child(actions),
            )
    }

    pub(crate) fn page_head(
        &self,
        options: HeaderOptions<'_>,
        actions: impl IntoElement,
        tabs: Option<Stateful<Div>>,
    ) -> Div {
        let m = self.metrics;
        div()
            .flex()
            .flex_col()
            .gap(m.space.l)
            .child(
                div()
                    .flex()
                    .items_end()
                    .flex_wrap()
                    .gap_x(m.space.l)
                    .gap_y(m.space.m)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_grow(1.)
                            .min_w(px(0.))
                            .gap(m.space.xxs)
                            .child(
                                div()
                                    .ramp(self, Ramp::Title)
                                    .child(options.title.to_owned()),
                            )
                            .when_some(options.description.or(options.meta), |body, meta| {
                                body.child(
                                    div()
                                        .text_color(self.palette.text_secondary)
                                        .child(meta.to_owned()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(m.space.s)
                            .child(actions),
                    ),
            )
            .children(tabs)
    }

    /// `Menu` surface; entries retain caller-owned actions and submenu state.
    pub(crate) fn menu(&self) -> Div {
        let m = self.metrics;
        div()
            .flex()
            .flex_col()
            .min_w(m.components.menu_min_width)
            .p(m.space.xs)
            .bg(self.palette.bg_flyout)
            .border(m.layout.divider)
            .border_color(self.palette.stroke_surface)
            .rounded(m.radius.overlay)
            .shadow(self.shadows(&m.shadow.overlay))
    }

    pub(crate) fn menu_item(&self, id: impl Into<ElementId>, item: MenuItem<'_>) -> Button {
        let m = self.metrics;
        let p = self.palette;
        let foreground = if item.state == ControlState::Disabled {
            p.text_disabled
        } else {
            p.text_primary
        };
        let body = NativeButton::new(id)
            .role(gpui_kit::Role::MenuItem)
            .disabled(item.state == ControlState::Disabled)
            .flex()
            .items_center()
            .w_full()
            .gap(m.space.m)
            .min_h(m.density(Density::Compact).row_height)
            .py(m.space.xs)
            .px(m.space.m)
            .rounded(m.radius.control)
            .text_color(foreground)
            .ramp(self, Ramp::Body)
            .when(item.state == ControlState::Hover, |body| {
                body.bg(p.fill_subtle_hover)
            })
            .when(item.state != ControlState::Disabled, |body| {
                body.hover(self.subtle_hover())
            })
            .when_some(item.check, |body, checked| {
                body.child(div().w(m.space.l).flex_shrink_0().when(checked, |body| {
                    body.child(self.icon(IconName::Check, Density::Compact, foreground))
                }))
            })
            .when_some(item.icon, |body, icon| {
                body.child(self.icon(icon, Density::Standard, foreground))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .child(item.label.to_owned()),
            )
            .when_some(item.hint, |body, hint| {
                body.child(
                    div()
                        .ramp(self, Ramp::Caption)
                        .text_color(p.text_tertiary)
                        .child(hint.to_owned()),
                )
            })
            .when(item.sub, |body| {
                body.child(self.icon(IconName::ChevronRight, Density::Compact, foreground))
            });
        self.control(body, item.state)
    }

    pub(crate) fn menu_header(&self, text: &str) -> Div {
        div()
            .pt(self.metrics.space.s)
            .px(self.metrics.space.m)
            .pb(self.metrics.space.xs)
            .ramp(self, Ramp::Caption)
            .text_color(self.palette.text_secondary)
            .child(text.to_owned())
    }

    pub(crate) fn menu_separator(&self) -> Div {
        div()
            .h(self.metrics.layout.divider)
            .my(self.metrics.space.xs)
            .mx(-self.metrics.space.xs)
            .bg(self.palette.stroke_divider)
    }

    /// `Dialog` panel; `dialog_smoke` places it in the owner's modal focus scope.
    pub(crate) fn dialog(
        &self,
        title: &str,
        content: impl IntoElement,
        actions: impl IntoIterator<Item = Button>,
    ) -> Div {
        let m = self.metrics;
        div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(m.components.dialog_width)
            .max_h_full()
            .overflow_hidden()
            .bg(self.palette.bg_flyout)
            .border(m.layout.divider)
            .border_color(self.palette.stroke_surface)
            .rounded(m.radius.overlay)
            .shadow(self.shadows(&m.shadow.dialog))
            .child(
                div()
                    .id("dialog-body")
                    .flex()
                    .flex_col()
                    .gap(m.space.m)
                    .p(m.space.xxl)
                    .overflow_y_scroll()
                    .child(div().ramp(self, Ramp::Subtitle).child(title.to_owned()))
                    .child(content),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(m.space.s)
                    .p(m.space.xxl)
                    .bg(self.palette.fill_card_secondary)
                    .border_t(m.layout.divider)
                    .border_color(self.palette.stroke_divider)
                    .children(
                        actions.into_iter().map(|action| {
                            action.flex_1().min_w(m.components.dialog_action_min_width)
                        }),
                    ),
            )
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "The gallery shows an inline dialog; page hosts supply modal placement."
        )
    )]
    pub(crate) fn dialog_smoke(&self, dialog: impl IntoElement) -> Div {
        div()
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(self.metrics.space.xxl)
            .bg(self.palette.fill_smoke)
            .child(dialog)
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
