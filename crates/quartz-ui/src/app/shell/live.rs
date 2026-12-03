//! Live Today state and intents. All I/O runs through the pipe thread.
use super::{AppShell, Frame, RangeChoice};
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{
            ButtonContent, ChipTone, EmptyOptions, InfoBarOptions, InfoBarStyle, RampExt as _,
            RingSize, RingTone, Widgets,
        },
    },
    format::{Formatter, Msg},
    link::{DayGeneration, DayLoad, DayRequest, DayView, Link, LoadDataError},
    model::{Day, DaySource, TimeOfDay},
};
use gpui_kit::{
    AnyElement, Canvas, Context, IntoElement as _, ParentElement as _, Styled as _, Task,
    assets::IconName, canvas, div, px,
};
use quartz_protocol::{state::StateSnapshot, status::StopReason};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadPhase {
    Loading,
    Ready,
    Refreshing,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Indicator {
    Hidden,
    Visible,
}
#[derive(Debug)]
pub(super) struct LivePage {
    pub(super) link: Link,
    pub snapshot: StateSnapshot,
    pub generation: DayGeneration,
    pub phase: LoadPhase,
    pub failure: Option<LoadDataError>,
    request: Option<DayRequest>,
    pub(super) actions: ActionWrites,
    indicator: Indicator,
    timer: Option<Task<()>>,
    load_task: Option<Task<()>>,
    resume_task: Option<Task<()>>,
}
impl LivePage {
    fn finish_annotation(
        &mut self,
        day: &Day,
        range: crate::link::UtcRange,
        action: crate::link::AwayAction,
        result: Result<(), crate::link::RequestCoreError>,
    ) {
        let succeeded = result.is_ok();
        self.actions.finish(range, action, result);
        if succeeded {
            self.actions.reconcile(day);
        }
    }
    fn clear_resume_failure(&mut self) {
        if self
            .actions
            .failure
            .as_ref()
            .is_some_and(|failure| matches!(failure.action, MutationAction::Resume))
        {
            self.actions.failure = None;
        }
    }
    fn begin_resume(&mut self) {
        self.resume_task = None;
        self.clear_resume_failure();
    }
    fn observe_recording(&mut self) {
        if self.snapshot.recording {
            self.resume_task = None;
            self.clear_resume_failure();
        }
    }
    fn change_date(&mut self) {
        self.actions.failure = None;
        self.load_task = None;
        self.resume_task = None;
    }
    fn finish_resume(&mut self, result: Result<(), crate::link::RequestCoreError>) {
        match result {
            Ok(()) => self.clear_resume_failure(),
            Err(_) if self.snapshot.recording => self.clear_resume_failure(),
            Err(source) => {
                self.actions.failure = Some(ActionFailure {
                    action: MutationAction::Resume,
                    error: source.into(),
                })
            }
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WritePhase {
    Writing,
    Submitted,
}
#[derive(Debug)]
struct SpanWrite {
    range: crate::link::UtcRange,
    phase: WritePhase,
}
#[derive(Debug, Clone, Copy)]
enum MutationAction {
    Away(crate::link::AwayAction),
    Resume,
}
impl MutationAction {
    fn message(self, formatter: Formatter) -> String {
        match self {
            Self::Resume => formatter.text(Msg::ResumeFailed),
            Self::Away(action) => formatter.text_with(
                Msg::AwayFailed,
                &[crate::format::Arg::Name.with(&formatter.text(match action {
                    crate::link::AwayAction::Rest => Msg::PendingRest,
                    crate::link::AwayAction::Meeting => Msg::PendingMeeting,
                    crate::link::AwayAction::Reading => Msg::PendingReading,
                    crate::link::AwayAction::Ignore => Msg::PendingDismiss,
                }))],
            ),
        }
    }
}
#[derive(Debug)]
struct ActionFailure {
    action: MutationAction,
    error: LoadDataError,
}
#[derive(Debug, Default)]
pub(super) struct ActionWrites {
    spans: Vec<SpanWrite>,
    failure: Option<ActionFailure>,
}
impl ActionWrites {
    pub(super) fn contains(&self, range: crate::link::UtcRange) -> bool {
        self.spans.iter().any(|write| write.range == range)
    }
    fn begin(&mut self, range: crate::link::UtcRange) -> Result<(), crate::link::RequestCoreError> {
        if self.contains(range) {
            return Err(crate::link::RequestCoreError::Busy);
        }
        self.spans.push(SpanWrite {
            range,
            phase: WritePhase::Writing,
        });
        self.failure = None;
        Ok(())
    }
    fn finish(
        &mut self,
        range: crate::link::UtcRange,
        action: crate::link::AwayAction,
        result: Result<(), crate::link::RequestCoreError>,
    ) {
        match result {
            Ok(()) => {
                if let Some(write) = self.spans.iter_mut().find(|write| write.range == range) {
                    write.phase = WritePhase::Submitted;
                }
            }
            Err(source) => {
                self.spans.retain(|write| write.range != range);
                self.failure = Some(ActionFailure {
                    action: MutationAction::Away(action),
                    error: source.into(),
                });
            }
        }
    }
    fn reconcile(&mut self, day: &Day) {
        self.spans.retain(|write| {
            write.phase == WritePhase::Writing
                || day
                    .pending_ranges()
                    .iter()
                    .any(|pending| day.utc_range(pending.span) == Some(write.range))
        });
    }
}
/// Maps a core [`StopReason`] to its localized status message key.
pub(super) const fn stop_reason_msg(reason: StopReason) -> Msg {
    match reason {
        StopReason::Starting => Msg::StopStarting,
        StopReason::PersistenceFailed => Msg::StopPersistence,
        StopReason::SessionUnavailable => Msg::StopSession,
        StopReason::CaptureGap => Msg::StopGap,
        StopReason::Locked => Msg::StopLocked,
        StopReason::Disconnected => Msg::StopDisconnected,
        StopReason::Suspended => Msg::StopSuspended,
        StopReason::Paused => Msg::StopPaused,
        StopReason::NoForeground => Msg::StopForeground,
        StopReason::Ended => Msg::StopEnded,
    }
}

impl AppShell {
    pub(super) fn day_snapshot(&self) -> Option<&StateSnapshot> {
        #[cfg(feature = "preview")]
        if let Some(preview) = &self.preview {
            return Some(&preview.snapshot);
        }
        self.live.as_ref().map(|live| &live.snapshot)
    }
    fn load_phase(&self) -> Option<LoadPhase> {
        #[cfg(feature = "preview")]
        if let Some(preview) = &self.preview {
            return Some(preview.phase);
        }
        self.live.as_ref().map(|live| live.phase)
    }
    fn day_failure(&self) -> Option<&LoadDataError> {
        #[cfg(feature = "preview")]
        if let Some(preview) = &self.preview {
            return preview.failure.as_ref();
        }
        self.live.as_ref().and_then(|live| live.failure.as_ref())
    }
    pub(super) fn clock_label(&self, time: TimeOfDay) -> String {
        let Some(local) = self.today_screen.day.local_clock(time) else {
            return time.to_string();
        };
        self.format_local_clock(local)
    }
    pub(super) fn clock_utc(&self, utc: i64) -> String {
        let local = self
            .today_screen
            .day
            .local_clock_at(utc)
            .expect("loaded details have core time zone context");
        if local.second() == 0 && local.millisecond() == 0 {
            return self.format_local_clock(local);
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
            Some(quartz_protocol::state::HourCycle::H12) => {
                let hour = local.hour();
                self.formatter.text_with(
                    Msg::DetailsClockTwelve,
                    &[
                        crate::format::Arg::Hours
                            .with(&if hour % 12 == 0 { 12 } else { hour % 12 }.to_string()),
                        crate::format::Arg::Minutes.with(&format!("{:02}", local.minute())),
                        crate::format::Arg::Value.with(&seconds),
                        crate::format::Arg::Name.with(&self.formatter.text(if hour < 12 {
                            Msg::ClockMorning
                        } else {
                            Msg::ClockAfternoon
                        })),
                    ],
                )
            }
            Some(quartz_protocol::state::HourCycle::H24) | None => {
                format!("{:02}:{:02}:{seconds}", local.hour(), local.minute())
            }
        }
    }
    fn format_local_clock(&self, local: jiff::civil::Time) -> String {
        match self
            .live
            .as_ref()
            .and_then(|live| live.snapshot.locale)
            .map(|locale| locale.hour_cycle)
        {
            Some(quartz_protocol::state::HourCycle::H12) => {
                let hour = local.hour();
                self.formatter.text_with(
                    Msg::ClockTwelve,
                    &[
                        crate::format::Arg::Hours
                            .with(&if hour % 12 == 0 { 12 } else { hour % 12 }.to_string()),
                        crate::format::Arg::Minutes.with(&format!("{:02}", local.minute())),
                        crate::format::Arg::Name.with(&self.formatter.text(if hour < 12 {
                            Msg::ClockMorning
                        } else {
                            Msg::ClockAfternoon
                        })),
                    ],
                )
            }
            Some(quartz_protocol::state::HourCycle::H24) | None => {
                local.strftime("%H:%M").to_string()
            }
        }
    }
    pub(crate) fn connect(&mut self, link: Link, snapshot: StateSnapshot, cx: &mut Context<Self>) {
        self.today_screen.day = Day::empty(snapshot.logical_date);
        self.today_screen.range = RangeChoice::FullDay;
        self.live = Some(LivePage {
            link,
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
        self.settings_screen.update(cx, |page, cx| {
            page.link = self.live.as_ref().map(|live| live.link.clone());
            page.load_selfreg_settings(cx);
        });
        if self.page == super::Page::Rules {
            self.open_rules_page(cx);
        }
        if self.page == super::Page::Week {
            self.open_week_page(cx);
        }
        if self.page == super::Page::Settings {
            self.settings_screen
                .update(cx, |page, cx| page.open_settings_page(cx));
        }
        cx.notify();
    }
    pub(crate) fn state_changed(
        &mut self,
        snapshot: StateSnapshot,
        formatter: Formatter,
        cx: &mut Context<Self>,
    ) {
        self.formatter = formatter;
        let previous_today = self.current_logical_today();
        let new_today = snapshot.logical_date;
        let first_weekday = snapshot
            .locale
            .map(|locale| crate::model::weekday_from_protocol(locale.first_day_of_week));
        let follow = self.live.as_ref().is_some_and(|live| {
            (self.today_screen.day.date() == live.snapshot.logical_date
                && snapshot.logical_date != live.snapshot.logical_date)
                || self.today_screen.day.date() > snapshot.logical_date
        });
        let recovered = self
            .live
            .as_ref()
            .is_some_and(|live| !live.snapshot.recording && snapshot.recording);
        if follow {
            self.cancel_details(cx);
        }
        let recording = snapshot.recording;
        let stop_reason = snapshot.stop_reason;
        self.settings_screen.update(cx, |page, cx| {
            page.settings
                .sync_browser_streams(&snapshot.browser_streams);
            cx.notify();
        });
        if let Some(live) = &mut self.live {
            live.snapshot = snapshot;
            live.observe_recording();
            if follow {
                live.change_date();
                self.today_screen.calendar = None;
                self.today_screen.hover = None;
                self.today_screen.pan = None;
                self.today_screen.range_select = None;
                self.today_screen.segment_menu = None;
                self.today_screen.range = RangeChoice::FullDay;
                self.today_screen.day = Day::empty(live.snapshot.logical_date);
                live.request = None;
                live.generation = live.generation.next();
                live.phase = LoadPhase::Loading;
                live.failure = None;
                live.timer = None;
                live.indicator = Indicator::Hidden;
            }
        }
        self.settings_screen.update(cx, |page, cx| {
            page.settings.sync_recording_state(recording, stop_reason);
            if previous_today != new_today {
                page.settings.on_logical_date_changed(new_today);
                page.settings_calendar = None;
            }
            cx.notify();
        });
        if follow {
            self.on_live_day_context_changed(None, cx);
            self.on_rules_mutated(cx);
        }
        self.on_week_snapshot_changed(previous_today, new_today, first_weekday, cx);
        if recovered && !follow {
            self.retry_day(cx);
        }
        cx.notify();
    }
    /// Cancels UI-only timers, drops in-flight tasks, and clears cached day-request state before
    /// hiding the resident window so nothing polls or renders while hidden and re-showing reloads
    /// fresh data.
    pub(crate) fn prepare_hide(&mut self, cx: &mut Context<Self>) {
        self.close_policy_panel();
        self.settings_screen.update(cx, |page, cx| {
            page.selfreg_settings.close_dialog();
            page.settings_calendar = None;
            cx.notify();
        });
        self.rules_screen.rule_editor_validate_task = None;
        self.rules_screen.rule_import_validate_task = None;
        self.rules_screen.unclassified_query_task = None;
        self.today_screen.calendar = None;
        self.today_screen.hover = None;
        self.today_screen.pan = None;
        self.today_screen.range_select = None;
        self.today_screen.selected_range = None;
        self.today_screen.segment_menu = None;
        self.today_screen.details = None;
        if matches!(
            self.side_panel,
            Some(
                super::side_panel::SidePanel::Details
                    | super::side_panel::SidePanel::SignalSourceCreate
            )
        ) {
            self.side_panel = None;
        }
        self.today_screen.detail_generation = self.today_screen.detail_generation.next();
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
    pub(crate) fn on_shown(&mut self, cx: &mut Context<Self>) {
        match self.page {
            super::Page::Today => {
                // `prepare_hide` cleared `live.request`, so the next Today frame's `measure_plot`
                // issues an immediate day reload and re-subscribes `Topic::Day`.
                if matches!(self.today_screen.day.source(), DaySource::Live(_))
                    && self.side_panel == Some(super::side_panel::SidePanel::Annotation)
                {
                    self.on_annotations_day_changed(self.today_screen.day.date(), cx);
                }
            }
            super::Page::Week => self.open_week_page(cx),
            super::Page::Rules => self.open_rules_page(cx),
            super::Page::SelfReg => self.open_selfreg_page(cx),
            super::Page::Settings => self
                .settings_screen
                .update(cx, |page, cx| page.open_settings_page(cx)),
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
        if matches!(self.today_screen.day.source(), DaySource::Live(_)) {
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
                if matches!(self.today_screen.day.source(), DaySource::Loading) {
                    self.today_screen.range = RangeChoice::Activity;
                }
                live.actions.reconcile(&day);
                let context = day.live_time_context();
                self.today_screen.day = day;
                self.today_screen.hover = None;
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
        let link = live.link.clone();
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
        self.today_screen.plot_origin_x = Some(origin_x);
        self.today_screen.plot_width = Some(logical);
        let Some(live) = &self.live else {
            return;
        };
        let Ok(physical_width) = DayRequest::physical_width(logical, scale) else {
            return;
        };
        let view = match self.today_screen.day.source() {
            DaySource::Live(_) if self.today_screen.range != RangeChoice::FullDay => {
                DayView::Range(
                    self.today_screen
                        .day
                        .utc_range(self.today_screen.view().span())
                        .expect("live day has UTC bounds"),
                )
            }
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => DayView::WholeDay,
            DaySource::Loading | DaySource::Live(_) => DayView::WholeDay,
        };
        let request = DayRequest {
            date: self.today_screen.day.date(),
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
    pub(super) fn measure_plot(&self, cx: &Context<Self>) -> Canvas<()> {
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
                    entity.update(app, |shell, cx| {
                        shell.today_screen.plot_origin_y = Some(plot_y);
                        shell.observe_plot(origin_x, width, scale, cx);
                        #[cfg(feature = "preview")]
                        shell.sync_preview_plot_overlays(origin_x, origin_y, width, cx);
                    })
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }
    pub(super) fn retry_day(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = self.live.as_ref().and_then(|live| live.request) {
            self.load_request(request, DayLoad::Immediate, cx);
        }
    }
    pub(super) fn select_date(
        &mut self,
        date: quartz_protocol::topic::LocalDate,
        cx: &mut Context<Self>,
    ) {
        let Some(live) = &mut self.live else {
            return;
        };
        if date > live.snapshot.logical_date || date == self.today_screen.day.date() {
            return;
        }
        self.today_screen.calendar = None;
        self.today_screen.pan = None;
        self.today_screen.range_select = None;
        self.today_screen.selected_range = None;
        self.today_screen.segment_menu = None;
        let previous = live.request;
        live.generation = live.generation.next();
        live.change_date();
        live.failure = None;
        live.phase = LoadPhase::Loading;
        live.request = None;
        live.timer = None;
        live.indicator = Indicator::Hidden;
        self.today_screen.day = Day::empty(date);
        self.today_screen.hover = None;
        self.cancel_details(cx);
        self.on_live_day_context_changed(None, cx);
        self.today_screen.range = RangeChoice::FullDay;
        if let Some(mut request) = previous {
            request.date = date;
            request.view = DayView::WholeDay;
            self.load_request(request, DayLoad::Immediate, cx);
        }
        cx.notify();
    }
    pub(super) fn stop_bar(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Option<AnyElement> {
        let snapshot = self.day_snapshot()?;
        if snapshot.recording {
            return None;
        }
        let reason = snapshot.stop_reason?;
        let critical = reason == StopReason::PersistenceFailed;
        let title = self.formatter.text(if critical {
            Msg::TodayWriteFailedTitle
        } else if reason == StopReason::Paused {
            Msg::StopPaused
        } else {
            Msg::StopTitle
        });
        let message = self.formatter.text(if critical {
            Msg::TodayWriteFailedBody
        } else if reason == StopReason::Paused {
            Msg::TodayPausedBody
        } else {
            stop_reason_msg(reason)
        });
        let message = if reason == StopReason::Paused && self.live.is_none() {
            self.formatter.text_with(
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
                    self.formatter.text(Msg::Resume),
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
        let link = live.link.clone();
        let date = self.today_screen.day.date();
        cx.notify();
        let task = cx.spawn(async move |this, cx| {
            let result = link
                .request(quartz_protocol::timed::TrackingResumeRequest {})
                .await
                .map(|_| ());
            let _ = this.update(cx, |this, cx| {
                if this.today_screen.day.date() != date {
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
    pub(super) fn action_notice(&self, ui: &Widgets<'_>) -> Option<AnyElement> {
        let failure = self.live.as_ref()?.actions.failure.as_ref()?;
        Some(
            ui.card()
                .p(ui.metrics.space.l)
                .flex()
                .flex_col()
                .gap(ui.metrics.space.xs)
                .ramp(ui, Ramp::Body)
                .child(failure.action.message(self.formatter))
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
        if let Some(error) = self.day_failure() {
            let title = self.formatter.text(Msg::DayFailedTitle);
            let message = self.formatter.text(if error.is_busy() {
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
                            ButtonContent::Label(self.formatter.text(Msg::RetryDay)),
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
        if self.today_screen.day.summary().active.is_zero()
            && self.today_screen.day.pending_ranges().is_empty()
        {
            let today = self.today_screen.day.date() == snapshot.logical_date;
            let title = self.formatter.text(if today {
                Msg::EmptyTodayTitle
            } else {
                Msg::EmptyPastTitle
            });
            let description = self.formatter.text(if today {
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
                    .child(self.formatter.text(Msg::LinkRecording))
                    .into_any_element()
            } else {
                ui.accent_button(
                    "empty-go-today",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::GoToday)),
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
                    .child(self.measure_plot(cx)),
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

    pub(super) fn refresh_indicator(&self, ui: &Widgets<'_>) -> Option<AnyElement> {
        let visible = self
            .live
            .as_ref()
            .is_some_and(|live| live.indicator == Indicator::Visible);
        #[cfg(feature = "preview")]
        let visible = visible
            || self
                .preview
                .as_ref()
                .is_some_and(|preview| preview.phase == LoadPhase::Refreshing);
        visible.then(|| {
            div()
                .flex()
                .items_center()
                .gap(ui.metrics.space.xs)
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_secondary)
                .child(ui.ring(RingSize::Small, RingTone::Muted))
                .child(self.formatter.text(Msg::DayUpdating))
                .into_any_element()
        })
    }
}

impl AppShell {
    pub(super) fn annotate(
        &mut self,
        action: crate::link::AwayAction,
        range: crate::model::PendingAwaySpan,
        cx: &mut Context<Self>,
    ) {
        let Some(range) = self.today_screen.day.utc_range(range.span) else {
            return;
        };
        let Some(live) = &mut self.live else {
            return;
        };
        if live.actions.contains(range) {
            return;
        }
        let uuid = match quartz_protocol::Uuid::new_v4() {
            Ok(uuid) => quartz_protocol::annotations::AnnotationId(uuid),
            Err(error) => {
                tracing::warn!(%error, "could not create annotation identity");
                return;
            }
        };
        if live.actions.begin(range).is_err() {
            return;
        }
        cx.notify();
        let date = self.today_screen.day.date();
        let request = action.request(range, uuid);
        let link = live.link.clone();
        cx.spawn(async move |this, cx| {
            let result = link.request(request).await.map(|_| ());
            let _ = this.update(cx, |this, cx| {
                let Some(live) = &mut this.live else {
                    return;
                };
                if this.today_screen.day.date() != date {
                    live.actions.spans.retain(|write| write.range != range);
                    return;
                }
                let succeeded = result.is_ok();
                live.finish_annotation(&this.today_screen.day, range, action, result);
                if succeeded {
                    this.on_annotations_day_changed(date, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::{AwayAction, RequestCoreError, UtcRange};

    fn page() -> LivePage {
        LivePage {
            link: Link::closed_for_test(),
            snapshot: StateSnapshot {
                logical_date: "1970-01-01".parse().expect("date"),
                foreground: None,
                recording: false,
                stop_reason: Some(StopReason::Paused),
                timed_policies: Default::default(),
                browser_streams: Vec::new(),
                ui_resident: quartz_protocol::settings::ResidentEnabled::Disabled,
                ui_language: quartz_protocol::state::UiLanguage::English,
                locale: None,
            },
            generation: DayGeneration::default(),
            phase: LoadPhase::Ready,
            failure: None,
            request: None,
            actions: ActionWrites::default(),
            indicator: Indicator::Hidden,
            timer: None,
            load_task: None,
            resume_task: None,
        }
    }
    #[test]
    fn resume_error_is_cleared_by_retry_success_and_recording_recovery() {
        let mut page = page();
        page.finish_resume(Err(RequestCoreError::Timeout));
        assert!(page.actions.failure.is_some());
        page.begin_resume();
        assert!(
            page.actions.failure.is_none(),
            "retry clears the previous Resume notice"
        );
        page.finish_resume(Err(RequestCoreError::Timeout));
        page.finish_resume(Ok(()));
        assert!(
            page.actions.failure.is_none(),
            "successful Resume clears the notice"
        );
        page.finish_resume(Err(RequestCoreError::Timeout));
        page.snapshot.recording = true;
        page.observe_recording();
        assert!(
            page.actions.failure.is_none(),
            "tray recovery clears Resume errors"
        );
    }
    #[test]
    fn date_change_clears_action_errors_and_late_success_reconciles_pending_spans() {
        let mut page = page();
        let range = UtcRange {
            start: 0,
            end: 900_000,
        };
        page.actions.begin(range).expect("submit");
        page.actions
            .finish(range, AwayAction::Rest, Err(RequestCoreError::Timeout));
        page.change_date();
        assert!(
            page.actions.failure.is_none(),
            "navigation and midnight follow clear notices"
        );
        page.actions.begin(range).expect("submit again");
        let updated_day = Day::empty(page.snapshot.logical_date);
        page.actions.reconcile(&updated_day);
        assert!(
            page.actions.contains(range),
            "the write is still in flight during day_loaded"
        );
        page.finish_annotation(&updated_day, range, AwayAction::Rest, Ok(()));
        assert!(
            !page.actions.contains(range),
            "late success observes the already refreshed day"
        );
    }

    #[test]
    fn away_submissions_guard_each_span_until_success_is_reflected_and_allow_failed_retries() {
        let first = UtcRange {
            start: 0,
            end: 900_000,
        };
        let second = UtcRange {
            start: 900_000,
            end: 1_800_000,
        };
        let mut writes = ActionWrites::default();
        writes.begin(first).expect("first write");
        assert!(matches!(writes.begin(first), Err(RequestCoreError::Busy)));
        writes
            .begin(second)
            .expect("another span remains independent");
        writes.finish(first, AwayAction::Rest, Ok(()));
        assert!(
            writes.begin(first).is_err(),
            "success still waits for refreshed data"
        );
        writes.finish(second, AwayAction::Meeting, Err(RequestCoreError::Timeout));
        assert!(!writes.contains(second));
        let failure = writes.failure.as_ref().expect("action failure");
        assert!(matches!(
            failure.action,
            MutationAction::Away(AwayAction::Meeting)
        ));
        assert_eq!(failure.error.code().as_str(), "timeout");
        writes.begin(second).expect("retry failed action");
        writes.reconcile(&Day::empty("1970-01-01".parse().expect("date")));
        assert!(!writes.contains(first));
        assert!(
            writes.contains(second),
            "a refresh cannot release a write still in flight"
        );
    }

    #[test]
    fn annotation_failure_preserves_ready_day_content_and_uses_its_own_notice() {
        let snapshot = StateSnapshot {
            logical_date: "1970-01-01".parse().expect("date"),
            foreground: None,
            recording: true,
            stop_reason: None,
            timed_policies: Default::default(),
            browser_streams: Vec::new(),
            ui_resident: quartz_protocol::settings::ResidentEnabled::Disabled,
            ui_language: quartz_protocol::state::UiLanguage::English,
            locale: None,
        };
        let mut live = LivePage {
            link: Link::closed_for_test(),
            snapshot,
            generation: DayGeneration::default(),
            phase: LoadPhase::Ready,
            failure: None,
            request: None,
            actions: ActionWrites::default(),
            indicator: Indicator::Hidden,
            timer: None,
            load_task: None,
            resume_task: None,
        };
        let range = UtcRange {
            start: 0,
            end: 900_000,
        };
        live.actions.begin(range).expect("submit");
        live.finish_annotation(
            &Day::empty(live.snapshot.logical_date),
            range,
            AwayAction::Rest,
            Err(RequestCoreError::Timeout),
        );
        assert_eq!(live.phase, LoadPhase::Ready);
        assert!(
            live.failure.is_none(),
            "day-load notice must not replace the loaded content"
        );
        assert!(live.actions.failure.is_some());
        assert!(
            !live.actions.contains(range),
            "failed actions can be retried"
        );
    }

    #[test]
    fn mutation_failures_name_the_action_instead_of_a_day_load_failure() {
        let formatter = Formatter::new(quartz_i18n::Language::English);
        assert_eq!(
            MutationAction::Resume.message(formatter),
            "Couldn’t resume recording. Try again."
        );
        assert!(
            MutationAction::Away(AwayAction::Rest)
                .message(formatter)
                .contains("Break")
        );
        let mut writes = ActionWrites::default();
        let range = UtcRange {
            start: 0,
            end: 900_000,
        };
        writes.begin(range).expect("write");
        writes.finish(range, AwayAction::Rest, Err(RequestCoreError::Timeout));
        assert!(writes.failure.is_some());
    }
}
