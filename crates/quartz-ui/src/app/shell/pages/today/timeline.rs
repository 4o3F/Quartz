//! The timeline: category main track, per-application swimlanes, axis, hover and selection
//! (07 section 4, 11 sections 3.4 and 5.3). The plot is built during prepaint of the frame from
//! the bounds the layout gave it, so blocks, ticks and labels are placed in logical pixels on
//! the physical pixel grid of that frame (see [`crate::timeline_scale`]); nothing lags a resize
//! and nothing is drawn empty first.
pub(in crate::app::shell) use super::category_menu::SegmentContextMenu;
use crate::format::categories::CategoryFormat;
mod events;
mod input;
mod plot;
mod tracks;

use gpui_kit::{
    AnyElement, AppContext as _, Canvas, ClickEvent, Context, Div, ElementId, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, MouseMoveEvent, ParentElement as _,
    PathBuilder, Pixels, Point, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    anchored,
    assets::IconName,
    canvas,
    component::{
        Sizable as _,
        input::{Input, InputEvent, InputState},
    },
    div, point,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    app::{
        icons::DesignIcon,
        measure::TextMeasure,
        metrics::{Density, Ramp},
        shell::{
            Frame, Hover, HoverTarget, LaneMode, RangeChoice,
            pages::today::{TodayScreen, screen::TodayLayerCx as LayerCx},
        },
        widgets::{ButtonContent, RampExt as _, Segment as SegmentedItem, Widgets},
    },
    format::{Arg, Msg, SourceText},
    layout::{ColumnRange, LABEL_COLUMN_MAX_WIDTH},
    model::{
        CategoryId, ClockAnomaly, DetailsSubject, EndpointRole, Lane, MainBlock, Segment,
        StateBlock, StateKind, TimeOfDay, TimeSpan, live_details::domain_label,
    },
    request::UtcRange,
    timeline_scale::{
        BuildPlotGridError, Interval, PixelPlacement, PlotGrid, RangeSelectGesture, RowTiles,
        ScaleFactor, TICK_LABEL_GAP, Tick, TickBudget, View, ZoomStep,
    },
};

/// The label column left of the plot: as wide as its widest label (11 section 5.6), within this
/// range; longer application names are ellipsized.
const LABEL_COLUMN_RANGE: ColumnRange = ColumnRange::new(72., LABEL_COLUMN_MAX_WIDTH);
/// Horizontal padding of block text; the label has to fit between the paddings.
const BLOCK_TEXT_PADDING: f32 = 6.;
/// Narrowest the hover tooltip gets (11 section 5.6).
const TOOLTIP_MIN_WIDTH: f32 = 200.;
/// Widest the hover tooltip gets before its text wraps (11 section 5.6).
const TOOLTIP_MAX_WIDTH: f32 = 320.;
/// Smallest height of a category chip; it grows with the text.
const CHIP_HEIGHT: f32 = 20.;
/// Border thickness of the active drag-selection band left and right rails (today-annotate.html).
const SELECTION_BAND_BORDER_WIDTH: f32 = 2.;
/// Default number of application swimlanes shown before collapsing overflow apps.
pub(super) const DEFAULT_VISIBLE_LANES: usize = 8;
#[derive(Debug)]
pub(in crate::app::shell) struct SelectionInputs {
    start: gpui_kit::Entity<InputState>,
    end: gpui_kit::Entity<InputState>,
    range: UtcRange,
    syncing: bool,
}

/// Pointer drag behavior on the timeline plot: pan by default or range-select (today-annotate.html).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(in crate::app::shell) enum TimelineDragMode {
    #[default]
    Pan,
    Select,
}

/// One timeline drag-mode option with its element id and localized label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DragModeOption {
    mode: TimelineDragMode,
    id: &'static str,
    label: Msg,
}

/// Drag-mode choices in display order (`Pan` default, `Select` for H14 range annotation).
const DRAG_MODES: [DragModeOption; 2] = [
    DragModeOption {
        mode: TimelineDragMode::Pan,
        id: "timeline-mode-pan",
        label: Msg::TimelineModePan,
    },
    DragModeOption {
        mode: TimelineDragMode::Select,
        id: "timeline-mode-select",
        label: Msg::TimelineModeSelect,
    },
];

/// Whether the pointer is over a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum BlockHover {
    Idle,
    Hovered,
}

/// What the plot derives from its bounds in the frame it is laid out: the pixel grid and the
/// ticks that fit.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PlotGeometry {
    width: f32,
    grid: PlotGrid,
    ticks: Vec<AxisTick>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct AxisTick {
    tick: Tick,
    label: String,
    width: f32,
}
impl PlotGeometry {
    pub(super) fn labels(&self) -> impl Iterator<Item = &AxisTick> {
        let mut previous_right: Option<f32> = None;
        self.ticks.iter().filter(move |tick| {
            let center = self.grid.snap(tick.tick.fraction);
            let left = center - tick.width / 2.;
            let right = center + tick.width / 2.;
            if !tick.tick.has_room_for_label(self.width, tick.width)
                || left < 0.
                || right > self.width
                || previous_right.is_some_and(|previous| left < previous + TICK_LABEL_GAP)
            {
                return false;
            }
            previous_right = Some(right);
            true
        })
    }

    pub(super) fn new(
        width: f32,
        scale: ScaleFactor,
        block_gap: f32,
        view: View,
        format: impl Fn(TimeOfDay) -> String,
        mut measure: impl FnMut(&str) -> f32,
    ) -> Result<Self, BuildPlotGridError> {
        let grid = PlotGrid::new(width, scale, block_gap)?;
        let mut budget = TickBudget::maximum();
        let mut widest: f32 = 0.;
        loop {
            let ticks: Vec<_> = view
                .ticks(budget)
                .into_iter()
                .map(|tick| {
                    let label = format(tick.time);
                    let width = measure(&label);
                    AxisTick { tick, label, width }
                })
                .collect();
            widest = ticks.iter().map(|tick| tick.width).fold(widest, f32::max);
            let fitted = TickBudget::fit(width, widest);
            if fitted == budget {
                return Ok(Self { width, grid, ticks });
            }
            budget = fitted;
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::app::shell) struct PanGesture {
    start_x: f32,
    view: View,
    motion: PanMotion,
}
/// One design-grid step distinguishes a drag from a click.
const PAN_DRAG_THRESHOLD: f32 = 4.;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PanMotion {
    Pressed,
    Dragged,
}
impl PanGesture {
    pub(super) fn new(start_x: f32, view: View) -> Self {
        Self {
            start_x,
            view,
            motion: PanMotion::Pressed,
        }
    }
    pub(super) fn move_to(&mut self, x: f32) -> Option<f32> {
        let delta = self.start_x - x;
        if delta.abs() >= PAN_DRAG_THRESHOLD {
            self.motion = PanMotion::Dragged;
        }
        (self.motion == PanMotion::Dragged).then_some(delta)
    }
    pub(super) fn panned_to(&mut self, x: f32, width: f32, bounds: TimeSpan) -> Option<View> {
        use num_traits::ToPrimitive as _;
        if width <= 0. {
            return None;
        }
        let offset = self.move_to(x)?;
        let delta = f64::from(offset)
            * self.view.span().duration().as_secs_f64()
            * f64::from(crate::model::MILLIS_PER_SECOND)
            / f64::from(width);
        Some(self.view.panned(delta.round().to_i64()?, bounds))
    }
    pub(super) fn selects(self) -> bool {
        self.motion == PanMotion::Pressed
    }
}

#[derive(Debug)]
pub(super) enum TimelineInput<'a> {
    Down(&'a gpui_kit::MouseDownEvent),
    Move(&'a MouseMoveEvent),
    Up {
        now_utc_ms: Option<i64>,
    },
    CancelDrag,
    Zoom(ZoomStep),
    ZoomAt {
        step: ZoomStep,
        anchor: f32,
    },
    PanPixels(f32),
    ResetZoom,
    ToggleFullDay,
    Activate {
        event: &'a ClickEvent,
        subject: DetailsSubject,
        now_utc_ms: Option<i64>,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TimelineEffect {
    None,
    Redraw,
    Select(DetailsSubject),
    CreateRange(UtcRange),
}

#[derive(Debug, Clone)]
pub(super) struct SelectionSummary {
    pub(super) range: UtcRange,
    pub(super) parts: Vec<(crate::model::CategoryName, std::time::Duration)>,
}

pub(super) struct TimelineCanvas {
    lanes: LaneMode,
    lanes_expanded: bool,
    hovered_lane: Option<crate::model::AppId>,
    range: RangeChoice,
    hover: Option<crate::app::shell::Hover>,
    pointer_x: Option<f32>,
    plot_origin_x: Option<f32>,
    plot_origin_y: Option<Pixels>,
    plot_width: Option<f32>,
    drag_mode: TimelineDragMode,
    pan: Option<PanGesture>,
    range_select: Option<RangeSelectGesture>,
    segment_menu: Option<SegmentContextMenu>,
    selected_range: Option<UtcRange>,
    selection_summary: Option<SelectionSummary>,
    selection_inputs: Option<SelectionInputs>,
}

/// Omits panel contents, which can include user labels, titles or drafts.
impl std::fmt::Debug for TimelineCanvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimelineCanvas").finish_non_exhaustive()
    }
}

pub(super) struct TimelineView<'a> {
    pub(super) canvas: &'a TimelineCanvas,
    pub(super) day: &'a crate::model::Day,
    pub(super) context: &'a crate::app::shell::shell_context::PageContext,
    pub(super) details: Option<&'a crate::app::shell::OpenDetails>,
    pub(super) annotations: &'a super::annotation_editor::AnnotationPanel,
    pub(super) live: Option<&'a crate::app::shell::live::LivePage>,
    pub(super) categories:
        &'a gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,
    pub(super) app_icons: &'a gpui_kit::Entity<crate::app::shell::app_icons::AppIcons>,
}

impl TimelineCanvas {
    pub(super) fn invalidate_day_derived_state(&mut self) {
        self.selection_summary = None;
        self.hover = None;
        self.hovered_lane = None;
        self.pointer_x = None;
    }
    pub(super) fn clear_pointer_hover(&mut self) {
        self.hover = None;
        self.hovered_lane = None;
        self.pointer_x = None;
    }
    pub(super) fn clear_drag(&mut self) {
        self.pan = None;
        self.range_select = None;
    }
    pub(super) fn clear_selected_range(&mut self) {
        self.selected_range = None;
    }
    pub(super) fn select_range(&mut self, range: UtcRange) {
        self.selected_range = Some(range);
    }
    pub(super) fn dismiss_segment_menu(&mut self) -> bool {
        self.segment_menu.take().is_some()
    }
    pub(super) fn open_classify_menu(
        &mut self,
        range: UtcRange,
        position: Point<Pixels>,
        rule: Option<crate::model::ClassificationRulePrefill>,
    ) {
        self.clear_pointer_hover();
        self.clear_drag();
        self.segment_menu = Some(SegmentContextMenu::new(range, position, rule));
    }
    pub(super) fn observe_plot_bounds(&mut self, origin: f32, width: f32) {
        self.plot_origin_x = Some(origin);
        self.plot_width = Some(width);
    }
    pub(super) fn observe_plot_y(&mut self, y: Pixels) {
        self.plot_origin_y = Some(y);
    }
    pub(super) fn suppresses_hover(&self) -> bool {
        self.segment_menu.is_some()
            || self
                .range_select
                .is_some_and(RangeSelectGesture::is_dragging)
    }
    #[cfg(any(test, feature = "preview"))]
    pub(super) fn preview_hover(&mut self, hover: crate::app::shell::Hover) {
        self.hover = Some(hover);
    }
    #[cfg(any(test, feature = "preview"))]
    pub(super) fn preview_segment_menu(&mut self, menu: SegmentContextMenu) {
        self.segment_menu = Some(menu);
    }
    #[cfg(feature = "preview")]
    pub(super) fn preview_drag_mode(&mut self, mode: TimelineDragMode) {
        self.drag_mode = mode;
    }

    pub(super) fn new(range: RangeChoice) -> Self {
        Self {
            lanes: LaneMode::Swimlanes,
            lanes_expanded: false,
            hovered_lane: None,
            range,
            hover: None,
            pointer_x: None,
            plot_origin_x: None,
            plot_origin_y: None,
            plot_width: None,
            drag_mode: TimelineDragMode::default(),
            pan: None,
            range_select: None,
            segment_menu: None,
            selected_range: None,
            selection_summary: None,
            selection_inputs: None,
        }
    }

    #[cfg(test)]
    pub(super) fn pan(&self) -> Option<PanGesture> {
        self.pan
    }
    pub(super) fn reset_navigation(&mut self) {
        self.selection_summary = None;
        self.hover = None;
        self.hovered_lane = None;
        self.pointer_x = None;
        self.lanes_expanded = false;
        self.pan = None;
        self.range_select = None;
        self.segment_menu = None;
    }
    pub(super) fn lanes(&self) -> LaneMode {
        self.lanes
    }
    pub(super) fn range(&self) -> RangeChoice {
        self.range
    }
    pub(super) fn set_range(&mut self, value: RangeChoice) {
        self.range = value;
    }
    #[cfg(test)]
    pub(super) fn hover(&self) -> Option<crate::app::shell::Hover> {
        self.hover
    }

    pub(super) fn plot_origin_x(&self) -> Option<f32> {
        self.plot_origin_x
    }

    pub(super) fn fraction_at_x(&self, x: f32) -> f32 {
        match (self.plot_origin_x, self.plot_width) {
            (Some(origin), Some(width)) if width > 0. => ((x - origin) / width).clamp(0., 1.),
            _ => 0.5,
        }
    }

    pub(super) fn set_pointer_x(&mut self, x: f32) -> bool {
        if self.pointer_x.is_none_or(|prev| (prev - x).abs() >= 0.5) {
            self.pointer_x = Some(x);
            return true;
        }
        false
    }

    pub(super) fn clear_pointer_x(&mut self) -> bool {
        self.pointer_x.take().is_some()
    }

    pub(super) fn pointer_x(&self) -> Option<f32> {
        self.pointer_x
    }

    pub(super) fn drag_mode(&self) -> TimelineDragMode {
        self.drag_mode
    }

    pub(super) fn is_panning(&self) -> bool {
        self.pan.is_some_and(|pan| !pan.selects())
    }

    pub(super) fn time_at_x(&self, day: &crate::model::Day, x: f32) -> Option<(f32, TimeOfDay)> {
        use num_traits::ToPrimitive as _;
        let origin = self.plot_origin_x?;
        let width = self.plot_width.filter(|w| *w > 0.)?;
        if x < origin || x > origin + width {
            return None;
        }
        let fraction = ((x - origin) / width).clamp(0., 1.);
        let span = self.view(day).span();
        let length = span.end().millis() - span.start().millis();
        let offset = (f64::from(length) * f64::from(fraction)).round().to_u32()?;
        let time = TimeOfDay::from_elapsed_millis(span.start().millis().saturating_add(offset));
        Some((fraction, time))
    }

    #[cfg(any(test, feature = "preview"))]
    pub(super) fn range_select(&self) -> Option<RangeSelectGesture> {
        self.range_select
    }
    #[cfg(any(test, feature = "preview"))]
    pub(super) fn set_range_select(&mut self, value: Option<RangeSelectGesture>) {
        self.range_select = value;
    }
    #[cfg(any(test, feature = "preview"))]
    pub(super) fn segment_menu(&self) -> Option<&SegmentContextMenu> {
        self.segment_menu.as_ref()
    }

    #[cfg(feature = "preview")]
    pub(super) fn selected_range(&self) -> Option<UtcRange> {
        self.selected_range
    }

    #[cfg(feature = "preview")]
    pub(super) fn set_selection_summary(&mut self, value: Option<SelectionSummary>) {
        self.selection_summary = value;
    }
    pub(in crate::app::shell::pages::today) fn current_selection(
        &self,
        day: &crate::model::Day,
        now: Option<i64>,
    ) -> Option<UtcRange> {
        self.range_select
            .and_then(|gesture| self.resolve_drag_selection(day, gesture, now))
            .or(self.selected_range)
    }
    pub(in crate::app::shell) fn set_hover(
        &mut self,
        target: HoverTarget,
        position: Point<Pixels>,
    ) -> bool {
        if self.hover.map(|hover| hover.target) != Some(target) {
            self.hover = Some(Hover { target, position });
            return true;
        }
        false
    }

    pub(in crate::app::shell) fn clear_hover(&mut self, target: HoverTarget) -> bool {
        if self.hover.map(|hover| hover.target) == Some(target) {
            self.hover = None;
            return true;
        }
        false
    }

    pub(in crate::app::shell) fn set_drag_mode(&mut self, mode: TimelineDragMode) {
        self.drag_mode = mode;
        self.selected_range = None;
        self.pan = None;
        self.range_select = None;
        self.hover = None;
    }

    pub(in crate::app::shell) fn set_lanes(&mut self, lanes: LaneMode) {
        self.lanes = lanes;
        self.lanes_expanded = false;
        self.hovered_lane = None;
        self.hover = None;
    }

    pub(super) fn toggle_lanes_expanded(&mut self) {
        self.lanes_expanded = !self.lanes_expanded;
        self.hovered_lane = None;
        self.hover = None;
    }

    pub(super) fn set_hovered_lane(&mut self, app: crate::model::AppId) -> bool {
        if self.hovered_lane != Some(app) {
            self.hovered_lane = Some(app);
            return true;
        }
        false
    }

    pub(super) fn clear_hovered_lane(&mut self, app: crate::model::AppId) -> bool {
        if self.hovered_lane == Some(app) {
            self.hovered_lane = None;
            return true;
        }
        false
    }

    pub(super) fn hovered_lane(&self) -> Option<crate::model::AppId> {
        self.hovered_lane
    }

    pub(super) fn hidden_lane_count(&self, day: &crate::model::Day) -> usize {
        if self.lanes == LaneMode::Swimlanes && !self.lanes_expanded {
            day.lanes().len().saturating_sub(DEFAULT_VISIBLE_LANES)
        } else {
            0
        }
    }

    pub(in crate::app::shell) fn visible_lanes<'a>(
        &self,
        day: &'a crate::model::Day,
    ) -> Vec<&'a Lane> {
        match self.lanes {
            LaneMode::Swimlanes if self.lanes_expanded => day.lanes().iter().collect(),
            LaneMode::Swimlanes => day.lanes().iter().take(DEFAULT_VISIBLE_LANES).collect(),
            LaneMode::CategoryOnly => Vec::new(),
        }
    }
}
impl TimelineCanvas {
    pub(super) fn dismiss_timeline_transient(&mut self, day: &crate::model::Day) -> bool {
        if self.selected_range.take().is_some() {
            return true;
        }
        if self.segment_menu.take().is_some() {
            return true;
        }
        if self.timeline_input(day, TimelineInput::CancelDrag) == TimelineEffect::Redraw {
            return true;
        }
        false
    }

    pub(in crate::app::shell) fn view(&self, day: &crate::model::Day) -> View {
        match self.range {
            RangeChoice::Activity => {
                #[cfg(any(test, feature = "preview"))]
                if matches!(day.source(), crate::app::shell::DaySource::Fixture) {
                    return View::activity(day.activity_range());
                }
                let full = day.full_span();
                let span = day
                    .activity_range()
                    .map(|span| {
                        let margin = crate::timeline_scale::ACTIVITY_MARGIN_MINUTES
                            * crate::model::SECONDS_PER_MINUTE
                            * crate::model::MILLIS_PER_SECOND;
                        TimeSpan::new(
                            TimeOfDay::from_elapsed_millis(
                                span.start().millis().saturating_sub(margin),
                            ),
                            TimeOfDay::from_elapsed_millis(
                                span.end()
                                    .millis()
                                    .saturating_add(margin)
                                    .min(full.end().millis()),
                            ),
                        )
                    })
                    .unwrap_or(full);
                View::new(span).expect("activity view is nonempty")
            }
            RangeChoice::FullDay => View::new(day.full_span()).expect("nonempty logical day"),
            RangeChoice::Zoomed(view) => view,
        }
    }

    pub(super) fn resolve_drag_selection(
        &self,
        day: &crate::model::Day,
        gesture: RangeSelectGesture,
        now_utc_ms: Option<i64>,
    ) -> Option<UtcRange> {
        let width = self.plot_width?;
        let origin_x = self.plot_origin_x.unwrap_or(0.);
        let ctx = day.live_time_context()?;
        gesture.resolve_range(origin_x, width, ctx.bounds, now_utc_ms)
    }

    pub(super) fn timeline_input(
        &mut self,
        day: &crate::model::Day,
        input: TimelineInput<'_>,
    ) -> TimelineEffect {
        match input {
            TimelineInput::Down(event) => {
                self.segment_menu = None;
                self.selected_range = None;
                let use_select = matches!(day.source(), crate::app::shell::DaySource::Live(_))
                    && (self.drag_mode == TimelineDragMode::Select || event.modifiers.shift);
                if use_select {
                    self.pan = None;
                    self.range_select = Some(RangeSelectGesture::new(
                        f32::from(event.position.x),
                        self.view(day),
                    ));
                } else {
                    self.range_select = None;
                    self.pan = Some(PanGesture::new(f32::from(event.position.x), self.view(day)));
                }
            }
            TimelineInput::Move(event) => {
                if event.pressed_button != Some(MouseButton::Left) {
                    let was_dragging = self
                        .range_select
                        .take()
                        .is_some_and(RangeSelectGesture::is_dragging);
                    self.pan = None;
                    return if was_dragging {
                        TimelineEffect::Redraw
                    } else {
                        TimelineEffect::None
                    };
                }
                if let Some(select) = &mut self.range_select {
                    if select.move_to(f32::from(event.position.x)) {
                        self.hover = None;
                        return TimelineEffect::Redraw;
                    }
                    return TimelineEffect::None;
                }
                let Some(width) = self.plot_width else {
                    return TimelineEffect::None;
                };
                let bounds = day.full_span();
                let Some(pan) = &mut self.pan else {
                    return TimelineEffect::None;
                };
                if let Some(view) = pan.panned_to(f32::from(event.position.x), width, bounds)
                    && view != self.view(day)
                {
                    self.range = RangeChoice::Zoomed(view);
                    self.hover = None;
                    return TimelineEffect::Redraw;
                }
            }
            TimelineInput::Up { now_utc_ms } => {
                self.pan = None;
                if let Some(select) = self.range_select.take()
                    && select.is_dragging()
                {
                    return self
                        .resolve_drag_selection(day, select, now_utc_ms)
                        .map_or(TimelineEffect::Redraw, TimelineEffect::CreateRange);
                }
            }
            TimelineInput::CancelDrag => {
                if let Some(select) = &mut self.range_select
                    && select.cancel()
                {
                    return TimelineEffect::Redraw;
                }
            }
            TimelineInput::Zoom(step) => {
                self.pan = None;
                self.range_select = None;
                self.selected_range = None;
                self.segment_menu = None;
                self.range =
                    RangeChoice::Zoomed(self.view(day).zoomed_within(step, day.full_span()));
                self.hover = None;
                return TimelineEffect::Redraw;
            }
            TimelineInput::ZoomAt { step, anchor } => {
                self.pan = None;
                self.range_select = None;
                self.selected_range = None;
                self.segment_menu = None;
                self.range = RangeChoice::Zoomed(self.view(day).zoomed_around(
                    step,
                    anchor,
                    day.full_span(),
                ));
                self.hover = None;
                return TimelineEffect::Redraw;
            }
            TimelineInput::PanPixels(delta_px) => {
                use num_traits::ToPrimitive as _;
                let Some(width) = self.plot_width.filter(|w| *w > 0.) else {
                    return TimelineEffect::None;
                };
                let current = self.view(day);
                let delta_ms = f64::from(delta_px)
                    * current.span().duration().as_secs_f64()
                    * f64::from(crate::model::MILLIS_PER_SECOND)
                    / f64::from(width);
                let Some(delta_ms) = delta_ms.round().to_i64() else {
                    return TimelineEffect::None;
                };
                let panned = current.panned(delta_ms, day.full_span());
                if panned != current {
                    self.pan = None;
                    self.range_select = None;
                    self.segment_menu = None;
                    self.range = RangeChoice::Zoomed(panned);
                    self.hover = None;
                    return TimelineEffect::Redraw;
                }
            }
            TimelineInput::ResetZoom => {
                self.pan = None;
                self.range_select = None;
                self.selected_range = None;
                self.segment_menu = None;
                self.range = RangeChoice::Activity;
                self.hover = None;
                return TimelineEffect::Redraw;
            }
            TimelineInput::ToggleFullDay => {
                self.pan = None;
                self.range_select = None;
                self.selected_range = None;
                self.segment_menu = None;
                self.range = match self.range {
                    RangeChoice::FullDay => RangeChoice::Activity,
                    RangeChoice::Activity | RangeChoice::Zoomed(_) => RangeChoice::FullDay,
                };
                self.hover = None;
                return TimelineEffect::Redraw;
            }
            TimelineInput::Activate {
                event,
                subject,
                now_utc_ms,
            } => {
                let pan = self.pan.take();
                let select = self.range_select.take();
                if event.is_keyboard() {
                    return TimelineEffect::Select(subject);
                }
                if let Some(select) = select {
                    if select.is_click() {
                        return TimelineEffect::Select(subject);
                    }
                    if select.is_dragging() {
                        return self
                            .resolve_drag_selection(day, select, now_utc_ms)
                            .map_or(TimelineEffect::Redraw, TimelineEffect::CreateRange);
                    }
                    return TimelineEffect::None;
                }
                if pan.is_none_or(PanGesture::selects) {
                    return TimelineEffect::Select(subject);
                }
            }
        }
        TimelineEffect::None
    }
}

impl TimelineView<'_> {
    /// The height of the main track row.
    pub(super) fn track_height(ui: &Widgets<'_>) -> Pixels {
        ui.height_for_text(
            ui.metrics.timeline.main_track_height + ui.metrics.space.xs,
            Ramp::Caption,
        )
    }

    /// The height of one lane row.
    pub(super) fn lane_height(ui: &Widgets<'_>) -> Pixels {
        ui.height_for_text(
            ui.metrics.timeline.lane_height - ui.metrics.space.xs,
            Ramp::Caption,
        )
    }

    /// The height of the axis row: the token or, when text has grown, the caption line and the
    /// space above it.
    pub(super) fn axis_height(ui: &Widgets<'_>) -> Pixels {
        ui.metrics
            .timeline
            .axis_height
            .max(ui.line_height(Ramp::Caption) + ui.metrics.space.xs)
    }

    /// Vertical offset of swimlane `index` from the top of the plot.
    pub(super) fn lane_row_top(ui: &Widgets<'_>, index: usize) -> Pixels {
        let sizes = &ui.metrics.timeline;
        let first_top = Self::axis_height(ui) + Self::track_height(ui) + sizes.lane_gap;
        let step = sizes.lane_gap + Self::lane_height(ui);
        std::iter::repeat_n(step, index).fold(first_top, |offset, row| offset + row)
    }

    /// Index of `app` in the currently visible swimlanes, if shown.
    pub(super) fn visible_lane_index(&self, app: crate::model::AppId) -> Option<usize> {
        self.canvas
            .visible_lanes(self.day)
            .iter()
            .position(|lane| lane.app == app)
    }

    /// The height of the plot box: the rows between the vertical plot padding.
    pub(super) fn plot_height(&self, ui: &Widgets<'_>) -> Pixels {
        let sizes = &ui.metrics.timeline;
        let lane_row = sizes.lane_gap + Self::lane_height(ui);
        let lane_rows = std::iter::repeat_n(lane_row, self.canvas.visible_lanes(self.day).len())
            .fold(px(0.), |total, row| total + row);
        2. * ui.metrics.space.xs + Self::track_height(ui) + lane_rows + Self::axis_height(ui)
    }

    pub(in crate::app::shell) fn render_timeline(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        cx: &mut Context<TodayScreen>,
    ) -> impl IntoElement {
        let label_width = self.label_column_width(ui, frame.measure, cx);
        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.m)
            .child(self.timeline_header(ui, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(ui.metrics.space.s)
                    .child(self.label_column(ui, label_width, cx))
                    .child(self.plot(ui, cx)),
            )
            .children(self.lane_overflow_toggle(ui, cx))
            .child(self.timeline_legend(ui, cx))
            .when(self.day.timeline_truncated(), |col| {
                let shell_formatter = self.context.env.read(cx).formatter;
                col.child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.status_caution)
                        .child(shell_formatter.text(Msg::TimelineTruncatedHint)),
                )
            })
            .children(self.selection_actions(ui, cx))
    }

    /// The width of the label column: the widest of the main track label and the lane labels
    /// (icon, gap and name).
    pub(in crate::app::shell) fn label_column_width(
        &self,
        ui: &Widgets<'_>,
        measure: &TextMeasure<'_>,
        cx: &gpui_kit::App,
    ) -> f32 {
        let shell_formatter = self.context.env.read(cx).formatter;

        let main = measure.width(&shell_formatter.text(Msg::TimelineMainTrack), Ramp::Caption);
        let icon = f32::from(ui.metrics.density(Density::Compact).icon_size)
            + f32::from(ui.metrics.space.s)
            + 2. * f32::from(ui.metrics.space.xs);
        let lanes =
            self.canvas.visible_lanes(self.day).into_iter().map(|lane| {
                icon + measure.width(&self.day.app(lane.app).short_name, Ramp::Caption)
            });
        LABEL_COLUMN_RANGE.select(std::iter::once(main).chain(lanes))
    }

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

    pub(in crate::app::shell) fn category_chip(
        &self,
        ui: &Widgets<'_>,
        id: CategoryId,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let category = self.day.category(id);
        div()
            .flex()
            .flex_row()
            .items_center()
            .self_start()
            .min_w(px(0.))
            .max_w_full()
            .gap(ui.metrics.space.s)
            .px(ui.metrics.space.s)
            .min_h(px(CHIP_HEIGHT))
            .rounded(ui.metrics.radius.control)
            .bg(ui.palette.fill_control_hover)
            .ramp(ui, Ramp::Caption)
            .child(ui.category_mark(
                ui.swatch(ui.palette.category(category.color)),
                category.color,
            ))
            .child(
                div()
                    .min_w(px(0.))
                    .whitespace_normal()
                    .child(shell_formatter.category_name(&category.name)),
            )
    }
}

impl TimelineView<'_> {
    fn today_clamp_now_utc_ms(&self) -> Option<i64> {
        clamp_now_utc_ms(self.day, self.live)
    }
    fn clock_label(&self, time: TimeOfDay, cx: &gpui_kit::App) -> String {
        let Some(local) = self.day.local_clock(time) else {
            return time.to_string();
        };
        super::live::format_local_clock(
            self.context.env.read(cx).formatter,
            self.live
                .and_then(|live| live.snapshot.locale)
                .map(|locale| locale.hour_cycle),
            local,
        )
    }
    fn application_icon(
        &self,
        ui: &Widgets<'_>,
        id: Option<quartz_schema::query::ApplicationId>,
        fallback: IconName,
        density: Density,
        color: Hsla,
        cx: &gpui_kit::App,
    ) -> Div {
        self.app_icons
            .read(cx)
            .application_icon(ui, id, fallback, density, color)
    }
}

pub(super) fn clamp_now_utc_ms(
    day: &crate::model::Day,
    live: Option<&crate::app::shell::live::LivePage>,
) -> Option<i64> {
    let live = live?;
    live.link.as_ref()?;
    (day.date() == live.snapshot.logical_date).then(|| jiff::Timestamp::now().as_millisecond())
}

/// Hit area of one timeline block or marker, placed in pixels of the plot. It blocks the mouse
/// from the tiles beneath it, so one click reaches one handler, but lets the wheel through. The painted body inside leaves a
/// background gap on its right (11 section 3.3); blocks have square corners so touching blocks
/// never leave notches.
fn edited_selection_range(
    ctx: &crate::model::DayTimeContext,
    start: &str,
    end: &str,
    now: Option<i64>,
) -> Option<UtcRange> {
    let start = ctx
        .parse_endpoint(
            start,
            EndpointRole::Start,
            crate::model::FoldChoice::Earlier,
        )
        .ok()?;
    let end = ctx
        .parse_endpoint(end, EndpointRole::End, crate::model::FoldChoice::Earlier)
        .ok()?;
    (start < end && now.is_none_or(|now| end <= now)).then_some(UtcRange { start, end })
}

fn tile(id: impl Into<ElementId>, block: PixelPlacement) -> Stateful<Div> {
    div()
        .id(id)
        .block_mouse_except_scroll()
        .flex()
        .absolute()
        .top(px(0.))
        .h_full()
        .left(px(block.left()))
        .w(px(block.width()))
}

/// Painted body of a block; the hover outline is an overlay so it never eats into narrow blocks.
fn block_body(ui: &Widgets<'_>, hover: BlockHover, block: PixelPlacement) -> Div {
    div()
        .relative()
        .flex_1()
        .h_full()
        .mr(px(block.gap()))
        .overflow_hidden()
        .when(hover == BlockHover::Hovered, |body| {
            body.child(
                div()
                    .absolute()
                    .size_full()
                    .border_1()
                    .border_color(ui.palette.text_primary),
            )
        })
}

/// Adds `label`, when there is one, as block text in `color`.
impl Widgets<'_> {
    pub(super) fn block_text(
        &self,
        body: Div,
        height: Pixels,
        label: Option<String>,
        color: Hsla,
    ) -> Div {
        body.when_some(label, |body, text| {
            body.child(self.block_label(height, text, color))
        })
    }
    pub(super) fn block_label(&self, height: Pixels, text: String, color: Hsla) -> Div {
        let ui = self;
        div()
            .px(px(BLOCK_TEXT_PADDING))
            .h_full()
            .text_color(color)
            .when(
                ui.palette.contrast == crate::app::tokens::ContrastMode::High,
                |label| {
                    label
                        .bg(ui.palette.bg_base)
                        .mt(ui.metrics.layout.divider)
                        .ml(ui.metrics.layout.divider)
                        .h(height - 2. * ui.metrics.layout.divider)
                        .text_color(ui.palette.text_primary)
                },
            )
            .flex()
            .items_center()
            .whitespace_nowrap()
            .ramp(ui, Ramp::Caption)
            .child(text)
    }
}

/// CSS uses a 1.5 px stroke every 5 px, measured perpendicular to the diagonal.
fn idle_hatch(ui: &Widgets<'_>) -> Canvas<()> {
    let color = ui.palette.stroke_control_strong;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            let mut path = PathBuilder::stroke(px(1.5));
            let mut offset = 0.;
            while offset < width + height {
                let start_x = (offset - height).max(0.);
                let start_y = (height - offset).max(0.);
                let end_x = offset.min(width);
                let end_y = (height + width - offset).min(height);
                path.move_to(bounds.origin + point(px(start_x), px(start_y)));
                path.line_to(bounds.origin + point(px(end_x), px(end_y)));
                offset += 5. * std::f32::consts::SQRT_2;
            }
            match path.build() {
                Ok(path) => window.paint_path(path, color),
                Err(error) => tracing::warn!(%error, "could not draw idle hatch"),
            }
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
pub(in crate::app::shell) mod tests;

#[cfg(test)]
use super::state::TodayState;
#[cfg(test)]
use crate::model::unclassified::{prefill_for_domain, prefill_for_segment};
