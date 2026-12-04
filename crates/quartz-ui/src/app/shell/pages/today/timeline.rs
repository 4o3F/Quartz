//! The timeline: category main track, per-application swimlanes, axis, hover and selection
//! (07 section 4, 11 sections 3.4 and 5.3). The plot is built during prepaint of the frame from
//! the bounds the layout gave it, so blocks, ticks and labels are placed in logical pixels on
//! the physical pixel grid of that frame (see [`crate::timeline_scale`]); nothing lags a resize
//! and nothing is drawn empty first.
mod plot;
mod selection;
mod tracks;

use gpui_kit::{
    AnyElement, AppContext as _, Canvas, ClickEvent, Context, Div, ElementId, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseMoveEvent,
    ParentElement as _, PathBuilder, Pixels, Point, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, anchored,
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
            Frame, HoverTarget, LaneMode, PanelContent, RangeChoice,
            pages::today::{TodayScreen, screen::TodayLayerCx as LayerCx, state::TodayState},
        },
        widgets::{
            ButtonContent, ControlState, MenuItem, RampExt as _, Segment as SegmentedItem, Widgets,
        },
    },
    format::{Arg, Msg, SourceText},
    layout::{ColumnRange, LABEL_COLUMN_MAX_WIDTH},
    link::{DetailTarget, UtcRange},
    model::{
        CategoryId, ClockAnomaly, DetailsSubject, EndpointRole, Lane, LoadState, MainBlock,
        MutationActivity, Segment, SegmentId, StateBlock, StateKind, TimeOfDay, TimeSpan,
        live_details::domain_label,
        unclassified::{prefill_for_domain, real_domain},
    },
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
/// Narrowest the segment "Classify as…" context menu gets.
const CONTEXT_MENU_MIN_WIDTH: f32 = 220.;
/// Widest the segment "Classify as…" context menu gets.
const CONTEXT_MENU_MAX_WIDTH: f32 = 220.;
/// Maximum scrollable height for the active categories list inside the context menu.
const CONTEXT_MENU_MAX_HEIGHT: f32 = 320.;
/// Fallback horizontal anchor when opening the classify menu via keyboard before plot layout.
const KEYBOARD_MENU_FALLBACK_X: f32 = 160.;
/// Horizontal inset from the plot left edge when opening the classify menu via keyboard `C`.
const KEYBOARD_MENU_OFFSET_X: f32 = 24.;
/// Vertical anchor when opening the classify menu via keyboard `C`.
const KEYBOARD_MENU_OFFSET_Y: f32 = 220.;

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

/// Anchored "Classify as…" context menu state for a timeline segment or active block (H15).
#[derive(Clone, PartialEq)]
pub(in crate::app::shell) struct SegmentContextMenu {
    pub(super) range: UtcRange,
    pub(super) position: Point<Pixels>,
    pub(super) domain: Option<String>,
}
impl std::fmt::Debug for SegmentContextMenu {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SegmentContextMenu")
            .field("range", &self.range)
            .field("position", &self.position)
            .field("domain", &"[redacted]")
            .finish()
    }
}

impl SegmentContextMenu {
    pub(in crate::app::shell) fn new(
        range: UtcRange,
        position: Point<Pixels>,
        domain: Option<&str>,
    ) -> Self {
        Self {
            range,
            position,
            domain: domain.and_then(real_domain).map(str::to_owned),
        }
    }
}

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

impl TodayState {
    pub(super) fn dismiss_timeline_transient(&mut self) -> bool {
        if self.today_menu.take().is_some() {
            return true;
        }
        if self.selected_range.take().is_some() {
            return true;
        }
        if self.segment_menu.take().is_some() {
            return true;
        }
        if self.timeline_input(TimelineInput::CancelDrag) == TimelineEffect::Redraw {
            return true;
        }
        false
    }

    pub(super) fn selected_classification_domain(&self) -> Option<&str> {
        let DetailsSubject::Segment(id) = self.details.as_ref()?.subject else {
            return None;
        };
        self.day
            .segment(id)?
            .domain
            .as_deref()
            .and_then(real_domain)
    }

    pub(in crate::app::shell) fn view(&self) -> View {
        match self.range {
            RangeChoice::Activity => {
                #[cfg(any(test, feature = "preview"))]
                if matches!(self.day.source(), crate::app::shell::DaySource::Fixture) {
                    return View::activity(self.day.activity_range());
                }
                let full = self.day.full_span();
                let span = self
                    .day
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
            RangeChoice::FullDay => View::new(self.day.full_span()).expect("nonempty logical day"),
            RangeChoice::Zoomed(view) => view,
        }
    }

    pub(super) fn resolve_drag_selection(
        &self,
        gesture: RangeSelectGesture,
        now_utc_ms: Option<i64>,
    ) -> Option<UtcRange> {
        let width = self.plot_width?;
        let origin_x = self.plot_origin_x.unwrap_or(0.);
        let ctx = self.day.live_time_context()?;
        gesture.resolve_range(origin_x, width, ctx.bounds, now_utc_ms)
    }

    pub(in crate::app::shell) fn selected_segment_utc_range(&self) -> Option<UtcRange> {
        let details = self.details.as_ref()?;
        match &details.content {
            PanelContent::Live(panel) => match &panel.request.target {
                DetailTarget::Segment { range, .. } => Some(*range),
                DetailTarget::App(_) | DetailTarget::Document { .. } => None,
            },
            #[cfg(any(test, feature = "preview"))]
            PanelContent::Fixture(_) => None,
        }
    }

    pub(super) fn timeline_input(&mut self, input: TimelineInput<'_>) -> TimelineEffect {
        match input {
            TimelineInput::Down(event) => {
                self.segment_menu = None;
                self.selected_range = None;
                let use_select = matches!(self.day.source(), crate::app::shell::DaySource::Live(_))
                    && (self.drag_mode == TimelineDragMode::Select || event.modifiers.shift);
                if use_select {
                    self.pan = None;
                    self.range_select = Some(RangeSelectGesture::new(
                        f32::from(event.position.x),
                        self.view(),
                    ));
                } else {
                    self.range_select = None;
                    self.pan = Some(PanGesture::new(f32::from(event.position.x), self.view()));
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
                let bounds = self.day.full_span();
                let Some(pan) = &mut self.pan else {
                    return TimelineEffect::None;
                };
                if let Some(view) = pan.panned_to(f32::from(event.position.x), width, bounds)
                    && view != self.view()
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
                        .resolve_drag_selection(select, now_utc_ms)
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
                    RangeChoice::Zoomed(self.view().zoomed_within(step, self.day.full_span()));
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
                            .resolve_drag_selection(select, now_utc_ms)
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

impl TodayScreen {
    pub(super) fn today_clamp_now_utc_ms(&self) -> Option<i64> {
        self.live.as_ref()?.link.as_ref()?;
        let is_today = self
            .day_snapshot()
            .is_some_and(|snapshot| self.state.day.date() == snapshot.logical_date);
        is_today.then(|| jiff::Timestamp::now().as_millisecond())
    }

    pub(super) fn start_pointer_gesture(
        &mut self,
        event: &gpui_kit::MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let closed_menu = self.state.segment_menu.take().is_some();
        self.state.timeline_input(TimelineInput::Down(event));
        if closed_menu {
            cx.notify();
        }
    }

    pub(super) fn finish_timeline_up(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let now_utc_ms = self.today_clamp_now_utc_ms();
        match self.state.timeline_input(TimelineInput::Up { now_utc_ms }) {
            TimelineEffect::CreateRange(range) => {
                self.state.selected_range = Some(range);
                cx.notify();
            }
            TimelineEffect::Redraw => cx.notify(),
            TimelineEffect::None | TimelineEffect::Select(_) => {}
        }
    }

    pub(super) fn select_tile(
        &mut self,
        event: &ClickEvent,
        subject: DetailsSubject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now_utc_ms = self.today_clamp_now_utc_ms();
        match self.state.timeline_input(TimelineInput::Activate {
            event,
            subject,
            now_utc_ms,
        }) {
            TimelineEffect::Select(subject) => self.select(subject, window, cx),
            TimelineEffect::CreateRange(range) => {
                self.state.selected_range = Some(range);
                cx.notify();
            }
            TimelineEffect::Redraw => cx.notify(),
            TimelineEffect::None => {}
        }
        cx.stop_propagation();
    }

    pub(super) fn move_pointer_gesture(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.state.timeline_input(TimelineInput::Move(event)) == TimelineEffect::Redraw {
            cx.notify();
        }
    }

    /// Cancels an open segment context menu or active timeline drag selection on `Esc`.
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

    /// Minimal keyboard parity (H15): pressing `C` while a live timeline segment is selected
    /// opens the "Classify as…" menu for that segment's exact UTC range.
    pub(in crate::app::shell) fn handle_page_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.state.calendar.is_some()
            || self.state.annotation_editor.draft().is_some()
            || !matches!(
                self.state.day.source(),
                crate::app::shell::DaySource::Live(_)
            )
        {
            return false;
        }
        let mods = &event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return false;
        }
        if !event.keystroke.key.eq_ignore_ascii_case("c") {
            return false;
        }
        let Some(range) = self.state.selected_segment_utc_range() else {
            return false;
        };
        let anchor_x =
            self.state.plot_origin_x.unwrap_or(KEYBOARD_MENU_FALLBACK_X) + KEYBOARD_MENU_OFFSET_X;
        let domain = self
            .state
            .selected_classification_domain()
            .map(str::to_owned);
        self.open_classify_menu(
            range,
            point(px(anchor_x), px(KEYBOARD_MENU_OFFSET_Y)),
            domain.as_deref(),
            cx,
        );
        true
    }

    pub(super) fn open_segment_classify_menu(
        &mut self,
        id: SegmentId,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(segment) = self.state.day.segment(id) else {
            return;
        };
        let Some(range) = self.state.day.utc_range(segment.span) else {
            return;
        };
        let domain = segment.domain.clone();
        self.open_classify_menu(range, position, domain.as_deref(), cx);
    }

    pub(super) fn open_span_classify_menu(
        &mut self,
        span: TimeSpan,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(range) = self.state.day.utc_range(span) else {
            return;
        };
        self.open_classify_menu(range, position, None, cx);
    }

    pub(super) fn open_classify_menu(
        &mut self,
        range: UtcRange,
        position: Point<Pixels>,
        domain: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            self.state.day.source(),
            crate::app::shell::DaySource::Live(_)
        ) {
            return;
        }
        if self.state.annotation_editor.day_context().is_none() {
            let context = self.state.day.live_time_context();
            let _ = self
                .state
                .annotation_editor
                .set_day_context(context, crate::model::PageVisibility::Hidden);
        }
        self.ensure_categories_loaded_for_annotations(cx);
        self.state.hover = None;
        self.state.pan = None;
        self.state.range_select = None;
        self.state.calendar = None;
        self.state.segment_menu = Some(SegmentContextMenu::new(range, position, domain));
        cx.notify();
    }

    pub(super) fn create_domain_classification_rule(
        &mut self,
        domain: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(prefill) = prefill_for_domain(domain) else {
            return;
        };
        self.set_page(crate::app::shell::Page::Rules, cx);
        self.open_prefilled_classification_rule_set(prefill, cx);
    }

    pub(super) fn set_drag_mode(&mut self, mode: TimelineDragMode, cx: &mut Context<Self>) {
        self.state.set_drag_mode(mode);
        cx.notify();
    }
    pub(super) fn zoom(&mut self, step: ZoomStep, cx: &mut Context<Self>) {
        self.state.timeline_input(TimelineInput::Zoom(step));
        cx.notify();
    }
    pub(super) fn toggle_full_day(&mut self, cx: &mut Context<Self>) {
        self.state.timeline_input(TimelineInput::ToggleFullDay);
        cx.notify();
    }

    pub(super) fn set_lanes(&mut self, lanes: LaneMode, cx: &mut Context<Self>) {
        self.state.set_lanes(lanes);
        cx.notify();
    }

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

    /// The height of the plot box: the rows between the vertical plot padding.
    pub(super) fn plot_height(&self, ui: &Widgets<'_>) -> Pixels {
        let sizes = &ui.metrics.timeline;
        let lane_row = sizes.lane_gap + Self::lane_height(ui);
        let lane_rows = std::iter::repeat_n(lane_row, self.state.visible_lanes().len())
            .fold(px(0.), |total, row| total + row);
        2. * ui.metrics.space.xs + Self::track_height(ui) + lane_rows + Self::axis_height(ui)
    }

    pub(in crate::app::shell) fn render_timeline(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        cx: &mut Context<Self>,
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
            .child(self.timeline_legend(ui, cx))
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
            + f32::from(ui.metrics.space.s);
        let lanes = self.state.visible_lanes().into_iter().map(|lane| {
            icon + measure.width(&self.state.day.app(lane.app).short_name, Ramp::Caption)
        });
        LABEL_COLUMN_RANGE.select(std::iter::once(main).chain(lanes))
    }

    pub(super) fn timeline_header(&self, ui: &Widgets<'_>, cx: &mut Context<Self>) -> Div {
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
                        self.clock_label(self.state.view().span().start(), cx),
                        self.clock_label(self.state.view().span().end(), cx)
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
                self.state.drag_mode,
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

        let category = self.state.day.category(id);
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
