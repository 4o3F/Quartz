use super::*;

impl TodayScreen {
    pub(in crate::app::shell::pages::today) fn label_column(
        &self,
        ui: &Widgets<'_>,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let shell = self.context.read(cx).clone();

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
                    .child(shell.formatter.text(Msg::TimelineMainTrack)),
            )
            .children(self.state.visible_lanes().into_iter().map(|lane| {
                let app = self.state.day.app(lane.app);
                div()
                    .h(Self::lane_height(ui))
                    .mt(sizes.lane_gap)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(ui.metrics.space.s)
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_secondary)
                    .child(div().flex_shrink_0().child(self.application_icon(
                        ui,
                        self.state.day.protocol_app(app.id),
                        app.glyph.into(),
                        Density::Compact,
                        palette.text_secondary,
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
            }))
    }

    /// The plot box. Its content is built from the bounds the layout gives the box in this
    /// frame, so nothing lags a resize, a navigation change or a text size change.
    pub(in crate::app::shell::pages::today) fn plot(
        &self,
        ui: &Widgets<'_>,
        cx: &mut Context<Self>,
    ) -> Div {
        let line_height = ui.line_height(Ramp::Body);
        div()
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h(self.plot_height(ui))
            .overflow_hidden()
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
                    if delta.y != px(0.) {
                        this.zoom(
                            if delta.y > px(0.) {
                                ZoomStep::In
                            } else {
                                ZoomStep::Out
                            },
                            cx,
                        );
                        cx.stop_propagation();
                    }
                }),
            )
            .child(self.bounds_layer(cx, |layer| layer.page.plot_content(layer, layer.app)))
            .child(self.measure_plot(cx))
    }

    pub(in crate::app::shell::pages::today) fn plot_content(
        &self,
        layer: &LayerCx<'_>,
        cx: &gpui_kit::App,
    ) -> AnyElement {
        layer.with_ui(|ui, measure, scale| {
            let view = self.state.view();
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
                    self.state
                        .visible_lanes()
                        .into_iter()
                        .map(|lane| self.lane_row(ui, measure, view, &geometry, lane, layer)),
                );
            div()
                .relative()
                .size_full()
                .children(self.gridlines(ui, &geometry))
                .child(rows)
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

    pub(in crate::app::shell::pages::today) fn selection_overlay(
        &self,
        ui: &Widgets<'_>,
        view: View,
        geometry: &PlotGeometry,
        cx: &gpui_kit::App,
    ) -> Option<Div> {
        let shell = self.context.read(cx).clone();

        let selected = self.state.details.as_ref()?.span(&self.state.day)?;
        let span = geometry.grid.span(view.place(selected)?);
        if shell.panel == Some(crate::app::shell::side_panel::SidePanel::Annotation) {
            return None;
        }
        Some(
            div()
                .absolute()
                .top(Self::axis_height(ui))
                .h(Self::track_height(ui))
                .left(px(span.left))
                .w(px(span.width))
                .border(px(2.))
                .border_color(ui.palette.text_primary),
        )
    }

    pub(in crate::app::shell::pages::today) fn current_selection(&self) -> Option<UtcRange> {
        self.state
            .range_select
            .and_then(|gesture| {
                self.state
                    .resolve_drag_selection(gesture, self.today_clamp_now_utc_ms())
            })
            .or(self.state.selected_range)
    }

    pub(in crate::app::shell::pages::today) fn drag_selection_overlay(
        &self,
        ui: &Widgets<'_>,
        view: View,
        geometry: &PlotGeometry,
        layer: &LayerCx<'_>,
    ) -> Option<Div> {
        let range = self.current_selection()?;
        let span = self.state.day.span_for_utc(range)?;
        let pixels = geometry.grid.span(view.place(span)?);
        let origin = self.state.plot_origin_x?;
        let width = self.state.plot_width?;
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
                    .on_mouse_down(
                        MouseButton::Left,
                        layer.listen(move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                            let mut gesture = RangeSelectGesture::new(anchor, this.state.view());
                            gesture.move_to(f32::from(event.position.x));
                            this.state.range_select = Some(gesture);
                            this.state.selected_range = None;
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

    pub(in crate::app::shell) fn sync_selection_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(range) = self.current_selection() else {
            self.state.selection_inputs = None;
            return;
        };
        if self
            .state
            .selection_inputs
            .as_ref()
            .is_some_and(|inputs| inputs.range == range)
        {
            return;
        }
        let Some(ctx) = self.state.day.live_time_context() else {
            return;
        };
        let start_text = ctx.format_endpoint_hm(range.start, EndpointRole::Start);
        let end_text = ctx.format_endpoint_hm(range.end, EndpointRole::End);
        if let Some(inputs) = &mut self.state.selection_inputs {
            inputs.range = range;
            inputs.syncing = true;
            inputs
                .start
                .update(cx, |state, cx| state.set_value(start_text, window, cx));
            inputs
                .end
                .update(cx, |state, cx| state.set_value(end_text, window, cx));
            inputs.syncing = false;
            return;
        }
        let start = cx.new(|cx| InputState::new(window, cx));
        let end = cx.new(|cx| InputState::new(window, cx));
        start.update(cx, |state, cx| state.set_value(start_text, window, cx));
        end.update(cx, |state, cx| state.set_value(end_text, window, cx));
        for input in [&start, &end] {
            cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.update_selection_times(cx);
                }
            })
            .detach();
        }
        self.state.selection_inputs = Some(SelectionInputs {
            start,
            end,
            range,
            syncing: false,
        });
    }

    pub(in crate::app::shell::pages::today) fn update_selection_times(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(inputs) = &self.state.selection_inputs else {
            return;
        };
        if inputs.syncing {
            return;
        }
        let Some(ctx) = self.state.day.live_time_context() else {
            return;
        };
        let start_text = inputs.start.read(cx).value().to_string();
        let end_text = inputs.end.read(cx).value().to_string();
        if let Some(range) =
            edited_selection_range(&ctx, &start_text, &end_text, self.today_clamp_now_utc_ms())
            && range != inputs.range
        {
            self.state.selected_range = Some(range);
            self.state.range_select = None;
            if let Some(inputs) = &mut self.state.selection_inputs {
                inputs.range = range;
            }
        }
        cx.notify();
    }

    pub(in crate::app::shell::pages::today) fn selection_actions(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let shell = self.context.read(cx).clone();

        let range = self.current_selection()?;
        let span = self.state.day.span_for_utc(range)?;
        let label = format!(
            "{} · {}",
            self.format_utc_range_hm(range, cx),
            shell.formatter.duration(span.duration())
        );
        let breakdown = self
            .state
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
                            shell.formatter.category_name(name),
                            shell.formatter.duration(*duration)
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let input_valid = self.state.selection_inputs.as_ref().is_none_or(|inputs| {
            self.state.day.live_time_context().is_some_and(|ctx| {
                edited_selection_range(
                    &ctx,
                    &inputs.start.read(cx).value(),
                    &inputs.end.read(cx).value(),
                    self.today_clamp_now_utc_ms(),
                )
                .is_some()
            })
        });
        let time_inputs = self.state.selection_inputs.as_ref().map(|inputs| {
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
                            shell.formatter.text(Msg::TimelineCreateAnnotation),
                        ),
                        crate::app::widgets::ButtonStyle::Accent,
                        if input_valid {
                            crate::app::widgets::ControlState::Rest
                        } else {
                            crate::app::widgets::ControlState::Disabled
                        },
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.state.selected_range = None;
                        this.state.range_select = None;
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
        if let Some(ctx) = self.state.day.live_time_context() {
            let start = ctx.format_endpoint_hm(range.start, EndpointRole::Start);
            let end = ctx.format_endpoint_hm(range.end, EndpointRole::End);
            return format!("{start} – {end}");
        }
        if let Some(span) = self.state.day.span_for_utc(range) {
            return format!(
                "{} – {}",
                self.clock_label(span.start(), cx),
                self.clock_label(span.end(), cx)
            );
        }
        String::new()
    }

    /// Renders the anchored "Classify as…" context menu for a right-clicked or `C`-activated
    /// timeline segment (H15).
    pub(in crate::app::shell) fn render_segment_context_menu(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let shell = self.context.read(cx).clone();

        let menu = self.state.segment_menu.as_ref()?;
        let palette = ui.palette;
        let space = &ui.metrics.space;
        let busy = self.state.annotation_editor.mutating() == MutationActivity::Busy;
        let range = menu.range;
        let current_category = self.state.day.span_for_utc(range).and_then(|span| {
            self.state
                .day
                .main_track()
                .iter()
                .find_map(|block| match block {
                    MainBlock::Active {
                        span: block_span,
                        category,
                    } if block_span.start() <= span.start() && block_span.end() > span.start() => {
                        Some(&self.state.day.category(*category).name)
                    }
                    _ => None,
                })
        });

        let category_rows = match self.category_store().read(cx).model().categories_state() {
            LoadState::Loading => div()
                .px(space.s)
                .py(space.xs)
                .ramp(ui, Ramp::Caption)
                .text_color(palette.text_secondary)
                .child(
                    shell
                        .formatter
                        .text(Msg::TodayAnnotationsEditorCategoryLoading),
                )
                .into_any_element(),
            LoadState::Stale | LoadState::Failed(_) => div()
                .px(space.s)
                .py(space.xs)
                .flex()
                .flex_col()
                .gap(space.xs)
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(palette.text_secondary)
                        .whitespace_normal()
                        .child(shell.formatter.text(Msg::RulesCategoriesLoadFailedTitle)),
                )
                .child(
                    div().child(
                        ui.button(
                            "segment-classify-reload-cats",
                            Density::Compact,
                            ButtonContent::Label(shell.formatter.text(Msg::RetryDay)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reload_rules_categories(cx);
                            cx.notify();
                        })),
                    ),
                )
                .into_any_element(),
            LoadState::Ready(catalog) => {
                let active = catalog.active_items();
                if active.is_empty() {
                    div()
                        .px(space.s)
                        .py(space.xs)
                        .ramp(ui, Ramp::Caption)
                        .text_color(palette.text_secondary)
                        .child(shell.formatter.text(Msg::RulesCategoriesEmpty))
                        .into_any_element()
                } else {
                    div()
                        .id("segment-classify-categories")
                        .flex()
                        .flex_col()
                        .gap(space.xxs)
                        .max_h(px(CONTEXT_MENU_MAX_HEIGHT))
                        .overflow_y_scroll()
                        .children(active.into_iter().enumerate().map(|(index, item)| {
                            let target_uuid = item.uuid.clone();
                            div()
                                .id(("segment-classify-cat", index))
                                .flex()
                                .items_center()
                                .gap(space.s)
                                .min_h(ui.metrics.density(Density::Compact).row_height)
                                .px(space.s)
                                .rounded(ui.metrics.radius.control)
                                .ramp(ui, Ramp::Body)
                                .text_color(if busy {
                                    palette.text_disabled
                                } else {
                                    palette.text_primary
                                })
                                .when(!busy, |row| {
                                    row.cursor_pointer().hover(ui.subtle_hover()).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.state.segment_menu = None;
                                            this.quick_classify_range(
                                                range,
                                                target_uuid.clone(),
                                                cx,
                                            );
                                        }),
                                    )
                                })
                                .child(div().w(space.l).flex_shrink_0().when(
                                    current_category == Some(&item.display_name),
                                    |check| {
                                        check.child(ui.icon(
                                            IconName::Check,
                                            Density::Compact,
                                            palette.text_primary,
                                        ))
                                    },
                                ))
                                .child(ui.category_mark(
                                    ui.swatch(palette.category(item.color)),
                                    item.color,
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(shell.formatter.category_name(&item.display_name)),
                                )
                        }))
                        .into_any_element()
                }
            }
        };

        let other_row = div()
            .id("segment-classify-other")
            .flex()
            .items_center()
            .gap(space.s)
            .min_h(ui.metrics.density(Density::Compact).row_height)
            .px(space.s)
            .rounded(ui.metrics.radius.control)
            .ramp(ui, Ramp::Body)
            .text_color(if busy {
                palette.text_disabled
            } else {
                palette.text_primary
            })
            .when(!busy, |row| {
                row.cursor_pointer()
                    .hover(ui.subtle_hover())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.state.segment_menu = None;
                        this.open_create_annotation_range(range, None, window, cx);
                    }))
            })
            .child(shell.formatter.text(Msg::TimelineClassifyMenuOther));

        Some(
            anchored()
                .position(menu.position)
                .snap_to_window_with_margin(space.s)
                .child(
                    ui.flyout()
                        .id("segment-classify-menu")
                        .min_w(px(CONTEXT_MENU_MIN_WIDTH))
                        .max_w(px(CONTEXT_MENU_MAX_WIDTH))
                        .p(space.xs)
                        .rounded(ui.metrics.radius.overlay)
                        .shadow(ui.shadows(&ui.metrics.shadow.overlay))
                        .flex()
                        .flex_col()
                        .gap(space.xxs)
                        .text_color(palette.text_primary)
                        .occlude()
                        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                        .on_mouse_down_out(cx.listener(
                            |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                this.state.segment_menu = None;
                                cx.notify();
                            },
                        ))
                        .child(
                            ui.menu_header(&shell.formatter.text(Msg::TimelineClassifyMenuTitle)),
                        )
                        .child(category_rows)
                        .child(
                            div()
                                .h(ui.metrics.layout.divider)
                                .my(space.xxs)
                                .bg(palette.stroke_divider),
                        )
                        .child(other_row)
                        .children(menu.domain.as_ref().map(|domain| {
                            let label = shell.formatter.text_with(
                                Msg::TimelineClassifyCreateDomainRule,
                                &[Arg::Name.with(domain)],
                            );
                            let domain = domain.clone();
                            ui.menu_item(
                                "segment-create-domain-rule",
                                MenuItem {
                                    label: &label,
                                    ..Default::default()
                                },
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.create_domain_classification_rule(&domain, cx);
                                },
                            ))
                        })),
                )
                .into_any_element(),
        )
    }
}

impl TodayScreen {
    pub(in crate::app::shell::pages::today) fn sync_selection_summary(&mut self) {
        let range = self.current_selection();
        if range
            == self
                .state
                .selection_summary
                .as_ref()
                .map(|summary| summary.range)
        {
            return;
        }
        self.state.selection_summary = range.and_then(|range| {
            let span = self.state.day.span_for_utc(range)?;
            let parts = self
                .state
                .day
                .category_totals()
                .iter()
                .filter_map(|total| {
                    let duration: std::time::Duration = self
                        .state
                        .day
                        .main_track()
                        .iter()
                        .filter_map(|block| {
                            if let MainBlock::Active {
                                category,
                                span: block_span,
                            } = block
                            {
                                (*category == total.category).then(|| block_span.overlap(span))
                            } else {
                                None
                            }
                        })
                        .sum();
                    (!duration.is_zero()).then(|| {
                        (
                            self.state.day.category(total.category).name.clone(),
                            duration,
                        )
                    })
                })
                .collect();
            Some(crate::app::shell::pages::today::state::SelectionSummary { range, parts })
        });
    }
}
