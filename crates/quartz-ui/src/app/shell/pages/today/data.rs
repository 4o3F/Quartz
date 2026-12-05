use super::{TodayScreen, timeline::TimelineCanvas};
use crate::request::{DayGeneration, LoadDataError};
use crate::{
    app::shell::{
        RangeChoice,
        live::{ActionWrites, Indicator, LivePage, LoadPhase},
    },
    link::{DayLoad, DayRequest, DayView, Link},
    model::{Day, DaySource, DayTimeContext},
};
use gpui_kit::Context;
use quartz_schema::state::StateSnapshot;

#[derive(Debug, Default)]
pub(super) struct TodayData {
    pub(super) live: Option<LivePage>,
}

#[derive(Debug)]
pub(super) enum DayUpdate {
    Ignored,
    Applied(Option<DayTimeContext>),
}

impl TodayData {
    pub(super) fn connect(&mut self, link: Link, snapshot: StateSnapshot) {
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
    }

    pub(super) fn prepare_hide(&mut self) {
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

    pub(super) fn day_loading(
        &mut self,
        day: &Day,
        generation: DayGeneration,
        cx: &mut Context<TodayScreen>,
    ) {
        let Some(live) = &mut self.live else {
            return;
        };
        if !live.generation.accepts(generation) {
            return;
        }
        live.failure = None;
        if matches!(day.source(), DaySource::Live(_)) {
            live.phase = LoadPhase::Refreshing;
            let delay = cx
                .background_executor()
                .timer(crate::link::REFRESH_INDICATOR_DELAY);
            live.timer = Some(cx.spawn(async move |this, cx| {
                delay.await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(live) = &mut this.data.live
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

    pub(super) fn day_loaded(
        &mut self,
        current_day: &mut Day,
        timeline: &mut TimelineCanvas,
        generation: DayGeneration,
        result: Result<crate::request::DayData, LoadDataError>,
    ) -> DayUpdate {
        let Some(live) = &mut self.live else {
            return DayUpdate::Ignored;
        };
        if !live.generation.accepts(generation) {
            return DayUpdate::Ignored;
        }
        live.timer = None;
        live.indicator = Indicator::Hidden;
        let loaded_context = match result
            .and_then(|data| Day::from_protocol(data).map_err(|_| LoadDataError::InvalidData))
        {
            Ok(day) => {
                if matches!(current_day.source(), DaySource::Loading) {
                    timeline.set_range(RangeChoice::Activity);
                }
                live.actions.reconcile(&day);
                let context = day.live_time_context();
                *current_day = day;
                timeline.invalidate_day_derived_state();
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
        DayUpdate::Applied(loaded_context)
    }

    pub(super) fn load_request(
        &mut self,
        day: &Day,
        request: DayRequest,
        mode: DayLoad,
        cx: &mut Context<TodayScreen>,
    ) {
        let Some(live) = &mut self.live else {
            return;
        };
        live.generation = live.generation.next();
        live.request = Some(request);
        let generation = live.generation;
        let Some(link) = live.link.clone() else {
            return;
        };
        self.day_loading(day, generation, cx);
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
        day: &Day,
        timeline: &mut TimelineCanvas,
        origin_x: f32,
        logical: f32,
        scale: f32,
        cx: &mut Context<TodayScreen>,
    ) {
        timeline.observe_plot_bounds(origin_x, logical);
        let Some(live) = &self.live else {
            return;
        };
        let Ok(physical_width) = DayRequest::physical_width(logical, scale) else {
            return;
        };
        let view = match day.source() {
            DaySource::Live(_) if timeline.range() != RangeChoice::FullDay => DayView::Range(
                day.utc_range(timeline.view(day).span())
                    .expect("live day has UTC bounds"),
            ),
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => DayView::WholeDay,
            DaySource::Loading | DaySource::Live(_) => DayView::WholeDay,
        };
        let request = DayRequest {
            date: day.date(),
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
        self.load_request(day, request, mode, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> TodayData {
        let mut data = TodayData::default();
        data.connect(
            Link::closed_for_test(),
            StateSnapshot {
                logical_date: "2026-12-04".parse().expect("date"),
                foreground: None,
                recording: false,
                stop_reason: Some(quartz_schema::status::StopReason::Paused),
                timed_policies: Default::default(),
                browser_streams: Vec::new(),
                ui_resident: quartz_schema::settings::ResidentEnabled::Disabled,
                ui_language: quartz_schema::state::UiLanguage::English,
                locale: None,
            },
        );
        data
    }

    #[test]
    fn stale_day_failure_preserves_the_current_refresh() {
        let mut data = data();
        let live = data.live.as_mut().expect("connected data");
        let stale = live.generation;
        live.generation = stale.next();
        live.phase = LoadPhase::Refreshing;
        live.indicator = Indicator::Visible;
        let mut day = Day::empty(live.snapshot.logical_date);
        let mut timeline = TimelineCanvas::new(RangeChoice::FullDay);

        assert!(matches!(
            data.day_loaded(
                &mut day,
                &mut timeline,
                stale,
                Err(LoadDataError::InvalidData)
            ),
            DayUpdate::Ignored
        ));
        let live = data.live.as_ref().expect("connected data");
        assert_eq!(live.phase, LoadPhase::Refreshing);
        assert_eq!(live.indicator, Indicator::Visible);
        assert!(live.failure.is_none());
    }

    #[test]
    fn current_day_failure_finishes_the_refresh_without_changing_the_day_or_view() {
        let mut data = data();
        let live = data.live.as_mut().expect("connected data");
        let generation = live.generation;
        live.phase = LoadPhase::Refreshing;
        live.indicator = Indicator::Visible;
        let date = live.snapshot.logical_date;
        let mut day = Day::empty(date);
        let mut timeline = TimelineCanvas::new(RangeChoice::FullDay);

        assert!(matches!(
            data.day_loaded(
                &mut day,
                &mut timeline,
                generation,
                Err(LoadDataError::InvalidData)
            ),
            DayUpdate::Applied(None)
        ));
        let live = data.live.as_ref().expect("connected data");
        assert_eq!(live.phase, LoadPhase::Ready);
        assert_eq!(live.indicator, Indicator::Hidden);
        assert!(matches!(live.failure, Some(LoadDataError::InvalidData)));
        assert_eq!(day.date(), date);
        assert_eq!(timeline.range(), RangeChoice::FullDay);
    }

    #[test]
    fn hiding_invalidates_the_request_and_rejects_its_late_response() {
        let mut data = data();
        let live = data.live.as_mut().expect("connected data");
        let generation = live.generation;
        let date = live.snapshot.logical_date;
        live.request = Some(DayRequest {
            date,
            view: DayView::WholeDay,
            physical_width: DayRequest::physical_width(400., 1.).expect("plot width"),
        });
        live.phase = LoadPhase::Refreshing;
        live.indicator = Indicator::Visible;

        data.prepare_hide();
        let live = data.live.as_ref().expect("connected data");
        assert_eq!(live.generation, generation.next());
        assert!(live.request.is_none());
        assert_eq!(live.phase, LoadPhase::Ready);
        assert_eq!(live.indicator, Indicator::Hidden);
        let mut day = Day::empty(date);
        let mut timeline = TimelineCanvas::new(RangeChoice::FullDay);
        assert!(matches!(
            data.day_loaded(
                &mut day,
                &mut timeline,
                generation,
                Err(LoadDataError::InvalidData)
            ),
            DayUpdate::Ignored
        ));
        assert!(
            data.live
                .as_ref()
                .expect("connected data")
                .failure
                .is_none()
        );
    }
}
