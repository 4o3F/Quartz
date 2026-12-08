//! Timeline chrome: header controls, overflow lane toggle, and state legend.

use super::*;

impl TimelineView<'_> {
    pub(super) fn timeline_header(&self, ui: &Widgets<'_>, cx: &mut Context<TodayScreen>) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let density = Density::Compact;
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .min_w(px(0.))
            .items_center()
            .gap(ui.metrics.space.s)
            .child(
                div()
                    .flex_shrink_0()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .ramp(ui, Ramp::Subtitle)
                    .child(shell_formatter.text(Msg::TimelineTitle)),
            )
            .child(
                // The span the plot shows, which is not the activity range after a zoom, in
                // the full-day view, or with the activity margins (07 section 4.1).
                div()
                    .flex_shrink_0()
                    .max_w_full()
                    .whitespace_nowrap()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .mr(ui.metrics.space.s)
                    .child(format!(
                        "{} – {}",
                        self.clock_label(self.canvas.view(self.day).span().start(), cx),
                        self.clock_label(self.canvas.view(self.day).span().end(), cx)
                    )),
            )
            .child(div().flex_1())
            .child(ui.segmented_in_state(
                "timeline-drag-mode",
                DRAG_MODES.map(|option| SegmentedItem {
                    id: option.id,
                    label: shell_formatter.text(option.label),
                    value: option.mode,
                }),
                self.canvas.drag_mode,
                crate::app::widgets::SegmentOptions {
                    density,
                    icons: &[DesignIcon::Hand, DesignIcon::CursorClick],
                    ..Default::default()
                },
                |mode| cx.listener(move |this, _: &ClickEvent, _, cx| this.set_drag_mode(mode, cx)),
            ))
            .child(
                div()
                    .flex()
                    .border_1()
                    .border_color(ui.palette.stroke_control)
                    .rounded(ui.metrics.radius.control)
                    .overflow_hidden()
                    .child(
                        ui.button_in_state(
                            "zoom-out",
                            density,
                            ButtonContent::DesignIcon(DesignIcon::ZoomOut),
                            crate::app::widgets::ButtonStyle::Subtle,
                            crate::app::widgets::ControlState::Rest,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.zoom(ZoomStep::Out, cx))),
                    )
                    .child(
                        ui.button_in_state(
                            "zoom-in",
                            density,
                            ButtonContent::DesignIcon(DesignIcon::ZoomIn),
                            crate::app::widgets::ButtonStyle::Subtle,
                            crate::app::widgets::ControlState::Rest,
                        )
                        .border_l_1()
                        .border_color(ui.palette.stroke_control)
                        .on_click(cx.listener(|this, _, _, cx| this.zoom(ZoomStep::In, cx))),
                    ),
            )
            .when(
                matches!(self.canvas.range, RangeChoice::Zoomed(_)),
                |header| {
                    header.child(
                        ui.button_in_state(
                            "zoom-reset",
                            density,
                            ButtonContent::Label(shell_formatter.text(Msg::TimelineResetZoom)),
                            crate::app::widgets::ButtonStyle::Subtle,
                            crate::app::widgets::ControlState::Rest,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.reset_zoom(cx))),
                    )
                },
            )
            .child(
                ui.button(
                    "timeline-view",
                    density,
                    ButtonContent::IconLabel(
                        IconName::Menu,
                        shell_formatter.text(Msg::TimelineView),
                    ),
                )
                .child(ui.icon(IconName::ChevronDown, density, ui.palette.text_secondary))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.state.today_menu =
                        Some(crate::app::shell::pages::today::view::TodayMenu::View(
                            window.mouse_position(),
                        ));
                    cx.notify();
                })),
            )
    }

    pub(super) fn lane_overflow_toggle(
        &self,
        ui: &Widgets<'_>,
        cx: &mut Context<TodayScreen>,
    ) -> Option<Div> {
        if self.canvas.lanes() != LaneMode::Swimlanes
            || self.day.lanes().len() <= DEFAULT_VISIBLE_LANES
        {
            return None;
        }
        let shell_formatter = self.context.env.read(cx).formatter;
        let hidden = self.canvas.hidden_lane_count(self.day);
        let label = if hidden > 0 {
            shell_formatter.text_with(
                Msg::TimelineShowMoreLanes,
                &[Arg::Count.with(&hidden.to_string())],
            )
        } else {
            shell_formatter.text(Msg::TimelineShowFewerLanes)
        };
        Some(
            div().flex().justify_start().child(
                ui.button_in_state(
                    "timeline-lanes-toggle",
                    Density::Compact,
                    ButtonContent::Label(label),
                    crate::app::widgets::ButtonStyle::Subtle,
                    crate::app::widgets::ControlState::Rest,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_lanes_expanded(cx))),
            ),
        )
    }

    pub(super) fn timeline_legend(&self, ui: &Widgets<'_>, cx: &gpui_kit::App) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        div()
            .flex()
            .flex_wrap()
            .gap(ui.metrics.space.l)
            .ramp(ui, Ramp::Caption)
            .text_color(ui.palette.text_secondary)
            .children(
                [
                    Msg::StateIdle,
                    Msg::TimelineLegendOff,
                    Msg::TimelineLegendGap,
                    Msg::TimelineLegendClock,
                ]
                .into_iter()
                .enumerate()
                .map(|(i, message)| {
                    let mark = div()
                        .w(px(16.))
                        .h(px(if i == 3 { 2. } else { 10. }))
                        .rounded(px(2.))
                        .bg(match i {
                            0 => ui.palette.category(crate::model::CategoryColor::Palette(
                                crate::model::PaletteSlot::numbered(8),
                            )),
                            1 => ui.palette.fill_subtle_hover,
                            2 => ui.palette.status_neutral,
                            _ => ui.palette.status_caution,
                        });
                    div()
                        .flex()
                        .items_center()
                        .gap(ui.metrics.space.xs)
                        .child(if i == 0 {
                            mark.relative()
                                .bg(ui.state_color(
                                    ui.palette.category(crate::model::CategoryColor::Palette(
                                        crate::model::PaletteSlot::numbered(8),
                                    )),
                                    ui.metrics.opacity.idle,
                                ))
                                .child(idle_hatch(ui))
                        } else {
                            mark
                        })
                        .child(shell_formatter.text(message))
                }),
            )
    }
}
