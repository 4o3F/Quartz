//! Left navigation: 240 px sidebar that collapses to a 48 px icon rail (11 section 5.4).

use gpui_kit::{
    Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled as _, assets::IconName, div,
    prelude::FluentBuilder as _, px,
};

use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::{AppShell, Page},
        widgets::{RampExt as _, Widgets},
    },
    layout::{NavLayout, PanelState, ShellLayout},
};

/// Smallest height of a navigation item, as in the WinUI navigation view; it grows with the text.
const ITEM_HEIGHT: f32 = 36.;

impl AppShell {
    pub(in crate::app::shell) fn nav_pages(
        &self,
        cx: &gpui_kit::App,
    ) -> impl Iterator<Item = Page> + use<> {
        let selfreg_visible = self.selfreg_visible(cx);
        Page::NAV_ITEMS
            .into_iter()
            .filter(move |page| *page != Page::SelfReg || selfreg_visible)
    }
    pub(in crate::app::shell) fn selfreg_visible(&self, cx: &gpui_kit::App) -> bool {
        self.selfreg_enabled(cx) == Some(true)
    }

    /// `Sidebar` from `shell.tsx`, retaining the hamburger in every layout.
    pub(super) fn render_nav(
        &self,
        ui: &Widgets<'_>,
        shell: ShellLayout,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let layout = shell.nav;
        let space = &ui.metrics.space;
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(ui.metrics.nav_width(layout))
            .h_full()
            .px(space.xs)
            .pb(space.xs)
            .gap(space.xxs)
            .when(
                shell.shows_nav_toggle(if self.side_panel(cx).is_some() {
                    PanelState::Open
                } else {
                    PanelState::Closed
                }),
                |nav| {
                    nav.child(
                        div()
                            .id("nav-toggle")
                            .flex()
                            .items_center()
                            .min_h(px(ITEM_HEIGHT))
                            .w(px(40.))
                            .px(px(10.))
                            .py(space.s)
                            .rounded(ui.metrics.radius.control)
                            .cursor_pointer()
                            .hover(ui.subtle_hover())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_nav(window, cx)),
                            )
                            .child(ui.icon(
                                IconName::Menu,
                                Density::Standard,
                                ui.palette.text_primary,
                            )),
                    )
                },
            )
            .child(
                div().flex().flex_col().gap(space.xxs).children(
                    self.nav_pages(cx)
                        .map(|page| self.nav_item(ui, layout, page, cx)),
                ),
            )
            .child(div().flex_1())
            .child(self.recording_status(ui, layout, cx))
            .child(self.nav_item(ui, layout, Page::Settings, cx))
    }

    fn nav_item(
        &self,
        ui: &Widgets<'_>,
        layout: NavLayout,
        page: Page,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = self.page(cx) == page;
        let palette = ui.palette;
        div()
            .id(page.element_id())
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .gap(ui.metrics.space.m)
            .min_h(px(ITEM_HEIGHT))
            .py(ui.metrics.space.s)
            .px(if layout == NavLayout::Rail {
                gpui_kit::px(10.)
            } else {
                ui.metrics.space.m
            })
            .rounded(ui.metrics.radius.control)
            .ramp(ui, Ramp::Body)
            .text_color(palette.text_primary)
            .cursor_pointer()
            .when(selected, |item| {
                item.bg(palette.fill_subtle_hover).child(
                    ui.indicator_bar(palette.accent_fill, px(ITEM_HEIGHT))
                        .top(gpui_kit::relative(0.5))
                        .mt(-ui.metrics.layout.indicator_height / 2.),
                )
            })
            .when(!selected, |item| item.hover(ui.subtle_hover()))
            .on_click(cx.listener(move |this, _, _, cx| this.set_page(page, cx)))
            .child(
                gpui_kit::component::Icon::default()
                    .path(page.icon().path(if selected {
                        crate::app::icons::IconVariant::Selected
                    } else {
                        crate::app::icons::IconVariant::Regular
                    }))
                    .size(ui.metrics.density(Density::Standard).icon_size)
                    .text_color(palette.text_primary),
            )
            .when(layout == NavLayout::Expanded, |item| {
                item.child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(self.formatter(cx).text(page.label())),
                )
            })
            .when(page == Page::SelfReg, |item| {
                let count = self.selfreg_page().read(cx).pending_count();
                item.when(count > 0, |item| {
                    item.child(
                        div()
                            .rounded(px(8.))
                            .bg(palette.accent_fill)
                            .text_color(palette.text_on_accent)
                            .ramp(ui, Ramp::Caption)
                            .tabular_figures()
                            .text_center()
                            .when(layout == NavLayout::Rail, |badge| {
                                badge.absolute().top(px(4.)).right(px(4.)).size(px(8.))
                            })
                            .when(layout == NavLayout::Expanded, |badge| {
                                badge
                                    .min_w(px(16.))
                                    .h(px(16.) * ui.text_scale.for_gpui())
                                    .px(px(5.))
                                    .child(count.to_string())
                            }),
                    )
                })
            })
    }

    /// Recording state above Settings, matching `shell.tsx::Sidebar`.
    fn recording_status(&self, ui: &Widgets<'_>, layout: NavLayout, cx: &Context<Self>) -> Div {
        let recording = self
            .day_snapshot()
            .is_none_or(|snapshot| snapshot.recording);
        div()
            .flex()
            .items_center()
            .gap(ui.metrics.space.m)
            .min_h(px(32.))
            .py(ui.metrics.space.s)
            .px(if layout == NavLayout::Rail {
                px(16.)
            } else {
                ui.metrics.space.m
            })
            .child(
                div()
                    .size(px(8.))
                    .flex_shrink_0()
                    .rounded(px(4.))
                    .when(recording, |dot| dot.bg(ui.palette.status_success))
                    .when(!recording, |dot| {
                        dot.border(px(1.5)).border_color(ui.palette.status_neutral)
                    }),
            )
            .when(layout == NavLayout::Expanded, |row| {
                row.child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(self.formatter(cx).text(if recording {
                            crate::format::Msg::LinkRecording
                        } else {
                            crate::format::Msg::NavRecordingPaused
                        })),
                )
            })
    }
}
