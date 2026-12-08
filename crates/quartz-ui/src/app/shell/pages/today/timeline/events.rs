use super::{TimelineDragMode, TimelineEffect, TimelineInput};
use crate::{
    app::shell::{DetailsSubject, HoverTarget, LaneMode, pages::today::TodayScreen},
    timeline_scale::ZoomStep,
};
use gpui_kit::{ClickEvent, Context, MouseMoveEvent, Pixels, Window};

impl TodayScreen {
    pub(in crate::app::shell::pages::today) fn today_clamp_now_utc_ms(&self) -> Option<i64> {
        super::clamp_now_utc_ms(&self.state.day, self.data.live.as_ref())
    }

    pub(in crate::app::shell::pages::today) fn start_pointer_gesture(
        &mut self,
        event: &gpui_kit::MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let closed_menu = self.state.timeline.dismiss_segment_menu();
        self.state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::Down(event));
        if closed_menu {
            cx.notify();
        }
    }

    pub(in crate::app::shell::pages::today) fn finish_timeline_up(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now_utc_ms = self.today_clamp_now_utc_ms();
        match self
            .state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::Up { now_utc_ms })
        {
            TimelineEffect::CreateRange(range) => {
                self.state.timeline.select_range(range);
                cx.notify();
            }
            TimelineEffect::Redraw => cx.notify(),
            TimelineEffect::None | TimelineEffect::Select(_) => {}
        }
    }

    pub(in crate::app::shell::pages::today) fn select_tile(
        &mut self,
        event: &ClickEvent,
        subject: DetailsSubject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now_utc_ms = self.today_clamp_now_utc_ms();
        match self.state.timeline.timeline_input(
            &self.state.day,
            TimelineInput::Activate {
                event,
                subject,
                now_utc_ms,
            },
        ) {
            TimelineEffect::Select(subject) => self.select(subject, window, cx),
            TimelineEffect::CreateRange(range) => {
                self.state.timeline.select_range(range);
                cx.notify();
            }
            TimelineEffect::Redraw => cx.notify(),
            TimelineEffect::None => {}
        }
        cx.stop_propagation();
    }

    pub(in crate::app::shell::pages::today) fn move_pointer_gesture(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        let pointer_changed = self
            .state
            .timeline
            .set_pointer_x(f32::from(event.position.x));
        let gesture_changed = self
            .state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::Move(event))
            == TimelineEffect::Redraw;
        if pointer_changed || gesture_changed {
            cx.notify();
        }
    }

    pub(in crate::app::shell::pages::today) fn clear_pointer_x(&mut self, cx: &mut Context<Self>) {
        if self.state.timeline.clear_pointer_x() {
            cx.notify();
        }
    }

    pub(in crate::app::shell::pages::today) fn set_drag_mode(
        &mut self,
        mode: TimelineDragMode,
        cx: &mut Context<Self>,
    ) {
        self.state.timeline.set_drag_mode(mode);
        cx.notify();
    }

    pub(in crate::app::shell::pages::today) fn zoom(
        &mut self,
        step: ZoomStep,
        cx: &mut Context<Self>,
    ) {
        self.state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::Zoom(step));
        cx.notify();
    }

    pub(in crate::app::shell::pages::today) fn zoom_at(
        &mut self,
        step: ZoomStep,
        anchor: f32,
        cx: &mut Context<Self>,
    ) {
        self.state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::ZoomAt { step, anchor });
        cx.notify();
    }

    pub(in crate::app::shell::pages::today) fn pan_by_pixels(
        &mut self,
        delta_px: f32,
        cx: &mut Context<Self>,
    ) {
        if self
            .state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::PanPixels(delta_px))
            == TimelineEffect::Redraw
        {
            cx.notify();
        }
    }

    pub(in crate::app::shell::pages::today) fn reset_zoom(&mut self, cx: &mut Context<Self>) {
        self.state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::ResetZoom);
        cx.notify();
    }

    pub(in crate::app::shell::pages::today) fn toggle_full_day(&mut self, cx: &mut Context<Self>) {
        self.state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::ToggleFullDay);
        cx.notify();
    }

    pub(in crate::app::shell::pages::today) fn set_lanes(
        &mut self,
        lanes: LaneMode,
        cx: &mut Context<Self>,
    ) {
        self.state.timeline.set_lanes(lanes);
        cx.notify();
    }

    pub(in crate::app::shell::pages::today) fn toggle_lanes_expanded(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.state.timeline.toggle_lanes_expanded();
        cx.notify();
    }

    pub(in crate::app::shell::pages::today) fn set_hovered_lane(
        &mut self,
        app: crate::model::AppId,
        cx: &mut Context<Self>,
    ) {
        if self.state.timeline.set_hovered_lane(app) {
            cx.notify();
        }
    }

    pub(in crate::app::shell::pages::today) fn clear_hovered_lane(
        &mut self,
        app: crate::model::AppId,
        cx: &mut Context<Self>,
    ) {
        if self.state.timeline.clear_hovered_lane(app) {
            cx.notify();
        }
    }

    pub(in crate::app::shell::pages::today) fn timeline_view(&self) -> super::TimelineView<'_> {
        super::TimelineView {
            canvas: &self.state.timeline,
            day: &self.state.day,
            context: &self.context,
            details: self.state.panels.details.as_ref(),
            annotations: &self.state.panels.annotations,
            live: self.data.live.as_ref(),
            categories: self.category_store(),
            app_icons: &self.app_icons,
        }
    }

    pub(in crate::app::shell::pages::today) fn sync_selection_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.today_clamp_now_utc_ms();
        self.state
            .timeline
            .sync_selection_inputs(&self.state.day, now, window, cx);
    }

    pub(in crate::app::shell::pages::today) fn update_selection_times(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let now = self.today_clamp_now_utc_ms();
        self.state
            .timeline
            .update_selection_times(&self.state.day, now, cx);
    }

    pub(in crate::app::shell::pages::today) fn sync_selection_summary(&mut self) {
        let now = self.today_clamp_now_utc_ms();
        self.state
            .timeline
            .sync_selection_summary(&self.state.day, now);
    }

    pub(in crate::app::shell) fn set_hover(
        &mut self,
        target: HoverTarget,
        position: gpui_kit::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.state.timeline.set_hover(target, position) {
            cx.notify();
        }
    }

    pub(in crate::app::shell) fn clear_hover(
        &mut self,
        target: HoverTarget,
        cx: &mut Context<Self>,
    ) {
        if self.state.timeline.clear_hover(target) {
            cx.notify();
        }
    }

    pub(in crate::app::shell) fn clear_pointer_hover(&mut self, cx: &mut Context<Self>) {
        self.state.timeline.clear_pointer_hover();
        cx.notify();
    }

    pub(in crate::app::shell) fn dismiss_timeline_transient(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let dismissed = self.state.dismiss_timeline_transient();
        if dismissed {
            cx.notify();
        }
        dismissed
    }
}
