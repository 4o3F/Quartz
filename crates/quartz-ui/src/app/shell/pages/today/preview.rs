use super::TodayScreen;
use crate::app::shell::preview::*;

impl crate::app::shell::pages::today::TodayScreen {
    /// Computes plot-aligned coordinates for timeline preview overlays once GPUI reports bounds.
    pub(in crate::app::shell) fn sync_preview_plot_overlays(
        &mut self,
        origin_x: f32,
        origin_y: f32,
        width: f32,
        cx: &mut Context<Self>,
    ) {
        if !width.is_finite() || width <= 0. {
            return;
        }
        let Some(overlay) = self
            .preview
            .as_ref()
            .and_then(|preview| preview.timeline_overlay)
        else {
            return;
        };
        let preview = self.preview.as_ref().expect("overlay has preview data");
        let changed = match overlay {
            PreviewTimelineOverlay::DragSelect(_) => {
                self.state.timeline.range_select() != preview.last_selection
                    || self.state.timeline.selected_range().is_some()
            }
            PreviewTimelineOverlay::ClassifyMenu { .. } => {
                preview.last_menu.is_some()
                    && self.state.timeline.segment_menu() != preview.last_menu.as_ref()
            }
        };
        if changed {
            self.preview
                .as_mut()
                .expect("preview data")
                .timeline_overlay = None;
            return;
        }
        let view = self.state.timeline.view(&self.state.day);
        match overlay {
            PreviewTimelineOverlay::DragSelect(span) => {
                let Some(placement) = view.place(span) else {
                    return;
                };
                let anchor_x = origin_x + placement.left * width;
                let current_x = origin_x + (placement.left + placement.width) * width;
                let mut gesture = RangeSelectGesture::new(anchor_x, view);
                let _ = gesture.move_to(current_x);
                if self.state.timeline.range_select() != Some(gesture) {
                    self.state.timeline.set_range_select(Some(gesture));
                    let range = self
                        .state
                        .timeline
                        .current_selection(&self.state.day, self.today_clamp_now_utc_ms());
                    if let (Some(range), Some(parts)) = (range, selection_breakdown(span)) {
                        self.state.timeline.set_selection_summary(Some(
                            crate::app::shell::pages::today::timeline::SelectionSummary {
                                range,
                                parts,
                            },
                        ));
                    }
                    if let Some(preview) = &mut self.preview {
                        preview.last_selection = Some(gesture);
                    }
                    cx.notify();
                }
            }
            PreviewTimelineOverlay::ClassifyMenu {
                span,
                range,
                segment,
            } => {
                let Some(placement) = view.place(span) else {
                    return;
                };
                let menu_x = origin_x + placement.left * width + 16.;
                let menu_y = origin_y + CLASSIFY_MENU_PLOT_OFFSET_Y;
                let menu = SegmentContextMenu::new(
                    range,
                    point(px(menu_x), px(menu_y)),
                    self.state
                        .day
                        .segment(segment)
                        .and_then(|segment| segment.domain.as_deref()),
                );
                if self.state.timeline.segment_menu() != Some(&menu) {
                    self.state.timeline.preview_segment_menu(menu.clone());
                    if let Some(preview) = &mut self.preview {
                        preview.last_menu = Some(menu);
                    }
                    cx.notify();
                }
            }
        }
    }

    pub(in crate::app::shell) fn configure_today_annotations_preview(
        &mut self,
        open_create_error: bool,
        cx: &mut Context<Self>,
    ) {
        let shell_formatter = self.context.env.read(cx).formatter;

        self.state.day = sample_live_day();
        self.category_store().update(cx, |store, cx| {
            store.load_preview(
                {
                    let mut response = fixture_categories_response();
                    for category in &mut response.entities {
                        if category.uuid == parse_uuid(CAT_BROWSE_UUID) {
                            category.name =
                                Some(shell_formatter.text(
                                    crate::format::preview::Msg::PreviewCategoryBrowsing.into(),
                                ));
                        }
                    }
                    response
                },
                cx,
            );
            cx.notify();
        });
        self.state.details = Some(fixture_selected_segment_details(&self.state.day));

        let ctx = self
            .state
            .day
            .live_time_context()
            .expect("sample live day provides time context");
        let day_start = ctx.bounds.start;
        let _ = self
            .state
            .annotations
            .set_day_context(Some(ctx), crate::model::PageVisibility::Hidden);
        let AnnotationEditorEffect::Query {
            date, generation, ..
        } = self.state.annotations.load_if_needed()
        else {
            unreachable!("opening annotations panel emits Query");
        };
        self.state.annotations.apply_loaded(
            generation,
            date,
            Ok({
                let mut response = fixture_annotations_response(day_start);
                for (item, (label, note)) in response.entities.iter_mut().zip([
                    (
                        crate::format::preview::Msg::PreviewAnnotationLunch.into(),
                        Some(crate::format::preview::Msg::PreviewAnnotationDiscussion.into()),
                    ),
                    (
                        crate::format::preview::Msg::PreviewAnnotationTalk.into(),
                        None,
                    ),
                    (
                        crate::format::preview::Msg::PreviewAnnotationReboot.into(),
                        None,
                    ),
                ]) {
                    item.label = Some(shell_formatter.text(label));
                    item.note = note.map(|message| shell_formatter.text(message));
                }
                response
            }),
        );

        if open_create_error {
            self.state.annotations.open_create(
                UtcRange {
                    start: day_start + 15 * HOUR_MS + 12 * MINUTE_MS,
                    end: day_start + 15 * HOUR_MS + 32 * MINUTE_MS,
                },
                Some(parse_uuid(CAT_LEARN_UUID)),
            );
            self.state
                .annotations
                .set_kind(wire::annotations::AnnotationKind::OfflineActivity);
            self.state.annotations.set_label_input(
                shell_formatter.text(crate::format::preview::Msg::PreviewAnnotationReading.into()),
            );
            self.state.annotations.set_end_input("15:05".to_owned());
            let _ = self.state.annotations.submit(|| None);
            self.state.annotations.mark_inputs_dirty();
        }
    }

    pub(in crate::app::shell) fn configure_classify_menu_preview(
        &mut self,
        cx: &mut Context<Self>,
    ) -> PreviewTimelineOverlay {
        self.state.day = sample_live_day();
        self.category_store().update(cx, |store, cx| {
            let mut categories = fixture_categories_response();
            categories
                .entities
                .retain(|category| category.builtin_key.is_some());
            store.load_preview(categories, cx);
            cx.notify();
        });
        let _ = self.state.annotations.set_day_context(
            self.state.day.live_time_context(),
            crate::model::PageVisibility::Hidden,
        );
        self.state.details = None;

        let segment = self
            .state
            .day
            .segment(crate::model::preview::sample::SampleDay::new().details_segment)
            .expect("classify sample segment exists");
        let span = segment.span;
        let range = self
            .state
            .day
            .utc_range(span)
            .expect("live day converts segment span to UTC range");
        self.state
            .timeline
            .preview_segment_menu(SegmentContextMenu::new(
                range,
                point(px(CLASSIFY_MENU_FALLBACK_X), px(CLASSIFY_MENU_FALLBACK_Y)),
                segment.domain.as_deref(),
            ));
        PreviewTimelineOverlay::ClassifyMenu {
            span,
            range,
            segment: segment.id,
        }
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn preview_empty_day(
        &mut self,
        selected: wire::topic::LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.state.day = Day::empty(selected);
        cx.notify();
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn preview_calendar(
        &mut self,
        selected: wire::topic::LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.state.calendar.open(selected);
        cx.notify();
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn preview_websites(&mut self, cx: &mut Context<Self>) {
        self.state.day = sample_live_day();
        cx.notify();
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn preview_annotations(&mut self, cx: &mut Context<Self>) {
        self.configure_today_annotations_preview(false, cx)
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn preview_annotation_editor(&mut self, cx: &mut Context<Self>) {
        self.configure_today_annotations_preview(true, cx)
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn preview_timeline_selection(&mut self, cx: &mut Context<Self>) {
        self.state.day = sample_live_day();
        self.state
            .timeline
            .preview_drag_mode(TimelineDragMode::Select);
        cx.notify();
    }
}

#[derive(Debug)]
pub(in crate::app::shell) struct TodayPreviewData {
    pub(in crate::app::shell) today: wire::topic::LocalDate,
    pub(in crate::app::shell) first_day_of_week: wire::state::Weekday,
    pub(in crate::app::shell) scenario: Option<TodayPreviewState>,
    pub(in crate::app::shell) timeline_overlay: Option<PreviewTimelineOverlay>,
    pub(in crate::app::shell) stop_reason: Option<StopReason>,
    pub(in crate::app::shell) preview_scroll: Option<gpui_kit::ScrollHandle>,
}

impl TodayScreen {
    pub(in crate::app::shell) fn prepare_preview(
        &mut self,
        data: TodayPreviewData,
        cx: &mut Context<Self>,
    ) {
        let shell_formatter = self.context.env.read(cx).formatter;

        let TodayPreviewData {
            today,
            first_day_of_week,
            scenario,
            timeline_overlay,
            stop_reason,
            preview_scroll,
        } = data;

        if matches!(self.state.day.source(), crate::model::DaySource::Fixture) {
            let day = self.state.day.clone();
            if let (Some(apps), Some(documents), Some(sites)) = (
                today_rankings(&day, crate::model::RankingKind::Apps),
                today_rankings(&day, crate::model::RankingKind::Documents),
                today_rankings(&day, crate::model::RankingKind::Domains),
            ) {
                self.state
                    .day
                    .set_preview_rankings([apps, documents, sites]);
            }
        }
        if let Some(overview) = today_overview(&self.state.day) {
            self.state
                .day
                .set_preview_overview(overview.summary, overview.categories);
        }
        if self.state.annotations.list().is_none() {
            let annotation_date = self.state.day.date();
            let day_start = annotation_date
                .at(0, 0, 0, 0)
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .expect("preview day has a UTC midnight")
                .timestamp()
                .as_millisecond();
            let context = crate::model::DayTimeContext {
                date: annotation_date,
                bounds: UtcRange {
                    start: day_start,
                    end: day_start + 24 * HOUR_MS,
                },
                zone: jiff::tz::TimeZone::UTC,
            };
            let _ = self
                .state
                .annotations
                .set_day_context(Some(context), crate::model::PageVisibility::Hidden);
            if let AnnotationEditorEffect::Query {
                date, generation, ..
            } = self.state.annotations.load_if_needed()
            {
                self.state.annotations.apply_loaded(
                    generation,
                    date,
                    Ok(fixture_annotations_response(day_start)),
                );
            }
        }
        self.preview_scroll = preview_scroll;
        self.live = Some(crate::app::shell::live::LivePage {
            link: None,
            generation: Default::default(),
            request: None,
            actions: Default::default(),
            indicator: if scenario == Some(TodayPreviewState::Refreshing) {
                crate::app::shell::live::Indicator::Visible
            } else {
                crate::app::shell::live::Indicator::Hidden
            },
            timer: None,
            load_task: None,
            resume_task: None,
            snapshot: StateSnapshot {
                ui_resident: wire::settings::ResidentEnabled::Disabled,
                logical_date: today,
                timed_policies: Default::default(),
                foreground: None,
                recording: stop_reason.is_none(),
                stop_reason,
                browser_streams: Vec::new(),
                ui_language: if shell_formatter.language()
                    == quartz_i18n::Language::SimplifiedChinese
                {
                    wire::state::UiLanguage::SimplifiedChinese
                } else {
                    wire::state::UiLanguage::English
                },
                locale: Some(LocaleSettings {
                    hour_cycle: wire::state::HourCycle::H24,
                    first_day_of_week,
                }),
            },
            phase: if scenario == Some(TodayPreviewState::Loading) {
                LoadPhase::Loading
            } else if scenario == Some(TodayPreviewState::Refreshing) {
                LoadPhase::Refreshing
            } else {
                LoadPhase::Ready
            },
            failure: (scenario == Some(TodayPreviewState::QueryFailed))
                .then_some(LoadDataError::InvalidData),
        });
        self.preview = Some(PreviewDay {
            timeline_overlay,
            last_selection: None,
            last_menu: None,
        });
        cx.notify();
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn selected_date(&self) -> quartz_schema::topic::LocalDate {
        self.state.day.date()
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn preview_tooltip(
        &mut self,
        segment: crate::model::SegmentId,
        position: gpui_kit::Point<gpui_kit::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.state.timeline.preview_hover(crate::app::shell::Hover {
            target: crate::app::shell::HoverTarget::Segment(segment),
            position,
        });
        cx.notify();
    }
}
