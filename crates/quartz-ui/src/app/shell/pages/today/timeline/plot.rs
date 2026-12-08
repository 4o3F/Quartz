use super::*;

impl TimelineView<'_> {
    pub(in crate::app::shell::pages::today) fn label_column(
        &self,
        ui: &Widgets<'_>,
        width: f32,
        cx: &mut Context<TodayScreen>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let palette = ui.palette;
        let sizes = &ui.metrics.timeline;
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(width))
            .pt(Self::axis_height(ui))
            .child(
                div()
                    .h(Self::track_height(ui))
                    .flex()
                    .items_center()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_secondary)
                    .child(shell_formatter.text(Msg::TimelineMainTrack)),
            )
            .children(
                self.canvas
                    .visible_lanes(self.day)
                    .into_iter()
                    .enumerate()
                    .map(|(index, lane)| {
                        let app = self.day.app(lane.app);
                        let app_id = lane.app;
                        let is_hovered = self.canvas.hovered_lane() == Some(app_id);
                        div()
                            .id(("lane-label", index))
                            .h(Self::lane_height(ui))
                            .mt(sizes.lane_gap)
                            .px(ui.metrics.space.xs)
                            .rounded(ui.metrics.radius.control)
                            .when(is_hovered, |row| {
                                row.bg(palette.fill_subtle_hover)
                                    .text_color(palette.text_primary)
                            })
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(ui.metrics.space.s)
                            .ramp(ui, Ramp::Caption)
                            .text_color(if is_hovered {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            })
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                if *hovered {
                                    this.set_hovered_lane(app_id, cx);
                                } else {
                                    this.clear_hovered_lane(app_id, cx);
                                }
                            }))
                            .child(div().flex_shrink_0().child(self.application_icon(
                                ui,
                                self.day.protocol_app(app.id),
                                app.glyph.into(),
                                Density::Compact,
                                if is_hovered {
                                    palette.text_primary
                                } else {
                                    palette.text_secondary
                                },
                                cx,
                            )))
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(app.short_name.clone()),
                            )
                    }),
            )
    }

    /// The plot box. Its content is built from the bounds the layout gives the box in this
    /// frame, so nothing lags a resize, a navigation change or a text size change.
    pub(in crate::app::shell::pages::today) fn plot(
        &self,
        ui: &Widgets<'_>,
        cx: &mut Context<TodayScreen>,
    ) -> Stateful<Div> {
        let line_height = ui.line_height(Ramp::Body);
        div()
            .id("timeline-plot")
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h(self.plot_height(ui))
            .overflow_hidden()
            .map(|plot| {
                if self.canvas.drag_mode() == TimelineDragMode::Select {
                    plot.cursor_crosshair()
                } else if self.canvas.is_panning() {
                    plot.cursor_grabbing()
                } else {
                    plot.cursor_grab()
                }
            })
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.clear_pointer_x(cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui_kit::MouseDownEvent, _, cx| {
                    this.start_pointer_gesture(event, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.move_pointer_gesture(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.finish_timeline_up(window, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|_, _, window, cx| {
                    // An occluded plot's out listener captures before the tile's click handler.
                    let entity = cx.entity();
                    window.defer(cx, move |window, app| {
                        entity.update(app, |this, cx| {
                            this.finish_timeline_up(window, cx);
                        })
                    });
                }),
            )
            .on_scroll(
                cx.listener(move |this, event: &gpui_kit::ScrollEvent, _, cx| {
                    let delta = event.delta.pixel_delta(line_height);
                    if event.modifiers.control && delta.y != px(0.) {
                        let step = if delta.y > px(0.) {
                            ZoomStep::In
                        } else {
                            ZoomStep::Out
                        };
                        let anchor = this
                            .state
                            .timeline
                            .fraction_at_x(f32::from(event.position.x));
                        this.zoom_at(step, anchor, cx);
                        cx.stop_propagation();
                    } else if delta.x != px(0.) || (event.modifiers.shift && delta.y != px(0.)) {
                        let horizontal = if delta.x != px(0.) {
                            -f32::from(delta.x)
                        } else {
                            -f32::from(delta.y)
                        };
                        this.pan_by_pixels(horizontal, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .child(crate::app::shell::pages::today::screen::page_bounds_layer(
                cx,
                |layer| layer.page.timeline_view().plot_content(layer, layer.app),
            ))
            .child(crate::app::shell::pages::today::live::measure_plot(cx))
    }

    pub(in crate::app::shell::pages::today) fn plot_content(
        &self,
        layer: &LayerCx<'_>,
        cx: &gpui_kit::App,
    ) -> AnyElement {
        layer.with_ui(|ui, measure, scale| {
            let view = self.canvas.view(self.day);
            let Ok(geometry) = PlotGeometry::new(
                f32::from(layer.bounds.size.width),
                scale,
                f32::from(ui.metrics.timeline.block_gap),
                view,
                |time| self.clock_label(time, cx),
                |text| measure.width(text, Ramp::Caption),
            ) else {
                // Narrower than one marker: nothing can be drawn inside (07 section 4.3).
                return div().size_full().into_any_element();
            };
            let rows = div()
                .flex()
                .flex_col()
                .child(self.axis(ui, &geometry))
                .child(self.main_track(ui, measure, &geometry, layer, cx))
                .children(
                    self.canvas
                        .visible_lanes(self.day)
                        .into_iter()
                        .enumerate()
                        .map(|(index, lane)| {
                            self.lane_row(ui, measure, view, &geometry, index, lane, layer)
                        }),
                );
            div()
                .relative()
                .size_full()
                .children(self.gridlines(ui, &geometry))
                .child(rows)
                .children(self.now_line(ui, view, &geometry))
                .children(self.crosshair_overlay(ui, measure, &geometry, cx))
                .children(self.selection_overlay(ui, view, &geometry, cx))
                .children(self.drag_selection_overlay(ui, view, &geometry, layer))
                .into_any_element()
        })
    }

    pub(in crate::app::shell::pages::today) fn gridlines(
        &self,
        ui: &Widgets<'_>,
        geometry: &PlotGeometry,
    ) -> Vec<Div> {
        geometry
            .ticks
            .iter()
            .map(|tick| {
                div()
                    .absolute()
                    .top(Self::axis_height(ui))
                    .bottom(px(0.))
                    .left(px(geometry.grid.snap(tick.tick.fraction)))
                    .w(ui.metrics.layout.divider)
                    .bg(ui.palette.stroke_divider)
            })
            .collect()
    }

    pub(in crate::app::shell::pages::today) fn axis(
        &self,
        ui: &Widgets<'_>,
        geometry: &PlotGeometry,
    ) -> Div {
        let labels = geometry.labels().map(|tick| {
            div()
                .absolute()
                .top(ui.metrics.space.xs)
                .left(px(geometry.grid.snap(tick.tick.fraction) - tick.width / 2.))
                .w(px(tick.width))
                .flex()
                .justify_center()
                .ramp(ui, Ramp::Caption)
                .tabular_figures()
                .whitespace_nowrap()
                .text_color(ui.palette.text_tertiary)
                .child(tick.label.clone())
        });
        div().relative().h(Self::axis_height(ui)).children(labels)
    }

    pub(in crate::app::shell::pages::today) fn now_line(
        &self,
        ui: &Widgets<'_>,
        view: View,
        geometry: &PlotGeometry,
    ) -> Option<Div> {
        let now_utc = self.today_clamp_now_utc_ms()?;
        let ctx = self.day.live_time_context()?;
        if now_utc < ctx.bounds.start || now_utc > ctx.bounds.end {
            return None;
        }
        let elapsed = u32::try_from(now_utc.checked_sub(ctx.bounds.start)?).ok()?;
        let now_time = TimeOfDay::from_elapsed_millis(elapsed);
        if now_time < view.span().start() || now_time > view.span().end() {
            return None;
        }
        let x = geometry.grid.snap(view.fraction(now_time));
        Some(
            div()
                .absolute()
                .top(Self::axis_height(ui))
                .bottom(px(0.))
                .left(px(x))
                .w(px(1.5))
                .bg(ui.palette.accent_fill),
        )
    }

    pub(in crate::app::shell::pages::today) fn crosshair_overlay(
        &self,
        ui: &Widgets<'_>,
        measure: &TextMeasure<'_>,
        geometry: &PlotGeometry,
        cx: &gpui_kit::App,
    ) -> Vec<Div> {
        let Some(pointer_x) = self.canvas.pointer_x() else {
            return Vec::new();
        };
        let Some((fraction, time)) = self.canvas.time_at_x(self.day, pointer_x) else {
            return Vec::new();
        };
        let snapped = geometry.grid.snap(fraction);
        let label = self.clock_label(time, cx);
        let pad = f32::from(ui.metrics.space.xs);
        let label_width = measure.width(&label, Ramp::Caption) + 2. * pad;
        let pill_left =
            (snapped - label_width / 2.).clamp(0., (geometry.width - label_width).max(0.));
        vec![
            div()
                .absolute()
                .top(Self::axis_height(ui))
                .bottom(px(0.))
                .left(px(snapped))
                .w(ui.metrics.layout.divider)
                .bg(ui.palette.stroke_control_strong),
            div()
                .absolute()
                .top(px(1.))
                .left(px(pill_left))
                .px(ui.metrics.space.xs)
                .rounded(ui.metrics.radius.narrow)
                .bg(ui.palette.fill_card_secondary)
                .border_1()
                .border_color(ui.palette.stroke_control)
                .ramp(ui, Ramp::Caption)
                .tabular_figures()
                .whitespace_nowrap()
                .text_color(ui.palette.text_primary)
                .child(label),
        ]
    }

    pub(in crate::app::shell::pages::today) fn selection_overlay(
        &self,
        ui: &Widgets<'_>,
        view: View,
        geometry: &PlotGeometry,
        cx: &gpui_kit::App,
    ) -> Vec<Div> {
        let shell_panel = self.context.nav.read(cx).panel;
        if shell_panel == Some(crate::app::shell::side_panel::SidePanel::Annotation) {
            return Vec::new();
        }
        let Some(details) = self.details else {
            return Vec::new();
        };
        let Some(selected) = details.span(self.day) else {
            return Vec::new();
        };
        let Some(placement) = view.place(selected) else {
            return Vec::new();
        };
        let span = geometry.grid.span(placement);

        if let DetailsSubject::Segment(id) = details.subject
            && let Some(segment) = self.day.segment(id)
            && let Some(lane_index) = self.visible_lane_index(segment.app)
        {
            return vec![
                div()
                    .absolute()
                    .top(Self::axis_height(ui))
                    .h(Self::track_height(ui))
                    .left(px(span.left))
                    .w(px(span.width))
                    .border_1()
                    .border_color(ui.palette.accent_fill),
                div()
                    .absolute()
                    .top(Self::lane_row_top(ui, lane_index))
                    .h(Self::lane_height(ui))
                    .left(px(span.left))
                    .w(px(span.width))
                    .border(px(2.))
                    .border_color(ui.palette.text_primary),
            ];
        }

        vec![
            div()
                .absolute()
                .top(Self::axis_height(ui))
                .h(Self::track_height(ui))
                .left(px(span.left))
                .w(px(span.width))
                .border(px(2.))
                .border_color(ui.palette.text_primary),
        ]
    }

    pub(in crate::app::shell::pages::today) fn drag_selection_overlay(
        &self,
        ui: &Widgets<'_>,
        view: View,
        geometry: &PlotGeometry,
        layer: &LayerCx<'_>,
    ) -> Option<Div> {
        let range = self
            .canvas
            .current_selection(self.day, self.today_clamp_now_utc_ms())?;
        let span = self.day.span_for_utc(range)?;
        let pixels = geometry.grid.span(view.place(span)?);
        let origin = self.canvas.plot_origin_x?;
        let width = self.canvas.plot_width?;
        let mut band = div()
            .absolute()
            .top(Self::axis_height(ui))
            .bottom(px(0.))
            .left(px(pixels.left))
            .w(px(pixels.width))
            .bg(ui.palette.accent_fill_subtle)
            .border_color(ui.palette.accent_fill);
        for (left, fixed) in [(true, span.end()), (false, span.start())] {
            let anchor = origin + view.fraction(fixed) * width;
            band = band.child(
                div()
                    .id(if left {
                        "selection-start"
                    } else {
                        "selection-end"
                    })
                    .absolute()
                    .top(gpui_kit::relative(0.5))
                    .w(px(6.))
                    .h(px(24.))
                    .mt(px(-12.))
                    .when(left, |handle| handle.left(px(-3.)))
                    .when(!left, |handle| handle.right(px(-3.)))
                    .rounded(ui.metrics.radius.control)
                    .bg(ui.palette.accent_fill)
                    .border_1()
                    .border_color(ui.palette.fill_layer)
                    .cursor_ew_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        layer.listen(move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                            let mut gesture = RangeSelectGesture::new(
                                anchor,
                                this.state.timeline.view(&this.state.day),
                            );
                            gesture.move_to(f32::from(event.position.x));
                            this.state.timeline.range_select = Some(gesture);
                            this.state.timeline.selected_range = None;
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            );
        }
        band.style().border_widths.left = Some(px(SELECTION_BAND_BORDER_WIDTH).into());
        band.style().border_widths.right = Some(px(SELECTION_BAND_BORDER_WIDTH).into());
        Some(band)
    }

    pub(in crate::app::shell::pages::today) fn selection_actions(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<TodayScreen>,
    ) -> Option<Div> {
        let shell_formatter = self.context.env.read(cx).formatter;

        let range = self
            .canvas
            .current_selection(self.day, self.today_clamp_now_utc_ms())?;
        let span = self.day.span_for_utc(range)?;
        let label = format!(
            "{} · {}",
            self.format_utc_range_hm(range, cx),
            shell_formatter.duration(span.duration())
        );
        let breakdown = self
            .canvas
            .selection_summary
            .as_ref()
            .filter(|summary| summary.range == range)
            .map(|summary| {
                summary
                    .parts
                    .iter()
                    .map(|(name, duration)| {
                        format!(
                            "{} {}",
                            shell_formatter.category_name(name),
                            shell_formatter.duration(*duration)
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let input_valid = self.canvas.selection_inputs.as_ref().is_none_or(|inputs| {
            self.day.live_time_context().is_some_and(|ctx| {
                edited_selection_range(
                    &ctx,
                    &inputs.start.read(cx).value(),
                    &inputs.end.read(cx).value(),
                    self.today_clamp_now_utc_ms(),
                )
                .is_some()
            })
        });
        let time_inputs = self.canvas.selection_inputs.as_ref().map(|inputs| {
            div()
                .flex()
                .items_center()
                .gap(ui.metrics.space.xs)
                .child(
                    ui.input(
                        "selection-start-time",
                        crate::app::widgets::InputOptions {
                            density: Density::Compact,
                            mono: true,
                            invalid: !input_valid,
                            ..Default::default()
                        },
                        Input::new(&inputs.start)
                            .small()
                            .appearance(false)
                            .bordered(false)
                            .p_0()
                            .h(ui.line_height(Ramp::Body))
                            .ramp(ui, Ramp::Body)
                            .font(ui.mono_font()),
                    )
                    .w(px(64.) * ui.text_scale.for_gpui()),
                )
                .child("–")
                .child(
                    ui.input(
                        "selection-end-time",
                        crate::app::widgets::InputOptions {
                            density: Density::Compact,
                            mono: true,
                            invalid: !input_valid,
                            ..Default::default()
                        },
                        Input::new(&inputs.end)
                            .small()
                            .appearance(false)
                            .bordered(false)
                            .p_0()
                            .h(ui.line_height(Ramp::Body))
                            .ramp(ui, Ramp::Body)
                            .font(ui.mono_font()),
                    )
                    .w(px(64.) * ui.text_scale.for_gpui()),
                )
        });
        Some(
            div()
                .bg(ui.palette.fill_card_secondary)
                .rounded(ui.metrics.radius.control)
                .border_1()
                .border_color(ui.palette.stroke_divider)
                .flex()
                .flex_wrap()
                .items_center()
                .gap(ui.metrics.space.m)
                .px(ui.metrics.space.m)
                .py(ui.metrics.space.s)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(160.))
                        .flex()
                        .flex_col()
                        .child(div().ramp(ui, Ramp::BodyStrong).child(label))
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_secondary)
                                .child(breakdown.join(" · ")),
                        ),
                )
                .children(time_inputs)
                .child(
                    ui.button_in_state(
                        "selection-annotate",
                        Density::Compact,
                        ButtonContent::DesignIconLabel(
                            DesignIcon::NoteEdit,
                            shell_formatter.text(Msg::TimelineCreateAnnotation),
                        ),
                        crate::app::widgets::ButtonStyle::Accent,
                        if input_valid {
                            crate::app::widgets::ControlState::Rest
                        } else {
                            crate::app::widgets::ControlState::Disabled
                        },
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.state.timeline.selected_range = None;
                        this.state.timeline.range_select = None;
                        this.open_create_annotation_range(range, None, window, cx);
                    })),
                ),
        )
    }

    pub(in crate::app::shell::pages::today) fn format_utc_range_hm(
        &self,
        range: UtcRange,
        cx: &gpui_kit::App,
    ) -> String {
        if let Some(ctx) = self.day.live_time_context() {
            let start = ctx.format_endpoint_hm(range.start, EndpointRole::Start);
            let end = ctx.format_endpoint_hm(range.end, EndpointRole::End);
            return format!("{start} – {end}");
        }
        if let Some(span) = self.day.span_for_utc(range) {
            return format!(
                "{} – {}",
                self.clock_label(span.start(), cx),
                self.clock_label(span.end(), cx)
            );
        }
        String::new()
    }

    pub(in crate::app::shell) fn render_segment_context_menu(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<TodayScreen>,
    ) -> Option<AnyElement> {
        let menu = self.canvas.segment_menu.as_ref()?;
        Some(menu.render(
            &super::super::category_menu::CategoryMenuView {
                formatter: self.context.env.read(cx).formatter,
                day: self.day,
                categories: self.categories,
                activity: self.annotations.mutating(),
            },
            ui,
            cx,
        ))
    }
}
