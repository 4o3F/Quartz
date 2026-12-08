use super::*;
use crate::format::categories::CategoryFormat;
use crate::format::today::TodayFormat;

impl TimelineView<'_> {
    pub(in crate::app::shell::pages::today) fn block_hover(
        &self,
        target: HoverTarget,
    ) -> BlockHover {
        if self
            .canvas
            .hover
            .is_some_and(|hover| hover.target == target)
        {
            BlockHover::Hovered
        } else {
            BlockHover::Idle
        }
    }

    pub(in crate::app::shell::pages::today) fn with_hover<E>(
        &self,
        element: E,
        target: HoverTarget,
        layer: &LayerCx<'_>,
    ) -> E
    where
        E: gpui_kit::StatefulInteractiveElement,
    {
        element
            .on_mouse_move(layer.listen(move |this, event: &MouseMoveEvent, _, cx| {
                this.move_pointer_gesture(event, cx);
                if event.pressed_button.is_none() {
                    this.set_hover(target, event.position, cx);
                }
                cx.stop_propagation();
            }))
            .on_hover(layer.listen(move |this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.clear_hover(target, cx);
                }
            }))
    }

    pub(in crate::app::shell::pages::today) fn main_track(
        &self,
        ui: &Widgets<'_>,
        measure: &TextMeasure<'_>,
        geometry: &PlotGeometry,
        layer: &LayerCx<'_>,
        cx: &gpui_kit::App,
    ) -> Div {
        let view = self.canvas.view(self.day);
        let mut intervals = Vec::new();
        for (index, block) in self.day.main_track().iter().enumerate() {
            let span = block.span();
            let Some(placement) = view.place(span) else {
                continue;
            };
            let pixels = geometry.grid.place(placement);
            let target = HoverTarget::MainBlock(span.start());
            let body = block_body(ui, self.block_hover(target), pixels);
            let is_active_block = matches!(block, MainBlock::Active { .. });
            let body = match block {
                MainBlock::Active { category, .. } => {
                    let cat = self.day.category(*category);
                    let label = self.context.env.read(cx).formatter.category_name(&cat.name);
                    let background = ui.palette.category(cat.color);
                    let marked = ui.category_mark(body, cat.color);
                    ui.block_text(
                        marked,
                        Self::track_height(ui),
                        measure.fit_block_label(pixels, BLOCK_TEXT_PADDING, &label, &label),
                        ui.palette.text_on(background),
                    )
                }
                MainBlock::State(state) => self.state_block(ui, measure, body, state, pixels, cx),
            };
            let tile = tile(("main-block", index), pixels)
                .child(body)
                .on_mouse_down(
                    MouseButton::Left,
                    layer.listen(|this, event: &gpui_kit::MouseDownEvent, _, cx| {
                        this.start_pointer_gesture(event, cx);
                        cx.stop_propagation();
                    }),
                )
                .when(
                    matches!(self.day.source(), crate::app::shell::DaySource::Live(_))
                        && is_active_block,
                    |tile| {
                        tile.on_mouse_down(
                            MouseButton::Right,
                            layer.listen(move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                                this.open_span_classify_menu(span, event.position, cx);
                                cx.stop_propagation();
                            }),
                        )
                    },
                )
                .on_click(layer.listen(move |this, event: &ClickEvent, window, cx| {
                    this.select_tile(event, DetailsSubject::MainBlock(span), window, cx)
                }));
            intervals.push(Interval {
                placement: pixels,
                duration: span.duration(),
                item: self.with_hover(tile, target, layer),
            });
        }
        div()
            .relative()
            .h(Self::track_height(ui))
            .children(RowTiles::arrange(intervals).into_paint_order())
    }

    /// A state block styled per 11 section 3.4.
    pub(in crate::app::shell::pages::today) fn state_block(
        &self,
        ui: &Widgets<'_>,
        measure: &TextMeasure<'_>,
        body: Div,
        state: &StateBlock,
        block: PixelPlacement,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let palette = ui.palette;
        let metrics = ui.metrics;
        let body = match state.kind {
            StateKind::Idle { preceding, .. } => {
                let color = preceding.map_or(palette.status_neutral, |id| {
                    palette.category(self.day.category(id).color)
                });
                body.bg(ui.state_color(color, metrics.opacity.idle))
                    .child(idle_hatch(ui))
            }
            StateKind::Locked | StateKind::Sleep | StateKind::CoreStopped => {
                let label = if state.kind == StateKind::Locked {
                    shell_formatter.text(Msg::TimelineLocked)
                } else {
                    shell_formatter.state_name(state.kind)
                };
                ui.block_text(
                    body.bg(palette.fill_subtle_hover),
                    Self::track_height(ui),
                    measure.fit_block_label(block, BLOCK_TEXT_PADDING, &label, &label),
                    palette.text_secondary,
                )
                .italic()
            }
            kind @ (StateKind::NoForeground | StateKind::Excluded | StateKind::CollectionGap) => {
                let name = shell_formatter.state_name(kind);
                let full = shell_formatter.text_with(
                    Msg::TimelineStateLabel,
                    &[
                        Arg::State.with(&name),
                        Arg::Duration.with(&shell_formatter.duration(state.span.duration())),
                    ],
                );
                ui.block_text(
                    body.bg(
                        if palette.contrast == crate::app::tokens::ContrastMode::High {
                            palette.status_neutral
                        } else {
                            ui.state_color(palette.status_neutral, metrics.opacity.neutral_state)
                        },
                    ),
                    Self::track_height(ui),
                    measure.fit_block_label(block, BLOCK_TEXT_PADDING, &name, &full),
                    palette.text_primary,
                )
            }
        };
        let body = body.when(
            palette.contrast == crate::app::tokens::ContrastMode::High,
            |body| {
                let foreground = palette.text_primary;
                body.child(
                    gpui_kit::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            window.paint_quad(gpui_kit::outline(
                                bounds,
                                foreground,
                                Default::default(),
                            ))
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            },
        );
        body.when(state.clock == ClockAnomaly::Detected, |body| {
            body.child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .right(px(0.))
                    .h(metrics.timeline.clock_mark_height)
                    .bg(palette.status_caution),
            )
        })
    }

    pub(in crate::app::shell::pages::today) fn lane_row(
        &self,
        ui: &Widgets<'_>,
        measure: &TextMeasure<'_>,
        geometry: &PlotGeometry,
        lane_index: usize,
        lane: &Lane,
        layer: &LayerCx<'_>,
    ) -> Stateful<Div> {
        let view = self.canvas.view(self.day);
        let cx = layer.app;
        let mut intervals = Vec::new();
        for segment in self.day.lane_segments(lane) {
            let Some(placement) = view.place(segment.span) else {
                continue;
            };
            let pixels = geometry.grid.place(placement);
            let id = segment.id;
            let target = HoverTarget::Segment(id);
            let tile = tile(("segment", id.get()), pixels)
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    layer.listen(|this, event: &gpui_kit::MouseDownEvent, _, cx| {
                        this.start_pointer_gesture(event, cx);
                        cx.stop_propagation();
                    }),
                )
                .when(
                    matches!(self.day.source(), crate::app::shell::DaySource::Live(_)),
                    |tile| {
                        tile.on_mouse_down(
                            MouseButton::Right,
                            layer.listen(move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                                this.open_segment_classify_menu(id, event.position, cx);
                                cx.stop_propagation();
                            }),
                        )
                    },
                )
                .on_click(layer.listen(move |this, event: &ClickEvent, window, cx| {
                    this.select_tile(event, DetailsSubject::Segment(id), window, cx);
                }))
                .child(ui.category_mark(
                    block_body(ui, self.block_hover(target), pixels),
                    self.day.category(segment.category).color,
                ));
            intervals.push(Interval {
                placement: pixels,
                duration: segment.duration(),
                item: self.with_hover(tile, target, layer),
            });
        }
        for (index, block) in self.day.main_track().iter().enumerate() {
            let MainBlock::State(state) = block else {
                continue;
            };
            if !matches!(state.kind, StateKind::Idle { .. })
                || !self
                    .day
                    .lane_segments(lane)
                    .any(|segment| segment.span.end() == state.span.start())
            {
                continue;
            }
            let Some(placement) = view.place(state.span) else {
                continue;
            };
            let pixels = geometry.grid.place(placement);
            let target = HoverTarget::MainBlock(state.span.start());
            let body = self.state_block(
                ui,
                measure,
                block_body(ui, self.block_hover(target), pixels),
                state,
                pixels,
                cx,
            );
            intervals.push(Interval {
                placement: pixels,
                duration: state.span.duration(),
                item: self.with_hover(
                    tile(("lane-idle", index), pixels).child(body),
                    target,
                    layer,
                ),
            });
        }
        let app_id = lane.app;
        let is_hovered = self.canvas.hovered_lane() == Some(app_id);
        let backdrop = if is_hovered {
            ui.palette.fill_subtle_hover
        } else if ui.palette.contrast == crate::app::tokens::ContrastMode::High {
            ui.palette.bg_base
        } else {
            ui.palette.fill_subtle_hover.opacity(0.45)
        };
        div()
            .id(("lane-row", lane_index))
            .relative()
            .mt(ui.metrics.timeline.lane_gap)
            .h(Self::lane_height(ui))
            .rounded(ui.metrics.radius.narrow)
            .bg(backdrop)
            .on_hover(layer.listen(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.set_hovered_lane(app_id, cx);
                } else {
                    this.clear_hovered_lane(app_id, cx);
                }
            }))
            .children(RowTiles::arrange(intervals).into_paint_order())
    }

    pub(in crate::app::shell) fn render_tooltip(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<TodayScreen>,
    ) -> Option<AnyElement> {
        let hover = self.canvas.hover?;
        let body = match hover.target {
            HoverTarget::Segment(id) => self.segment_tooltip(
                ui,
                self.day
                    .segment(id)
                    .expect("hover targets are segments of the day shown"),
                cx,
            ),
            HoverTarget::MainBlock(start) => self.block_tooltip(
                ui,
                self.day
                    .main_block_at(start)
                    .expect("hover targets are main blocks of the day shown"),
                cx,
            ),
        };
        let span = match hover.target {
            HoverTarget::Segment(id) => self.day.segment(id).map(|segment| segment.span),
            HoverTarget::MainBlock(start) => self.day.main_block_at(start).map(MainBlock::span),
        };
        let row_bottom = match hover.target {
            HoverTarget::Segment(id) => self
                .day
                .segment(id)
                .and_then(|segment| self.visible_lane_index(segment.app))
                .map(|index| Self::lane_row_top(ui, index) + Self::lane_height(ui)),
            HoverTarget::MainBlock(_) => Some(Self::axis_height(ui) + Self::track_height(ui)),
        };
        let anchor = span
            .and_then(|span| {
                self.canvas
                    .plot_origin_x
                    .zip(self.canvas.plot_width)
                    .map(|(origin, width)| {
                        let y = match (self.canvas.plot_origin_y, row_bottom) {
                            (Some(origin_y), Some(bottom)) => {
                                origin_y + bottom + ui.metrics.space.s
                            }
                            _ => hover.position.y + ui.metrics.space.s,
                        };
                        point(
                            px(origin
                                + self.canvas.view(self.day).fraction(span.start()).max(0.)
                                    * width),
                            y,
                        )
                    })
            })
            .unwrap_or(hover.position);
        Some(
            anchored()
                .position(anchor)
                .snap_to_window_with_margin(ui.metrics.space.s)
                .child(
                    ui.flyout()
                        .min_w(px(TOOLTIP_MIN_WIDTH))
                        .max_w(px(TOOLTIP_MAX_WIDTH))
                        .p(ui.metrics.space.m)
                        .flex()
                        .flex_col()
                        .gap(ui.metrics.space.xs)
                        .text_color(ui.palette.text_primary)
                        .child(body),
                )
                .into_any_element(),
        )
    }

    pub(in crate::app::shell::pages::today) fn segment_tooltip(
        &self,
        ui: &Widgets<'_>,
        segment: &Segment,
        cx: &Context<TodayScreen>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let p = ui.palette;
        let app = self.day.app(segment.app);
        let category = self.day.category(segment.category);
        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.xs)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(ui.metrics.space.s)
                    .child(self.application_icon(
                        ui,
                        self.day.protocol_app(app.id),
                        app.glyph.into(),
                        Density::Compact,
                        p.text_primary,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .ramp(ui, Ramp::BodyStrong)
                            .child(app.name.clone()),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(p.text_secondary)
                            .tabular_figures()
                            .child(shell_formatter.duration(segment.duration())),
                    ),
            )
            .children(segment.domain.as_deref().map(|domain| {
                div()
                    .flex()
                    .items_center()
                    .gap(ui.metrics.space.s)
                    .ramp(ui, Ramp::Caption)
                    .text_color(p.text_secondary)
                    .child(ui.icon(IconName::Globe, Density::Compact, p.text_secondary))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .whitespace_normal()
                            .child(shell_formatter.rank_label(&domain_label(domain))),
                    )
            }))
            .children(segment.visible_title().map(|title| {
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(p.text_secondary)
                    .truncate()
                    .child(title.to_owned())
            }))
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(p.text_tertiary)
                    .tabular_figures()
                    .child(format!(
                        "{} – {}",
                        self.clock_label(segment.span.start(), cx),
                        self.clock_label(segment.span.end(), cx)
                    )),
            )
            .child(
                div()
                    .h(ui.metrics.layout.divider)
                    .my(ui.metrics.space.xxs)
                    .bg(p.stroke_divider),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(ui.metrics.space.xs)
                    .ramp(ui, Ramp::Caption)
                    .text_color(p.text_secondary)
                    .child(ui.category_mark(ui.swatch(p.category(category.color)), category.color))
                    .child(shell_formatter.category_name(&category.name))
                    .child(shell_formatter.classification(
                        self.day,
                        &segment.source,
                        SourceText::WithCategory(&category.name),
                    )),
            )
    }

    pub(in crate::app::shell::pages::today) fn block_tooltip(
        &self,
        ui: &Widgets<'_>,
        block: &MainBlock,
        cx: &Context<TodayScreen>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        if matches!(block, MainBlock::Active { .. })
            && let Some(segment) = self
                .day
                .lanes()
                .iter()
                .flat_map(|lane| self.day.lane_segments(lane))
                .find(|segment| segment.span.start() == block.span().start())
        {
            return self.segment_tooltip(ui, segment, cx);
        }
        let head = match block {
            MainBlock::Active { category, .. } => self.category_chip(ui, *category, cx),
            MainBlock::State(state) => div()
                .ramp(ui, Ramp::BodyStrong)
                .child(shell_formatter.state_name(state.kind)),
        };
        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.xs)
            .child(head)
            .child(self.span_row(ui, block.span(), cx))
    }

    pub(in crate::app::shell::pages::today) fn span_row(
        &self,
        ui: &Widgets<'_>,
        span: TimeSpan,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        div()
            .flex()
            .flex_row()
            .justify_between()
            .ramp(ui, Ramp::Caption)
            .text_color(ui.palette.text_primary)
            .child(format!(
                "{} – {}",
                self.clock_label(span.start(), cx),
                self.clock_label(span.end(), cx)
            ))
            .child(shell_formatter.duration(span.duration()))
    }
}
