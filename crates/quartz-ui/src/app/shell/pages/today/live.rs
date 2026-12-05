use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::{Frame, RangeChoice, pages::today::TodayScreen},
        widgets::{
            ButtonContent, ChipTone, EmptyOptions, InfoBarOptions, InfoBarStyle, RampExt as _,
            RingSize, RingTone, Widgets,
        },
    },
    format::Msg,
    link::{DayGeneration, DayLoad, DayRequest, DayView, Link, LoadDataError},
    model::{Day, DaySource, TimeOfDay},
};
use gpui_kit::{
    AnyElement, Canvas, Context, IntoElement as _, ParentElement as _, Styled as _,
    assets::IconName, canvas, div, px,
};
use quartz_schema::{state::StateSnapshot, status::StopReason};

use crate::app::shell::live::*;

impl TodayScreen {
    pub(super) fn day_snapshot(&self) -> Option<&StateSnapshot> {
        self.live.as_ref().map(|live| &live.snapshot)
    }
    fn load_phase(&self) -> Option<LoadPhase> {
        self.live.as_ref().map(|live| live.phase)
    }
    fn day_failure(&self) -> Option<&LoadDataError> {
        self.live.as_ref().and_then(|live| live.failure.as_ref())
    }
    pub(super) fn clock_label(&self, time: TimeOfDay, cx: &gpui_kit::App) -> String {
        let Some(local) = self.state.day.local_clock(time) else {
            return time.to_string();
        };
        self.format_local_clock(local, cx)
    }
    pub(super) fn clock_utc(&self, utc: i64, cx: &gpui_kit::App) -> String {
        let shell_formatter = self.context.env.read(cx).formatter;

        let local = self
            .state
            .day
            .local_clock_at(utc)
            .expect("loaded details have core time zone context");
        if local.second() == 0 && local.millisecond() == 0 {
            return self.format_local_clock(local, cx);
        }
        let seconds = if local.millisecond() == 0 {
            format!("{:02}", local.second())
        } else {
            format!("{:02}.{:03}", local.second(), local.millisecond())
        };
        match self
            .live
            .as_ref()
            .and_then(|live| live.snapshot.locale)
            .map(|locale| locale.hour_cycle)
        {
            Some(quartz_schema::state::HourCycle::H12) => {
                let hour = local.hour();
                shell_formatter.text_with(
                    Msg::DetailsClockTwelve,
                    &[
                        crate::format::Arg::Hours
                            .with(&if hour % 12 == 0 { 12 } else { hour % 12 }.to_string()),
                        crate::format::Arg::Minutes.with(&format!("{:02}", local.minute())),
                        crate::format::Arg::Value.with(&seconds),
                        crate::format::Arg::Name.with(&shell_formatter.text(if hour < 12 {
                            Msg::ClockMorning
                        } else {
                            Msg::ClockAfternoon
                        })),
                    ],
                )
            }
            Some(quartz_schema::state::HourCycle::H24) | None => {
                format!("{:02}:{:02}:{seconds}", local.hour(), local.minute())
            }
        }
    }
    fn format_local_clock(&self, local: jiff::civil::Time, cx: &gpui_kit::App) -> String {
        format_local_clock(
            self.context.env.read(cx).formatter,
            self.live
                .as_ref()
                .and_then(|live| live.snapshot.locale)
                .map(|locale| locale.hour_cycle),
            local,
        )
    }
    pub(super) fn connect(&mut self, link: Link, snapshot: StateSnapshot, cx: &mut Context<Self>) {
        self.app_icons
            .update(cx, |icons, _| icons.link = Some(link.clone()));
        self.state.reset_navigation();
        self.state.day = Day::empty(snapshot.logical_date);
        self.state.timeline.set_range(RangeChoice::FullDay);
        self.live = Some(LivePage {
            link: Some(link),
            snapshot,
            generation: DayGeneration::default(),
            phase: LoadPhase::Loading,
            failure: None,
            request: None,
            actions: ActionWrites::default(),
            indicator: Indicator::Hidden,
            timer: None,
            load_task: None,
            resume_task: None,
        });
        cx.notify();
    }
    pub(super) fn state_changed(&mut self, snapshot: StateSnapshot, cx: &mut Context<Self>) {
        let follow = self.live.as_ref().is_some_and(|live| {
            (self.state.day.date() == live.snapshot.logical_date
                && snapshot.logical_date != live.snapshot.logical_date)
                || self.state.day.date() > snapshot.logical_date
        });
        let recovered = self
            .live
            .as_ref()
            .is_some_and(|live| !live.snapshot.recording && snapshot.recording);
        if follow {
            self.cancel_details(cx);
            self.state.reset_navigation();
        }
        if let Some(live) = &mut self.live {
            live.snapshot = snapshot;
            live.observe_recording();
            if follow {
                live.change_date();
                self.state.timeline.set_range(RangeChoice::FullDay);
                self.state.day = Day::empty(live.snapshot.logical_date);
                live.request = None;
                live.generation = live.generation.next();
                live.phase = LoadPhase::Loading;
                live.failure = None;
                live.timer = None;
                live.indicator = Indicator::Hidden;
            }
        }
        if follow {
            self.on_live_day_context_changed(None, cx);
            self.on_rules_mutated(cx);
        }
        if recovered && !follow {
            self.retry_day(cx);
        }
        cx.notify();
    }
    /// Cancels UI-only timers, drops in-flight tasks, and clears cached day-request state before
    /// hiding the resident window so nothing polls or renders while hidden and re-showing reloads
    /// fresh data.
    pub(super) fn prepare_hide(&mut self) {
        self.state.reset_navigation();
        self.state.timeline.clear_selected_range();
        self.state.details = None;

        self.state.detail_generation = self.state.detail_generation.next();
        if let Some(live) = &mut self.live {
            live.timer = None;
            live.indicator = Indicator::Hidden;
            live.load_task = None;
            live.resume_task = None;
            live.request = None;
            live.generation = live.generation.next();
            if live.phase == LoadPhase::Refreshing {
                live.phase = LoadPhase::Ready;
            }
        }
    }
    /// Reloads the active page after a hidden resident window becomes visible again.
    pub(super) fn on_shown(&mut self, cx: &mut Context<Self>) {
        let shell_panel = self.context.nav.read(cx).panel;

        if matches!(self.state.day.source(), DaySource::Live(_))
            && shell_panel == Some(crate::app::shell::side_panel::SidePanel::Annotation)
        {
            self.on_annotations_day_changed(self.state.day.date(), cx);
        }
        cx.notify();
    }
    pub(crate) fn day_loading(&mut self, generation: DayGeneration, cx: &mut Context<Self>) {
        let Some(live) = &mut self.live else {
            return;
        };
        if !live.generation.accepts(generation) {
            return;
        }
        live.failure = None;
        if matches!(self.state.day.source(), DaySource::Live(_)) {
            live.phase = LoadPhase::Refreshing;
            let delay = cx
                .background_executor()
                .timer(crate::link::REFRESH_INDICATOR_DELAY);
            live.timer = Some(cx.spawn(async move |this, cx| {
                delay.await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(live) = &mut this.live
                        && live.generation == generation
                        && live.phase == LoadPhase::Refreshing
                    {
                        live.indicator = Indicator::Visible;
                        cx.notify();
                    }
                });
            }));
        } else {
            live.phase = LoadPhase::Loading;
        }
        cx.notify();
    }
    pub(crate) fn day_loaded(
        &mut self,
        generation: DayGeneration,
        result: Result<crate::link::DayData, LoadDataError>,
        cx: &mut Context<Self>,
    ) {
        let Some(live) = &mut self.live else {
            return;
        };
        if !live.generation.accepts(generation) {
            return;
        }
        live.timer = None;
        live.indicator = Indicator::Hidden;
        let loaded_context = match result
            .and_then(|data| Day::from_protocol(data).map_err(|_| LoadDataError::InvalidData))
        {
            Ok(day) => {
                if matches!(self.state.day.source(), DaySource::Loading) {
                    self.state.timeline.set_range(RangeChoice::Activity);
                }
                live.actions.reconcile(&day);
                let context = day.live_time_context();
                self.state.day = day;
                self.state.timeline.invalidate_day_derived_state();
                live.phase = LoadPhase::Ready;
                live.failure = None;
                context
            }
            Err(error) => {
                live.failure = Some(error);
                live.phase = LoadPhase::Ready;
                None
            }
        };
        if let Some(context) = loaded_context {
            self.on_live_day_context_changed(Some(context), cx);
        }
        cx.notify();
    }
    fn load_request(&mut self, request: DayRequest, mode: DayLoad, cx: &mut Context<Self>) {
        let Some(live) = &mut self.live else {
            return;
        };
        live.generation = live.generation.next();
        live.request = Some(request);
        let generation = live.generation;
        let Some(link) = live.link.clone() else {
            return;
        };
        self.day_loading(generation, cx);
        let task = cx.spawn(async move |this, cx| {
            if let Err(source) = link.load_day(request, generation, mode).await {
                let _ = this.update(cx, |this, cx| {
                    this.day_loaded(generation, Err(LoadDataError::Request { source }), cx)
                });
            }
        });
        if let Some(live) = &mut self.live {
            live.load_task = Some(task);
        }
    }
    pub(super) fn observe_plot(
        &mut self,
        origin_x: f32,
        logical: f32,
        scale: f32,
        cx: &mut Context<Self>,
    ) {
        self.state.timeline.observe_plot_bounds(origin_x, logical);
        let Some(live) = &self.live else {
            return;
        };
        let Ok(physical_width) = DayRequest::physical_width(logical, scale) else {
            return;
        };
        let view = match self.state.day.source() {
            DaySource::Live(_) if self.state.timeline.range() != RangeChoice::FullDay => {
                DayView::Range(
                    self.state
                        .day
                        .utc_range(self.state.timeline.view(&self.state.day).span())
                        .expect("live day has UTC bounds"),
                )
            }
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => DayView::WholeDay,
            DaySource::Loading | DaySource::Live(_) => DayView::WholeDay,
        };
        let request = DayRequest {
            date: self.state.day.date(),
            view,
            physical_width,
        };
        if live.request == Some(request) {
            return;
        }
        let mode = if live.request.is_none() {
            DayLoad::Immediate
        } else {
            DayLoad::Settled
        };
        self.load_request(request, mode, cx);
    }

    pub(super) fn retry_day(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = self.live.as_ref().and_then(|live| live.request) {
            self.load_request(request, DayLoad::Immediate, cx);
        }
    }
    pub(super) fn select_date(
        &mut self,
        date: quartz_schema::topic::LocalDate,
        cx: &mut Context<Self>,
    ) {
        let Some(live) = &mut self.live else {
            return;
        };
        if date > live.snapshot.logical_date || date == self.state.day.date() {
            return;
        }
        self.state.reset_navigation();
        self.state.timeline.clear_selected_range();
        let previous = live.request;
        live.generation = live.generation.next();
        live.change_date();
        live.failure = None;
        live.phase = LoadPhase::Loading;
        live.request = None;
        live.timer = None;
        live.indicator = Indicator::Hidden;
        self.state.day = Day::empty(date);
        self.cancel_details(cx);
        self.on_live_day_context_changed(None, cx);
        self.state.timeline.set_range(RangeChoice::FullDay);
        if let Some(mut request) = previous {
            request.date = date;
            request.view = DayView::WholeDay;
            self.load_request(request, DayLoad::Immediate, cx);
        }
        cx.notify();
    }
    pub(super) fn stop_bar(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Option<AnyElement> {
        let shell_formatter = self.context.env.read(cx).formatter;

        let snapshot = self.day_snapshot()?;
        if snapshot.recording {
            return None;
        }
        let reason = snapshot.stop_reason?;
        let critical = reason == StopReason::PersistenceFailed;
        let title = shell_formatter.text(if critical {
            Msg::TodayWriteFailedTitle
        } else if reason == StopReason::Paused {
            Msg::StopPaused
        } else {
            Msg::StopTitle
        });
        let message = shell_formatter.text(if critical {
            Msg::TodayWriteFailedBody
        } else if reason == StopReason::Paused {
            Msg::TodayPausedBody
        } else {
            stop_reason_msg(reason)
        });
        let message = if reason == StopReason::Paused && self.live.is_none() {
            shell_formatter.text_with(
                Msg::TodayPausedScheduled,
                &[crate::format::Arg::Value.with("15:30")],
            )
        } else {
            message
        };
        let actions = (reason == StopReason::Paused).then(|| {
            ui.button(
                "resume-recording",
                Density::Compact,
                ButtonContent::DesignIconLabel(
                    crate::app::icons::DesignIcon::Play,
                    shell_formatter.text(Msg::Resume),
                ),
            )
            .on_click(cx.listener(|this, _, _, cx| this.resume(cx)))
            .into_any_element()
        });
        Some(
            ui.info_bar(
                InfoBarOptions {
                    style: if critical {
                        InfoBarStyle::Critical
                    } else {
                        InfoBarStyle::Neutral
                    },
                    title: Some(&title),
                    body: &message,
                    code: None,
                    page: true,
                },
                actions,
                None,
            )
            .into_any_element(),
        )
    }
    fn resume(&mut self, cx: &mut Context<Self>) {
        let Some(live) = &mut self.live else {
            return;
        };
        live.begin_resume();
        let Some(link) = live.link.clone() else {
            return;
        };
        let date = self.state.day.date();
        cx.notify();
        let task = cx.spawn(async move |this, cx| {
            let result = link
                .request(quartz_schema::timed::TrackingResumeRequest {})
                .await
                .map(|_| ());
            let _ = this.update(cx, |this, cx| {
                if this.state.day.date() != date {
                    return;
                }
                if let Some(live) = &mut this.live {
                    live.finish_resume(result);
                }
                cx.notify();
            });
        });
        if let Some(live) = &mut self.live {
            live.resume_task = Some(task);
        }
    }
    pub(super) fn action_notice(&self, ui: &Widgets<'_>, cx: &gpui_kit::App) -> Option<AnyElement> {
        let shell_formatter = self.context.env.read(cx).formatter;

        let failure = self.live.as_ref()?.actions.failure.as_ref()?;
        Some(
            ui.card()
                .p(ui.metrics.space.l)
                .flex()
                .flex_col()
                .gap(ui.metrics.space.xs)
                .ramp(ui, Ramp::Body)
                .child(failure.action.message(shell_formatter))
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .font(ui.mono_font())
                        .text_color(ui.palette.text_secondary)
                        .child(failure.error.code().to_string()),
                )
                .into_any_element(),
        )
    }
    pub(super) fn live_notice(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let shell_formatter = self.context.env.read(cx).formatter;

        if let Some(error) = self.day_failure() {
            let title = shell_formatter.text(Msg::DayFailedTitle);
            let message = shell_formatter.text(if error.is_busy() {
                Msg::DayBusy
            } else {
                Msg::DayFailedMessage
            });
            let code = error.code().to_string();
            return Some(
                ui.info_bar(
                    InfoBarOptions {
                        style: InfoBarStyle::Critical,
                        title: Some(&title),
                        body: &message,
                        code: Some(&code),
                        page: true,
                    },
                    Some(
                        ui.button(
                            "retry-day",
                            Density::Compact,
                            ButtonContent::Label(shell_formatter.text(Msg::RetryDay)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.retry_day(cx)))
                        .into_any_element(),
                    ),
                    None,
                )
                .into_any_element(),
            );
        }
        if self.load_phase() == Some(LoadPhase::Loading) {
            return Some(self.skeleton(ui, frame, cx));
        }
        let snapshot = self.day_snapshot()?;
        if self.state.day.summary().active.is_zero() && self.state.day.pending_ranges().is_empty() {
            let today = self.state.day.date() == snapshot.logical_date;
            let title = shell_formatter.text(if today {
                Msg::EmptyTodayTitle
            } else {
                Msg::EmptyPastTitle
            });
            let description = shell_formatter.text(if today {
                Msg::EmptyTodayMessage
            } else {
                Msg::EmptyPastMessage
            });
            let actions = if today {
                ui.chip(ChipTone::Success, "")
                    .child(
                        div()
                            .size(px(6.))
                            .rounded_full()
                            .bg(ui.palette.status_success),
                    )
                    .child(shell_formatter.text(Msg::LinkRecording))
                    .into_any_element()
            } else {
                ui.accent_button(
                    "empty-go-today",
                    Density::Standard,
                    ButtonContent::Label(shell_formatter.text(Msg::GoToday)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(snapshot) = this.day_snapshot() {
                        this.select_date(snapshot.logical_date, cx);
                    }
                }))
                .into_any_element()
            };
            return Some(
                ui.empty(
                    EmptyOptions {
                        title: &title,
                        description: Some(&description),
                        compact: false,
                    },
                    if today {
                        ui.design_icon(
                            crate::app::icons::DesignIcon::Bed,
                            Density::Standard,
                            ui.palette.text_secondary,
                        )
                    } else {
                        ui.icon(
                            IconName::Calendar,
                            Density::Standard,
                            ui.palette.text_secondary,
                        )
                    },
                    Some(actions),
                )
                .into_any_element(),
            );
        }
        None
    }

    fn skeleton(&self, ui: &Widgets<'_>, _frame: &Frame<'_>, cx: &Context<Self>) -> AnyElement {
        let stats = div()
            .flex()
            .flex_wrap()
            .gap(ui.metrics.space.l)
            .children((0..6).map(|_| {
                div()
                    .flex_1()
                    .min_w(px(126.))
                    .flex()
                    .flex_col()
                    .gap(ui.metrics.space.s)
                    .child(ui.skeleton(px(72.), px(14.)))
                    .child(ui.skeleton(px(110.), px(32.)))
            }));
        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.xl)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(ui.metrics.space.m)
                    .child(stats)
                    .child(
                        ui.skeleton_block(crate::app::widgets::SkeletonTone::Strong)
                            .h(px(16.))
                            .w_full(),
                    )
                    .child(ui.skeleton(px(280.), px(14.))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(ui.metrics.space.m)
                    .child(ui.skeleton(px(96.), px(24.)))
                    .child(
                        ui.skeleton_block(crate::app::widgets::SkeletonTone::Strong)
                            .h(px(28.))
                            .w_full(),
                    )
                    .children((0..5).map(|_| {
                        div()
                            .flex()
                            .gap(ui.metrics.space.m)
                            .child(ui.skeleton(px(132.), px(12.)))
                            .child(
                                ui.skeleton_block(crate::app::widgets::SkeletonTone::Subtle)
                                    .h(px(16.))
                                    .flex_1(),
                            )
                    }))
                    .child(measure_plot(cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(ui.metrics.space.m)
                    .child(ui.skeleton(px(96.), px(24.)))
                    .child(
                        ui.skeleton_block(crate::app::widgets::SkeletonTone::Strong)
                            .h(px(140.))
                            .w_full(),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(ui.metrics.space.m)
                    .children((0..2).map(|_| {
                        ui.skeleton_block(crate::app::widgets::SkeletonTone::Strong)
                            .h(px(220.))
                            .flex_1()
                    })),
            )
            .into_any_element()
    }

    pub(super) fn refresh_indicator(
        &self,
        ui: &Widgets<'_>,
        cx: &gpui_kit::App,
    ) -> Option<AnyElement> {
        let shell_formatter = self.context.env.read(cx).formatter;

        let visible = self
            .live
            .as_ref()
            .is_some_and(|live| live.indicator == Indicator::Visible);
        visible.then(|| {
            div()
                .flex()
                .items_center()
                .gap(ui.metrics.space.xs)
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_secondary)
                .child(ui.ring(RingSize::Small, RingTone::Muted))
                .child(shell_formatter.text(Msg::DayUpdating))
                .into_any_element()
        })
    }
}

impl TodayScreen {
    pub(super) fn annotate(
        &mut self,
        action: crate::link::AwayAction,
        range: crate::model::PendingAwaySpan,
        cx: &mut Context<Self>,
    ) {
        let Some(range) = self.state.day.utc_range(range.span) else {
            return;
        };
        let Some(live) = &mut self.live else {
            return;
        };
        if live.actions.contains(range) {
            return;
        }
        let uuid = match quartz_schema::Uuid::new_v4() {
            Ok(uuid) => quartz_schema::annotations::AnnotationId(uuid),
            Err(error) => {
                tracing::warn!(%error, "could not create annotation identity");
                return;
            }
        };
        if live.actions.begin(range).is_err() {
            return;
        }
        cx.notify();
        let date = self.state.day.date();
        let request = action.request(range, uuid);
        let Some(link) = live.link.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = link.request(request).await.map(|_| ());
            let _ = this.update(cx, |this, cx| {
                let Some(live) = &mut this.live else {
                    return;
                };
                if this.state.day.date() != date {
                    live.actions.spans.retain(|write| write.range != range);
                    return;
                }
                let succeeded = result.is_ok();
                live.finish_annotation(&this.state.day, range, action, result);
                if succeeded {
                    this.on_annotations_day_changed(date, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

pub(super) fn measure_plot(cx: &Context<TodayScreen>) -> Canvas<()> {
    let entity = cx.entity();
    canvas(
        move |bounds, window, app| {
            let origin_x = f32::from(bounds.origin.x);
            let plot_y = bounds.origin.y;
            #[cfg(feature = "preview")]
            let origin_y = f32::from(plot_y);
            let width = f32::from(bounds.size.width);
            let scale = window.scale_factor();
            window.defer(app, move |_, app| {
                entity.update(app, |page, cx| {
                    page.state.timeline.observe_plot_y(plot_y);
                    page.observe_plot(origin_x, width, scale, cx);
                    #[cfg(feature = "preview")]
                    page.sync_preview_plot_overlays(origin_x, origin_y, width, cx);
                })
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}
pub(super) fn format_local_clock(
    shell_formatter: crate::format::Formatter,
    cycle: Option<quartz_schema::state::HourCycle>,
    local: jiff::civil::Time,
) -> String {
    match cycle {
        Some(quartz_schema::state::HourCycle::H12) => {
            let hour = local.hour();
            shell_formatter.text_with(
                Msg::ClockTwelve,
                &[
                    crate::format::Arg::Hours
                        .with(&if hour % 12 == 0 { 12 } else { hour % 12 }.to_string()),
                    crate::format::Arg::Minutes.with(&format!("{:02}", local.minute())),
                    crate::format::Arg::Name.with(&shell_formatter.text(if hour < 12 {
                        Msg::ClockMorning
                    } else {
                        Msg::ClockAfternoon
                    })),
                ],
            )
        }
        Some(quartz_schema::state::HourCycle::H24) | None => local.strftime("%H:%M").to_string(),
    }
}
