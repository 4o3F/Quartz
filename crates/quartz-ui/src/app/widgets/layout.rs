//! Shell surfaces and page templates from `docs/design/redesign/src/quartz/shell.tsx`.

use super::{HeaderOptions, Ramp, RampExt as _, Widgets};
use crate::layout::{ChartArrangement, PanelPlacement};
use gpui_kit::{
    AnyElement, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    ScrollHandle, Stateful, StatefulInteractiveElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px,
};

/// Which pane a narrow master/detail page displays (`MasterDetailPage`).
#[derive(Debug, Clone, Copy)]
pub(crate) enum CompactPane {
    Master,
    Detail,
}

/// Responsive pane selection for `shell.tsx::MasterDetailPage`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MasterDetailOptions {
    pub(crate) arrangement: ChartArrangement,
    pub(crate) compact: CompactPane,
    pub(crate) master_width: f32,
}

impl Widgets<'_> {
    /// `DashboardPage`: head, optional banners, then sections at the token section gap.
    pub(crate) fn dashboard_page(
        &self,
        head: impl IntoElement,
        banners: Option<AnyElement>,
    ) -> Div {
        let m = self.metrics;
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w(px(0.))
            .max_w(m.layout.max_content_width)
            .mx_auto()
            .px(m.rhythm.page_margin_x)
            .pt(m.rhythm.page_margin_top)
            .pb(m.rhythm.page_margin_bottom)
            .gap(m.rhythm.section_gap)
            .child(head)
            .children(banners)
    }

    /// `MasterDetailPage`: shared page head and banners, then the responsive master/detail region.
    pub(crate) fn master_detail_page(
        &self,
        head: impl IntoElement,
        banners: Option<AnyElement>,
        options: MasterDetailOptions,
        master: impl IntoElement,
        detail: impl IntoElement,
    ) -> Div {
        let region = if options.master_width == 340. {
            self.master_detail_region(options.arrangement, options.compact, master, detail)
        } else {
            self.master_detail_region_with_width(
                options.master_width,
                options.arrangement,
                options.compact,
                master,
                detail,
            )
        };
        self.dashboard_page(head, banners).child(region)
    }

    /// `MasterDetailPage` pane region: 340 px master, or one pane below 720 effective px.
    pub(crate) fn master_detail_region(
        &self,
        arrangement: ChartArrangement,
        compact: CompactPane,
        master: impl IntoElement,
        detail: impl IntoElement,
    ) -> Div {
        self.master_detail_region_with_width(340., arrangement, compact, master, detail)
    }

    /// Uses the narrower master specified by the Rules editor design.
    pub(crate) fn master_detail_region_with_width(
        &self,
        master_width: f32,
        arrangement: ChartArrangement,
        compact: CompactPane,
        master: impl IntoElement,
        detail: impl IntoElement,
    ) -> Div {
        let row = div()
            .flex()
            .min_w(px(0.))
            .w_full()
            .gap(self.metrics.rhythm.card_gap);
        match arrangement {
            ChartArrangement::Stacked => row.flex_col().child(match compact {
                CompactPane::Master => master.into_any_element(),
                CompactPane::Detail => detail.into_any_element(),
            }),
            ChartArrangement::SideBySide => row
                .items_start()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(self.metrics.rhythm.card_gap)
                        .w(px(master_width))
                        .flex_shrink_0()
                        .child(master),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(self.metrics.rhythm.card_gap)
                        .flex_1()
                        .min_w(px(0.))
                        .child(detail),
                ),
        }
    }

    /// `FormPage`: the page head scrolls with its groups, beside a sticky 180 px index.
    pub(crate) fn form_page(
        &self,
        head: impl IntoElement,
        banners: Option<AnyElement>,
        arrangement: ChartArrangement,
        index: impl IntoElement,
        groups: impl IntoElement,
        scroll: &ScrollHandle,
    ) -> Div {
        let m = self.metrics;
        let body_index = if banners.is_some() { 2 } else { 1 };
        let sticky_offset = scroll.bounds_for_item(body_index).map_or(px(0.), |body| {
            (scroll.bounds().top() - body.top() - scroll.offset().y + m.space.s).max(px(0.))
        });
        div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .w_full()
            .max_w(m.layout.max_content_width)
            .mx_auto()
            .px(m.rhythm.page_margin_x)
            .pt(m.rhythm.page_margin_top)
            .pb(m.rhythm.page_margin_bottom)
            .gap(m.rhythm.section_gap)
            .child(div().flex_shrink_0().child(head))
            .children(banners.map(|banner| div().flex_shrink_0().child(banner)))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_start()
                    .min_w(px(0.))
                    .gap(m.space.xxl)
                    .when(arrangement == ChartArrangement::Stacked, |body| {
                        body.flex_col().gap(m.space.l)
                    })
                    .child(
                        div()
                            .relative()
                            .top(sticky_offset)
                            .w(px(180.))
                            .flex_shrink_0()
                            .when(arrangement == ChartArrangement::Stacked, |index| {
                                index.w_full().top(px(0.))
                            })
                            .child(index),
                    )
                    .child(div().flex_1().min_w(px(0.)).child(groups)),
            )
    }

    /// `SettingsGroup`: subtitle, optional caption, and caller-owned settings cards.
    pub(crate) fn settings_group(
        &self,
        id: impl Into<ElementId>,
        title: &str,
        description: Option<&str>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .flex_col()
            .min_w(px(0.))
            .gap(self.metrics.rhythm.card_inner_gap)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().ramp(self, Ramp::Subtitle).child(title.to_owned()))
                    .when_some(description, |head, text| {
                        head.child(
                            div()
                                .ramp(self, Ramp::Caption)
                                .text_color(self.palette.text_secondary)
                                .child(text.to_owned()),
                        )
                    }),
            )
    }

    /// `Panel`: shared 360 px docked or floating surface, with fixed head and footer slots.
    pub(crate) fn panel(
        &self,
        id: impl Into<ElementId>,
        placement: PanelPlacement,
        head: impl IntoElement,
        content: impl IntoElement,
        footer: Option<AnyElement>,
    ) -> Stateful<Div> {
        let m = self.metrics;
        div()
            .id(id)
            .flex()
            .flex_col()
            .min_w(px(0.))
            .min_h(px(0.))
            .flex_shrink_0()
            .w(m.layout.panel_width)
            .h_full()
            .bg(self.palette.fill_layer)
            .border_l(m.layout.divider)
            .border_color(self.palette.stroke_divider)
            .when(placement == PanelPlacement::Overlay, |panel| {
                panel
                    .bg(self.palette.bg_flyout)
                    .border_t(m.layout.divider)
                    .border_color(self.palette.stroke_surface)
                    .rounded_tl(m.radius.overlay)
                    .shadow(self.shadows(&m.shadow.overlay))
            })
            .child(head)
            .child(content)
            .children(footer.map(|footer| self.panel_footer().child(footer)))
    }

    /// `Panel` head slots preserve each caller's actions and focus handlers.
    pub(crate) fn panel_head(
        &self,
        options: HeaderOptions<'_>,
        back: Option<AnyElement>,
        icon: Option<AnyElement>,
        extra: Option<AnyElement>,
        close: impl IntoElement,
    ) -> Div {
        let m = self.metrics;
        div()
            .flex()
            .items_start()
            .flex_shrink_0()
            .gap(m.space.s)
            .pt(m.space.l)
            .pr(m.space.s)
            .pb(m.space.m)
            .pl(if back.is_some() {
                m.space.s
            } else {
                m.space.xl
            })
            .children(back)
            .children(icon.map(|icon| div().pt(px(6.)).child(icon)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .pt(m.space.xxs)
                    .child(
                        div()
                            .ramp(self, Ramp::Subtitle)
                            .whitespace_normal()
                            .child(options.title.to_owned()),
                    )
                    .when_some(options.description, |head, text| {
                        head.child(
                            div()
                                .ramp(self, Ramp::Caption)
                                .text_color(self.palette.text_secondary)
                                .whitespace_normal()
                                .child(text.to_owned()),
                        )
                    }),
            )
            .children(extra)
            .child(close)
    }

    /// `Panel` content owns vertical scrolling; callers can attach their retained scroll handle.
    pub(crate) fn panel_content(&self, id: impl Into<ElementId>) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .overflow_y_scroll()
            .overflow_x_hidden()
            .pt(self.metrics.space.xs)
            .px(self.metrics.space.xl)
            .pb(self.metrics.space.xl)
            .gap(self.metrics.space.xl)
    }

    /// `Panel` action bar, with actions aligned to the right.
    pub(crate) fn panel_footer(&self) -> Div {
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .justify_end()
            .flex_shrink_0()
            .gap(self.metrics.space.s)
            .py(self.metrics.space.l)
            .px(self.metrics.space.xl)
            .border_t(self.metrics.layout.divider)
            .border_color(self.palette.stroke_divider)
    }

    /// `PanelSection`: optional title and actions above its content.
    pub(crate) fn panel_section(&self, title: Option<String>, actions: Option<AnyElement>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(self.metrics.space.s)
            .when_some(title, |section, title| {
                section.child(
                    div()
                        .flex()
                        .items_center()
                        .min_h(self.metrics.density(super::Density::Compact).control_height)
                        .gap(self.metrics.space.s)
                        .child(div().flex_1().ramp(self, Ramp::BodyStrong).child(title))
                        .children(actions),
                )
            })
    }
}
