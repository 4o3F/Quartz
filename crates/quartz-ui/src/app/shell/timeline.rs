//! The timeline: category main track, per-application swimlanes, axis, hover and selection
//! (07 section 4, 11 sections 3.4 and 5.3). The plot is built during prepaint of the frame from
//! the bounds the layout gave it, so blocks, ticks and labels are placed in logical pixels on
//! the physical pixel grid of that frame (see [`crate::timeline_scale`]); nothing lags a resize
//! and nothing is drawn empty first.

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

use super::{
    AppShell, Frame, HoverTarget, LaneMode, LayerCx, PanelContent, RangeChoice, TodayScreen,
    rules::KeyHandled,
};
use crate::{
    app::{
        icons::DesignIcon,
        measure::TextMeasure,
        metrics::{Density, Ramp},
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
pub(super) struct SelectionInputs {
    start: gpui_kit::Entity<InputState>,
    end: gpui_kit::Entity<InputState>,
    range: UtcRange,
    syncing: bool,
}

/// Pointer drag behavior on the timeline plot: pan by default or range-select (today-annotate.html).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(super) enum TimelineDragMode {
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
pub(super) struct SegmentContextMenu {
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
    pub(super) fn new(range: UtcRange, position: Point<Pixels>, domain: Option<&str>) -> Self {
        Self {
            range,
            position,
            domain: domain.and_then(real_domain).map(str::to_owned),
        }
    }
}

/// Whether the pointer is over a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum BlockHover {
    Idle,
    Hovered,
}

/// What the plot derives from its bounds in the frame it is laid out: the pixel grid and the
/// ticks that fit.
#[derive(Debug, Clone, PartialEq)]
struct PlotGeometry {
    width: f32,
    grid: PlotGrid,
    ticks: Vec<AxisTick>,
}

#[derive(Debug, Clone, PartialEq)]
struct AxisTick {
    tick: Tick,
    label: String,
    width: f32,
}
impl PlotGeometry {
    fn labels(&self) -> impl Iterator<Item = &AxisTick> {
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

    fn new(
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
pub(super) struct PanGesture {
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
    fn new(start_x: f32, view: View) -> Self {
        Self {
            start_x,
            view,
            motion: PanMotion::Pressed,
        }
    }
    fn move_to(&mut self, x: f32) -> Option<f32> {
        let delta = self.start_x - x;
        if delta.abs() >= PAN_DRAG_THRESHOLD {
            self.motion = PanMotion::Dragged;
        }
        (self.motion == PanMotion::Dragged).then_some(delta)
    }
    fn panned_to(&mut self, x: f32, width: f32, bounds: TimeSpan) -> Option<View> {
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
    fn selects(self) -> bool {
        self.motion == PanMotion::Pressed
    }
}

#[derive(Debug)]
enum TimelineInput<'a> {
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
enum TimelineEffect {
    None,
    Redraw,
    Select(DetailsSubject),
    CreateRange(UtcRange),
}

impl TodayScreen {
    fn dismiss_timeline_transient(&mut self) -> bool {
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

    fn selected_classification_domain(&self) -> Option<&str> {
        let DetailsSubject::Segment(id) = self.details.as_ref()?.subject else {
            return None;
        };
        self.day
            .segment(id)?
            .domain
            .as_deref()
            .and_then(real_domain)
    }

    pub(super) fn view(&self) -> View {
        match self.range {
            RangeChoice::Activity => {
                #[cfg(any(test, feature = "preview"))]
                if matches!(self.day.source(), super::DaySource::Fixture) {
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

    fn resolve_drag_selection(
        &self,
        gesture: RangeSelectGesture,
        now_utc_ms: Option<i64>,
    ) -> Option<UtcRange> {
        let width = self.plot_width?;
        let origin_x = self.plot_origin_x.unwrap_or(0.);
        let ctx = self.day.live_time_context()?;
        gesture.resolve_range(origin_x, width, ctx.bounds, now_utc_ms)
    }

    pub(super) fn selected_segment_utc_range(&self) -> Option<UtcRange> {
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

    fn timeline_input(&mut self, input: TimelineInput<'_>) -> TimelineEffect {
        match input {
            TimelineInput::Down(event) => {
                self.segment_menu = None;
                self.selected_range = None;
                let use_select = matches!(self.day.source(), super::DaySource::Live(_))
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

impl AppShell {
    fn today_clamp_now_utc_ms(&self) -> Option<i64> {
        #[cfg(feature = "preview")]
        if self.preview.is_some() {
            return None;
        }
        let is_today = self
            .day_snapshot()
            .is_some_and(|snapshot| self.today_screen.day.date() == snapshot.logical_date);
        is_today.then(|| jiff::Timestamp::now().as_millisecond())
    }

    fn start_pointer_gesture(&mut self, event: &gpui_kit::MouseDownEvent, cx: &mut Context<Self>) {
        let closed_menu = self.today_screen.segment_menu.take().is_some();
        self.today_screen.timeline_input(TimelineInput::Down(event));
        if closed_menu {
            cx.notify();
        }
    }

    fn finish_timeline_up(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let now_utc_ms = self.today_clamp_now_utc_ms();
        match self
            .today_screen
            .timeline_input(TimelineInput::Up { now_utc_ms })
        {
            TimelineEffect::CreateRange(range) => {
                self.today_screen.selected_range = Some(range);
                cx.notify();
            }
            TimelineEffect::Redraw => cx.notify(),
            TimelineEffect::None | TimelineEffect::Select(_) => {}
        }
    }

    fn select_tile(
        &mut self,
        event: &ClickEvent,
        subject: DetailsSubject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now_utc_ms = self.today_clamp_now_utc_ms();
        match self.today_screen.timeline_input(TimelineInput::Activate {
            event,
            subject,
            now_utc_ms,
        }) {
            TimelineEffect::Select(subject) => self.select(subject, window, cx),
            TimelineEffect::CreateRange(range) => {
                self.today_screen.selected_range = Some(range);
                cx.notify();
            }
            TimelineEffect::Redraw => cx.notify(),
            TimelineEffect::None => {}
        }
        cx.stop_propagation();
    }

    fn move_pointer_gesture(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.today_screen.timeline_input(TimelineInput::Move(event)) == TimelineEffect::Redraw {
            cx.notify();
        }
    }

    /// Cancels an open segment context menu or active timeline drag selection on `Esc`.
    pub(super) fn dismiss_timeline_transient(&mut self, cx: &mut Context<Self>) -> bool {
        let dismissed = self.today_screen.dismiss_timeline_transient();
        if dismissed {
            cx.notify();
        }
        dismissed
    }

    /// Minimal keyboard parity (H15): pressing `C` while a live timeline segment is selected
    /// opens the "Classify as…" menu for that segment's exact UTC range.
    pub(super) fn handle_today_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> KeyHandled {
        if self.today_screen.calendar.is_some()
            || self.today_screen.annotation_editor.draft().is_some()
            || !matches!(self.today_screen.day.source(), super::DaySource::Live(_))
        {
            return KeyHandled::Ignored;
        }
        let mods = &event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return KeyHandled::Ignored;
        }
        if !event.keystroke.key.eq_ignore_ascii_case("c") {
            return KeyHandled::Ignored;
        }
        let Some(range) = self.today_screen.selected_segment_utc_range() else {
            return KeyHandled::Ignored;
        };
        let anchor_x = self
            .today_screen
            .plot_origin_x
            .unwrap_or(KEYBOARD_MENU_FALLBACK_X)
            + KEYBOARD_MENU_OFFSET_X;
        let domain = self
            .today_screen
            .selected_classification_domain()
            .map(str::to_owned);
        self.open_classify_menu(
            range,
            point(px(anchor_x), px(KEYBOARD_MENU_OFFSET_Y)),
            domain.as_deref(),
            cx,
        );
        KeyHandled::Handled
    }

    fn open_segment_classify_menu(
        &mut self,
        id: SegmentId,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(segment) = self.today_screen.day.segment(id) else {
            return;
        };
        let Some(range) = self.today_screen.day.utc_range(segment.span) else {
            return;
        };
        let domain = segment.domain.clone();
        self.open_classify_menu(range, position, domain.as_deref(), cx);
    }

    fn open_span_classify_menu(
        &mut self,
        span: TimeSpan,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(range) = self.today_screen.day.utc_range(span) else {
            return;
        };
        self.open_classify_menu(range, position, None, cx);
    }

    fn open_classify_menu(
        &mut self,
        range: UtcRange,
        position: Point<Pixels>,
        domain: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.today_screen.day.source(), super::DaySource::Live(_)) {
            return;
        }
        if self.today_screen.annotation_editor.day_context().is_none() {
            let context = self.today_screen.day.live_time_context();
            let _ = self
                .today_screen
                .annotation_editor
                .set_day_context(context, crate::model::PageVisibility::Hidden);
        }
        self.ensure_categories_loaded_for_annotations(cx);
        self.today_screen.hover = None;
        self.today_screen.pan = None;
        self.today_screen.range_select = None;
        self.today_screen.calendar = None;
        self.today_screen.segment_menu = Some(SegmentContextMenu::new(range, position, domain));
        cx.notify();
    }

    fn create_domain_classification_rule(&mut self, domain: &str, cx: &mut Context<Self>) {
        let Some(prefill) = prefill_for_domain(domain) else {
            return;
        };
        self.today_screen.segment_menu = None;
        self.today_screen.today_menu = None;
        self.set_page(super::Page::Rules, cx);
        self.open_prefilled_classification_rule_set(prefill, cx);
    }

    fn set_drag_mode(&mut self, mode: TimelineDragMode, cx: &mut Context<Self>) {
        self.today_screen.set_drag_mode(mode);
        cx.notify();
    }
    fn zoom(&mut self, step: ZoomStep, cx: &mut Context<Self>) {
        self.today_screen.timeline_input(TimelineInput::Zoom(step));
        cx.notify();
    }
    fn toggle_full_day(&mut self, cx: &mut Context<Self>) {
        self.today_screen
            .timeline_input(TimelineInput::ToggleFullDay);
        cx.notify();
    }

    fn set_lanes(&mut self, lanes: LaneMode, cx: &mut Context<Self>) {
        self.today_screen.set_lanes(lanes);
        cx.notify();
    }

    /// The height of the main track row.
    fn track_height(ui: &Widgets<'_>) -> Pixels {
        ui.height_for_text(
            ui.metrics.timeline.main_track_height + ui.metrics.space.xs,
            Ramp::Caption,
        )
    }

    /// The height of one lane row.
    fn lane_height(ui: &Widgets<'_>) -> Pixels {
        ui.height_for_text(
            ui.metrics.timeline.lane_height - ui.metrics.space.xs,
            Ramp::Caption,
        )
    }

    /// The height of the axis row: the token or, when text has grown, the caption line and the
    /// space above it.
    fn axis_height(ui: &Widgets<'_>) -> Pixels {
        ui.metrics
            .timeline
            .axis_height
            .max(ui.line_height(Ramp::Caption) + ui.metrics.space.xs)
    }

    /// The height of the plot box: the rows between the vertical plot padding.
    fn plot_height(&self, ui: &Widgets<'_>) -> Pixels {
        let sizes = &ui.metrics.timeline;
        let lane_row = sizes.lane_gap + Self::lane_height(ui);
        let lane_rows = std::iter::repeat_n(
            lane_row,
            self.today_screen
                .visible_lanes(
                    #[cfg(feature = "preview")]
                    self.preview.is_some(),
                )
                .len(),
        )
        .fold(px(0.), |total, row| total + row);
        2. * ui.metrics.space.xs + Self::track_height(ui) + lane_rows + Self::axis_height(ui)
    }

    pub(super) fn render_timeline(
        &self,
        ui: &Widgets<'_>,
        frame: &Frame<'_>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label_width = self.label_column_width(ui, frame.measure);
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
                    .child(self.label_column(ui, label_width))
                    .child(self.plot(ui, cx)),
            )
            .child(self.timeline_legend(ui))
            .children(self.selection_actions(ui, cx))
    }

    /// The width of the label column: the widest of the main track label and the lane labels
    /// (icon, gap and name).
    pub(super) fn label_column_width(&self, ui: &Widgets<'_>, measure: &TextMeasure<'_>) -> f32 {
        let main = measure.width(&self.formatter.text(Msg::TimelineMainTrack), Ramp::Caption);
        let icon = f32::from(ui.metrics.density(Density::Compact).icon_size)
            + f32::from(ui.metrics.space.s);
        let lanes = self
            .today_screen
            .visible_lanes(
                #[cfg(feature = "preview")]
                self.preview.is_some(),
            )
            .into_iter()
            .map(|lane| {
                icon + measure.width(
                    &self.today_screen.day.app(lane.app).short_name,
                    Ramp::Caption,
                )
            });
        LABEL_COLUMN_RANGE.select(std::iter::once(main).chain(lanes))
    }

    fn timeline_header(&self, ui: &Widgets<'_>, cx: &mut Context<Self>) -> Div {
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
                    .child(self.formatter.text(Msg::TimelineTitle)),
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
                        self.clock_label(self.today_screen.view().span().start()),
                        self.clock_label(self.today_screen.view().span().end())
                    )),
            )
            .child(div().flex_1())
            .child(ui.segmented_in_state(
                "timeline-drag-mode",
                DRAG_MODES.map(|option| SegmentedItem {
                    id: option.id,
                    label: self.formatter.text(option.label),
                    value: option.mode,
                }),
                self.today_screen.drag_mode,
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
                        self.formatter.text(Msg::TimelineView),
                    ),
                )
                .child(ui.icon(IconName::ChevronDown, density, ui.palette.text_secondary))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.today_screen.today_menu =
                        Some(super::today::TodayMenu::View(window.mouse_position()));
                    cx.notify();
                })),
            )
    }

    fn timeline_legend(&self, ui: &Widgets<'_>) -> Div {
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
                        .child(self.formatter.text(message))
                }),
            )
    }

    pub(super) fn classify_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(range) = self.today_screen.selected_segment_utc_range() {
            let domain = self
                .today_screen
                .selected_classification_domain()
                .map(str::to_owned);
            self.open_classify_menu(range, window.mouse_position(), domain.as_deref(), cx);
        }
    }

    pub(super) fn render_today_menu(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        use super::today::TodayMenu;
        let menu = self.today_screen.today_menu.as_ref()?;
        let (position, items) = match menu {
            TodayMenu::View(position) => (
                *position,
                vec![
                    Msg::TimelineLanesApps,
                    Msg::TimelineLanesCategory,
                    Msg::TimelineFullDay,
                    Msg::TimelineFitActivity,
                ],
            ),
            TodayMenu::Details(position) => {
                (*position, vec![Msg::DetailsPrivacy, Msg::DetailsDelete])
            }
            TodayMenu::Away { position, .. } => {
                (*position, vec![Msg::PendingDismiss, Msg::PendingOther])
            }
            TodayMenu::Website { position, .. } => {
                (*position, vec![Msg::TimelineClassifyCreateDomainRule])
            }
        };

        Some(
            anchored()
                .position(position)
                .snap_to_window_with_margin(ui.metrics.space.s)
                .child(
                    ui.menu()
                        .id("today-action-menu")
                        .w(px(240.))
                        .occlude()
                        .on_mouse_down_out(cx.listener(
                            |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                this.today_screen.today_menu = None;
                                cx.notify();
                            },
                        ))
                        .children(items.into_iter().enumerate().map(|(i, label)| {
                            let label = if let TodayMenu::Website { domain, .. } = menu {
                                self.formatter.text_with(label, &[Arg::Name.with(domain)])
                            } else {
                                self.formatter.text(label)
                            };
                            let unavailable = matches!(menu, TodayMenu::Details(_))
                                && (self.today_screen.selected_details_subject().is_none()
                                    || (i == 1 && !self.can_delete_related()));
                            let check = match menu {
                                TodayMenu::View(_) if i < 2 => Some(
                                    (i == 0) == (self.today_screen.lanes == LaneMode::Swimlanes),
                                ),
                                _ => None,
                            };
                            let action_menu = menu.clone();
                            ui.menu_item(
                                format!("today-menu-{i}"),
                                MenuItem {
                                    label: &label,
                                    check,
                                    state: if unavailable {
                                        ControlState::Disabled
                                    } else {
                                        ControlState::Rest
                                    },
                                    ..Default::default()
                                },
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.today_screen.today_menu = None;
                                    match &action_menu {
                                        TodayMenu::View(_) => match i {
                                            0 => this.set_lanes(LaneMode::Swimlanes, cx),
                                            1 => this.set_lanes(LaneMode::CategoryOnly, cx),
                                            2 => {
                                                if this.today_screen.range != RangeChoice::FullDay {
                                                    this.toggle_full_day(cx);
                                                }
                                            }
                                            _ => {
                                                this.today_screen.range = RangeChoice::Activity;
                                                this.today_screen.pan = None;
                                                this.today_screen.range_select = None;
                                                this.today_screen.selected_range = None;
                                                cx.notify();
                                            }
                                        },
                                        TodayMenu::Away { range, .. } => {
                                            if i == 0 {
                                                this.annotate(
                                                    crate::link::AwayAction::Ignore,
                                                    *range,
                                                    cx,
                                                );
                                            } else if let Some(range) =
                                                this.today_screen.day.utc_range(range.span)
                                            {
                                                this.open_create_annotation_range(
                                                    range, None, window, cx,
                                                );
                                            }
                                        }
                                        TodayMenu::Details(_) => {
                                            if i == 0 {
                                                this.create_details_privacy_rule(cx);
                                            } else {
                                                this.request_delete_related(cx);
                                            }
                                        }
                                        TodayMenu::Website { domain, .. } => {
                                            this.create_domain_classification_rule(domain, cx);
                                        }
                                    }
                                    cx.notify();
                                },
                            ))
                        }))
                        .when(
                            matches!(menu, TodayMenu::Details(_)) && !self.can_delete_related(),
                            |body| {
                                body.child(ui.menu_header(&self.formatter.text(
                                    if self.today_screen.selected_details_subject().is_some() {
                                        Msg::TodayDetailsDeleteFinishedOnly
                                    } else {
                                        Msg::TodayDetailsSelectSegment
                                    },
                                )))
                            },
                        ),
                )
                .into_any_element(),
        )
    }

    /// The label column; its rows mirror the plot rows exactly.
    fn label_column(&self, ui: &Widgets<'_>, width: f32) -> Div {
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
                    .child(self.formatter.text(Msg::TimelineMainTrack)),
            )
            .children(
                self.today_screen
                    .visible_lanes(
                        #[cfg(feature = "preview")]
                        self.preview.is_some(),
                    )
                    .into_iter()
                    .map(|lane| {
                        let app = self.today_screen.day.app(lane.app);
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
                                self.today_screen.day.protocol_app(app.id),
                                app.glyph.into(),
                                Density::Compact,
                                palette.text_secondary,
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
    fn plot(&self, ui: &Widgets<'_>, cx: &mut Context<Self>) -> Div {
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
            .child(self.bounds_layer(cx, |layer| layer.shell.plot_content(layer)))
            .child(self.measure_plot(cx))
    }

    fn plot_content(&self, layer: &LayerCx<'_>) -> AnyElement {
        layer.with_ui(|ui, measure, scale| {
            let view = self.today_screen.view();
            let Ok(geometry) = PlotGeometry::new(
                f32::from(layer.bounds.size.width),
                scale,
                f32::from(ui.metrics.timeline.block_gap),
                view,
                |time| self.clock_label(time),
                |text| measure.width(text, Ramp::Caption),
            ) else {
                // Narrower than one marker: nothing can be drawn inside (07 section 4.3).
                return div().size_full().into_any_element();
            };
            let rows = div()
                .flex()
                .flex_col()
                .child(self.axis(ui, &geometry))
                .child(self.main_track(ui, measure, &geometry, layer))
                .children(
                    self.today_screen
                        .visible_lanes(
                            #[cfg(feature = "preview")]
                            self.preview.is_some(),
                        )
                        .into_iter()
                        .map(|lane| self.lane_row(ui, measure, view, &geometry, lane, layer)),
                );
            div()
                .relative()
                .size_full()
                .children(self.gridlines(ui, &geometry))
                .child(rows)
                .children(self.selection_overlay(ui, view, &geometry))
                .children(self.drag_selection_overlay(ui, view, &geometry, layer))
                .into_any_element()
        })
    }

    fn gridlines(&self, ui: &Widgets<'_>, geometry: &PlotGeometry) -> Vec<Div> {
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

    fn axis(&self, ui: &Widgets<'_>, geometry: &PlotGeometry) -> Div {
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

    fn selection_overlay(
        &self,
        ui: &Widgets<'_>,
        view: View,
        geometry: &PlotGeometry,
    ) -> Option<Div> {
        let selected = self
            .today_screen
            .details
            .as_ref()?
            .span(&self.today_screen.day)?;
        let span = geometry.grid.span(view.place(selected)?);
        if self.side_panel == Some(super::side_panel::SidePanel::Annotation) {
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

    fn current_selection(&self) -> Option<UtcRange> {
        self.today_screen
            .range_select
            .and_then(|gesture| {
                self.today_screen
                    .resolve_drag_selection(gesture, self.today_clamp_now_utc_ms())
            })
            .or(self.today_screen.selected_range)
    }

    fn drag_selection_overlay(
        &self,
        ui: &Widgets<'_>,
        view: View,
        geometry: &PlotGeometry,
        layer: &LayerCx<'_>,
    ) -> Option<Div> {
        let range = self.current_selection()?;
        let span = self.today_screen.day.span_for_utc(range)?;
        let pixels = geometry.grid.span(view.place(span)?);
        let origin = self.today_screen.plot_origin_x?;
        let width = self.today_screen.plot_width?;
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
                            let mut gesture =
                                RangeSelectGesture::new(anchor, this.today_screen.view());
                            gesture.move_to(f32::from(event.position.x));
                            this.today_screen.range_select = Some(gesture);
                            this.today_screen.selected_range = None;
                            #[cfg(feature = "preview")]
                            if let Some(preview) = &mut this.preview {
                                preview.timeline_overlay = None;
                            }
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

    pub(super) fn sync_selection_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(range) = self.current_selection() else {
            self.today_screen.selection_inputs = None;
            return;
        };
        if self
            .today_screen
            .selection_inputs
            .as_ref()
            .is_some_and(|inputs| inputs.range == range)
        {
            return;
        }
        let Some(ctx) = self.today_screen.day.live_time_context() else {
            return;
        };
        let start_text = ctx.format_endpoint_hm(range.start, EndpointRole::Start);
        let end_text = ctx.format_endpoint_hm(range.end, EndpointRole::End);
        if let Some(inputs) = &mut self.today_screen.selection_inputs {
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
        self.today_screen.selection_inputs = Some(SelectionInputs {
            start,
            end,
            range,
            syncing: false,
        });
    }

    fn update_selection_times(&mut self, cx: &mut Context<Self>) {
        let Some(inputs) = &self.today_screen.selection_inputs else {
            return;
        };
        if inputs.syncing {
            return;
        }
        let Some(ctx) = self.today_screen.day.live_time_context() else {
            return;
        };
        let start_text = inputs.start.read(cx).value().to_string();
        let end_text = inputs.end.read(cx).value().to_string();
        if let Some(range) =
            edited_selection_range(&ctx, &start_text, &end_text, self.today_clamp_now_utc_ms())
            && range != inputs.range
        {
            self.today_screen.selected_range = Some(range);
            self.today_screen.range_select = None;
            if let Some(inputs) = &mut self.today_screen.selection_inputs {
                inputs.range = range;
            }
            #[cfg(feature = "preview")]
            if let Some(preview) = &mut self.preview {
                preview.timeline_overlay = None;
            }
        }
        cx.notify();
    }

    fn selection_actions(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Option<Div> {
        let range = self.current_selection()?;
        let span = self.today_screen.day.span_for_utc(range)?;
        let label = format!(
            "{} · {}",
            self.format_utc_range_hm(range),
            self.formatter.duration(span.duration())
        );
        let mut breakdown = Vec::new();
        for total in self.today_screen.day.category_totals() {
            let duration: std::time::Duration = self
                .today_screen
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
            if !duration.is_zero() {
                breakdown.push(format!(
                    "{} {}",
                    self.formatter
                        .category_name(&self.today_screen.day.category(total.category).name),
                    self.formatter.duration(duration)
                ));
            }
        }
        #[cfg(feature = "preview")]
        if self.preview.is_some()
            && let Some(parts) = super::preview::selection_breakdown(span)
        {
            breakdown = parts
                .into_iter()
                .map(|(name, duration)| {
                    format!(
                        "{} {}",
                        self.formatter.category_name(&name),
                        self.formatter.duration(duration)
                    )
                })
                .collect();
        }
        let input_valid = self
            .today_screen
            .selection_inputs
            .as_ref()
            .is_none_or(|inputs| {
                self.today_screen
                    .day
                    .live_time_context()
                    .is_some_and(|ctx| {
                        edited_selection_range(
                            &ctx,
                            &inputs.start.read(cx).value(),
                            &inputs.end.read(cx).value(),
                            self.today_clamp_now_utc_ms(),
                        )
                        .is_some()
                    })
            });
        let time_inputs = self.today_screen.selection_inputs.as_ref().map(|inputs| {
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
                            self.formatter.text(Msg::TimelineCreateAnnotation),
                        ),
                        crate::app::widgets::ButtonStyle::Accent,
                        if input_valid {
                            crate::app::widgets::ControlState::Rest
                        } else {
                            crate::app::widgets::ControlState::Disabled
                        },
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.today_screen.selected_range = None;
                        this.today_screen.range_select = None;
                        #[cfg(feature = "preview")]
                        if let Some(preview) = &mut this.preview {
                            preview.timeline_overlay = None;
                        }
                        this.open_create_annotation_range(range, None, window, cx);
                    })),
                ),
        )
    }

    fn format_utc_range_hm(&self, range: UtcRange) -> String {
        if let Some(ctx) = self.today_screen.day.live_time_context() {
            let start = ctx.format_endpoint_hm(range.start, EndpointRole::Start);
            let end = ctx.format_endpoint_hm(range.end, EndpointRole::End);
            return format!("{start} – {end}");
        }
        if let Some(span) = self.today_screen.day.span_for_utc(range) {
            return format!(
                "{} – {}",
                self.clock_label(span.start()),
                self.clock_label(span.end())
            );
        }
        String::new()
    }

    /// Renders the anchored "Classify as…" context menu for a right-clicked or `C`-activated
    /// timeline segment (H15).
    pub(super) fn render_segment_context_menu(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.today_screen.segment_menu.as_ref()?;
        let palette = ui.palette;
        let space = &ui.metrics.space;
        let busy = self.today_screen.annotation_editor.mutating() == MutationActivity::Busy;
        let range = menu.range;
        let current_category = self.today_screen.day.span_for_utc(range).and_then(|span| {
            self.today_screen
                .day
                .main_track()
                .iter()
                .find_map(|block| match block {
                    MainBlock::Active {
                        span: block_span,
                        category,
                    } if block_span.start() <= span.start() && block_span.end() > span.start() => {
                        Some(&self.today_screen.day.category(*category).name)
                    }
                    _ => None,
                })
        });

        let category_rows = match self.rules_screen.rules.categories_state() {
            LoadState::Loading => div()
                .px(space.s)
                .py(space.xs)
                .ramp(ui, Ramp::Caption)
                .text_color(palette.text_secondary)
                .child(
                    self.formatter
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
                        .child(self.formatter.text(Msg::RulesCategoriesLoadFailedTitle)),
                )
                .child(
                    div().child(
                        ui.button(
                            "segment-classify-reload-cats",
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::RetryDay)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let effect = this.rules_screen.rules.reload_categories();
                            this.run_rules_effect(effect, cx);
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
                        .child(self.formatter.text(Msg::RulesCategoriesEmpty))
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
                                            this.today_screen.segment_menu = None;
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
                                        .child(self.formatter.category_name(&item.display_name)),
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
                        this.today_screen.segment_menu = None;
                        this.open_create_annotation_range(range, None, window, cx);
                    }))
            })
            .child(self.formatter.text(Msg::TimelineClassifyMenuOther));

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
                                this.today_screen.segment_menu = None;
                                cx.notify();
                            },
                        ))
                        .child(ui.menu_header(&self.formatter.text(Msg::TimelineClassifyMenuTitle)))
                        .child(category_rows)
                        .child(
                            div()
                                .h(ui.metrics.layout.divider)
                                .my(space.xxs)
                                .bg(palette.stroke_divider),
                        )
                        .child(other_row)
                        .children(menu.domain.as_ref().map(|domain| {
                            let label = self.formatter.text_with(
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

    fn block_hover(&self, target: HoverTarget) -> BlockHover {
        if self
            .today_screen
            .hover
            .is_some_and(|hover| hover.target == target)
        {
            BlockHover::Hovered
        } else {
            BlockHover::Idle
        }
    }

    fn with_hover<E>(&self, element: E, target: HoverTarget, layer: &LayerCx<'_>) -> E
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

    fn main_track(
        &self,
        ui: &Widgets<'_>,
        measure: &TextMeasure<'_>,
        geometry: &PlotGeometry,
        layer: &LayerCx<'_>,
    ) -> Div {
        let view = self.today_screen.view();
        let mut intervals = Vec::new();
        for (index, block) in self.today_screen.day.main_track().iter().enumerate() {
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
                    ui.category_mark(body, self.today_screen.day.category(*category).color)
                }
                MainBlock::State(state) => self.state_block(ui, measure, body, state, pixels),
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
                    matches!(self.today_screen.day.source(), super::DaySource::Live(_))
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
    fn state_block(
        &self,
        ui: &Widgets<'_>,
        measure: &TextMeasure<'_>,
        body: Div,
        state: &StateBlock,
        block: PixelPlacement,
    ) -> Div {
        let palette = ui.palette;
        let metrics = ui.metrics;
        let body = match state.kind {
            StateKind::Idle { preceding, .. } => {
                let color = preceding.map_or(palette.status_neutral, |id| {
                    palette.category(self.today_screen.day.category(id).color)
                });
                body.bg(ui.state_color(color, metrics.opacity.idle))
                    .child(idle_hatch(ui))
            }
            StateKind::Locked | StateKind::Sleep | StateKind::CoreStopped => {
                let label = if state.kind == StateKind::Locked {
                    self.formatter.text(Msg::TimelineLocked)
                } else {
                    self.formatter.state_name(state.kind)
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
                let name = self.formatter.state_name(kind);
                let full = self.formatter.text_with(
                    Msg::TimelineStateLabel,
                    &[
                        Arg::State.with(&name),
                        Arg::Duration.with(&self.formatter.duration(state.span.duration())),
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

    fn lane_row(
        &self,
        ui: &Widgets<'_>,
        _measure: &TextMeasure<'_>,
        view: View,
        geometry: &PlotGeometry,
        lane: &Lane,
        layer: &LayerCx<'_>,
    ) -> Div {
        let mut intervals = Vec::new();
        for segment in self.today_screen.day.lane_segments(lane) {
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
                    matches!(self.today_screen.day.source(), super::DaySource::Live(_)),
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
                    self.today_screen.day.category(segment.category).color,
                ));
            intervals.push(Interval {
                placement: pixels,
                duration: segment.duration(),
                item: self.with_hover(tile, target, layer),
            });
        }
        for (index, block) in self.today_screen.day.main_track().iter().enumerate() {
            let MainBlock::State(state) = block else {
                continue;
            };
            if !matches!(state.kind, StateKind::Idle { .. })
                || !self
                    .today_screen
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
                _measure,
                block_body(ui, self.block_hover(target), pixels),
                state,
                pixels,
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
        div()
            .relative()
            .mt(ui.metrics.timeline.lane_gap)
            .h(Self::lane_height(ui))
            .children(RowTiles::arrange(intervals).into_paint_order())
    }

    pub(super) fn render_tooltip(&self, ui: &Widgets<'_>) -> Option<impl IntoElement> {
        let hover = self.today_screen.hover?;
        let body = match hover.target {
            HoverTarget::Segment(id) => self.segment_tooltip(
                ui,
                self.today_screen
                    .day
                    .segment(id)
                    .expect("hover targets are segments of the day shown"),
            ),
            HoverTarget::MainBlock(start) => self.block_tooltip(
                ui,
                self.today_screen
                    .day
                    .main_block_at(start)
                    .expect("hover targets are main blocks of the day shown"),
            ),
        };
        let span = match hover.target {
            HoverTarget::Segment(id) => self
                .today_screen
                .day
                .segment(id)
                .map(|segment| segment.span),
            HoverTarget::MainBlock(start) => self
                .today_screen
                .day
                .main_block_at(start)
                .map(MainBlock::span),
        };
        let anchor = span
            .and_then(|span| {
                self.today_screen
                    .plot_origin_x
                    .zip(self.today_screen.plot_width)
                    .map(|(origin, width)| {
                        point(
                            px(origin
                                + self.today_screen.view().fraction(span.start()).max(0.) * width),
                            self.today_screen.plot_origin_y.unwrap_or(hover.position.y)
                                + Self::axis_height(ui)
                                + Self::track_height(ui)
                                + ui.metrics.space.s,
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
                ),
        )
    }

    fn segment_tooltip(&self, ui: &Widgets<'_>, segment: &Segment) -> Div {
        let p = ui.palette;
        let app = self.today_screen.day.app(segment.app);
        let category = self.today_screen.day.category(segment.category);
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
                        self.today_screen.day.protocol_app(app.id),
                        app.glyph.into(),
                        Density::Compact,
                        p.text_primary,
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
                            .child(self.formatter.duration(segment.duration())),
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
                            .child(self.formatter.rank_label(&domain_label(domain))),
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
                        self.clock_label(segment.span.start()),
                        self.clock_label(segment.span.end())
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
                    .child(self.formatter.category_name(&category.name))
                    .child(self.formatter.classification(
                        &self.today_screen.day,
                        &segment.source,
                        SourceText::WithCategory(&category.name),
                    )),
            )
    }

    fn block_tooltip(&self, ui: &Widgets<'_>, block: &MainBlock) -> Div {
        if matches!(block, MainBlock::Active { .. })
            && let Some(segment) = self
                .today_screen
                .day
                .lanes()
                .iter()
                .flat_map(|lane| self.today_screen.day.lane_segments(lane))
                .find(|segment| segment.span.start() == block.span().start())
        {
            return self.segment_tooltip(ui, segment);
        }
        let head = match block {
            MainBlock::Active { category, .. } => self.category_chip(ui, *category),
            MainBlock::State(state) => div()
                .ramp(ui, Ramp::BodyStrong)
                .child(self.formatter.state_name(state.kind)),
        };
        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.xs)
            .child(head)
            .child(self.span_row(ui, block.span()))
    }

    fn span_row(&self, ui: &Widgets<'_>, span: TimeSpan) -> Div {
        div()
            .flex()
            .flex_row()
            .justify_between()
            .ramp(ui, Ramp::Caption)
            .text_color(ui.palette.text_primary)
            .child(format!(
                "{} – {}",
                self.clock_label(span.start()),
                self.clock_label(span.end())
            ))
            .child(self.formatter.duration(span.duration()))
    }

    pub(super) fn category_chip(&self, ui: &Widgets<'_>, id: CategoryId) -> Div {
        let category = self.today_screen.day.category(id);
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
                    .child(self.formatter.category_name(&category.name)),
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
    fn block_text(&self, body: Div, height: Pixels, label: Option<String>, color: Hsla) -> Div {
        body.when_some(label, |body, text| {
            body.child(self.block_label(height, text, color))
        })
    }
    fn block_label(&self, height: Pixels, text: String, color: Hsla) -> Div {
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
pub(super) mod tests {
    use super::*;
    use crate::{
        app::{
            runtime::ThemeBundle,
            tokens::{Palette, SystemColors},
        },
        text_scale::TextScale,
    };

    #[test]
    fn segment_menu_debug_redacts_domain_and_preserves_range_and_position() {
        let domain = "private.example";
        let range = UtcRange {
            start: 100,
            end: 200,
        };
        let position = point(px(20.), px(30.));
        let menu = SegmentContextMenu::new(range, position, Some(domain));
        assert_eq!(
            format!("{menu:?}"),
            format!(
                "SegmentContextMenu {{ range: {range:?}, position: {position:?}, domain: \"[redacted]\" }}"
            )
        );
        for debug in [format!("{menu:#?}"), format!("{:?}", Some(menu))] {
            assert!(!debug.contains(domain));
            assert!(debug.contains("[redacted]"));
            assert!(debug.contains("range"));
            assert!(debug.contains("position"));
        }
    }

    #[test]
    fn timeline_classify_menu_keeps_only_real_domains_and_prefills_domain_suffix_rules() {
        let range = UtcRange {
            start: 100,
            end: 200,
        };
        let position = point(px(20.), px(30.));
        let menu = SegmentContextMenu::new(range, position, Some("github.com"));
        assert_eq!(menu.range, range);
        assert_eq!(menu.domain.as_deref(), Some("github.com"));
        let prefill = prefill_for_domain(menu.domain.as_deref().expect("domain")).expect("prefill");
        assert_eq!(prefill.conditions.len(), 1);
        let condition = prefill.conditions.first().expect("domain condition");
        assert_eq!(condition.field, "web.domain");
        assert_eq!(condition.op, "domain_suffix");
        assert_eq!(condition.value, "github.com");
        for domain in [
            None,
            Some(""),
            Some(" "),
            Some(quartz_protocol::browser::INTERNAL_BROWSER_DOMAIN),
            Some(quartz_protocol::browser::LOCAL_FILE_BROWSER_DOMAIN),
        ] {
            let menu = SegmentContextMenu::new(range, position, domain);
            assert!(menu.domain.is_none());
            assert!(domain.and_then(prefill_for_domain).is_none());
        }
    }

    pub(in crate::app::shell) fn shell() -> AppShell<(), ()> {
        use crate::{
            model::fixture,
            text_scale::{LiveTextScale, TextScaleSource},
        };
        AppShell {
            app_icons: Default::default(),
            live: None,
            #[cfg(feature = "preview")]
            preview: None,
            #[cfg(feature = "preview")]
            component_gallery: false,
            #[cfg(feature = "preview")]
            templates_gallery: false,
            preview_scroll: None,
            today_screen: TodayScreen {
                plot_origin_x: Some(0.),
                plot_width: Some(480.),
                ..TodayScreen::new(
                    fixture::day(
                        vec![fixture::segment(
                            1,
                            fixture::EDITOR,
                            fixture::WORK,
                            (8, 0),
                            (12, 0),
                        )],
                        vec![],
                    ),
                    None,
                    RangeChoice::Zoomed(
                        View::new(TimeSpan::new(TimeOfDay::hm(8, 0), TimeOfDay::hm(12, 0)))
                            .expect("view"),
                    ),
                )
            },
            formatter: crate::format::Formatter::new(quartz_i18n::Language::English),
            tokens: ThemeBundle::embedded().expect("theme").tokens(),
            page: super::super::Page::Today,
            nav: crate::layout::NavLayout::Expanded,
            text_scale: LiveTextScale::read(TextScaleSource::Fixed(TextScale::UNSCALED))
                .expect("scale"),
            settings_screen: (),
            settings_layers: None,
            selfreg_enabled: None,
            side_panel: None,
            placement: crate::layout::PanelPlacement::Closed,
            panel_focus: (),
            root_focus: (),
            rules_screen: super::super::RulesScreen::new(),
            rules_focus: (),
            week_screen: super::super::WeekScreen::new(),
            selfreg_screen: super::super::SelfRegScreen::new(),
        }
    }
    fn down(x: f32) -> gpui_kit::MouseDownEvent {
        gpui_kit::MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(x), px(10.)),
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        }
    }
    fn movement(x: f32, button: Option<MouseButton>) -> MouseMoveEvent {
        MouseMoveEvent {
            position: point(px(x), px(10.)),
            pressed_button: button,
            modifiers: Default::default(),
        }
    }
    fn live_day_for_test(day_start: i64, day_end: i64) -> crate::model::Day {
        let data = crate::link::DayData {
            date: "2026-11-21".parse().expect("date"),
            bounds: UtcRange {
                start: day_start,
                end: day_end,
            },
            visible: UtcRange {
                start: day_start,
                end: day_end,
            },
            reference_range: Some(quartz_protocol::query::ReferenceRange {
                start_utc_ms: day_start,
                end_utc_ms: day_end,
            }),
            metrics: quartz_protocol::query::DayMetrics {
                active_ms: 3_600_000,
                focus_ratio: 1.0,
                distract_ratio: 0.0,
                unclassified_ms: 0,
                longest_focus_ms: 3_600_000,
                switches_per_hour: 0.0,
            },
            hours: vec![quartz_protocol::query::HourStack {
                start_utc_ms: day_start,
                end_utc_ms: day_end,
                local_start: "2026-11-21T00:00:00+00:00[UTC]".into(),
                categories: Vec::new(),
            }],
            applications: Vec::new(),
            documents: Vec::new(),
            websites: Vec::new(),
            truncated: false,
            categories: Vec::new(),
            raw: Vec::new(),
            pending: Vec::new(),
        };
        crate::model::Day::from_protocol(data).expect("live day")
    }
    #[test]
    fn selection_time_edits_validate_order_day_bounds_and_current_time() {
        let day = live_day_for_test(1_795_219_200_000, 1_795_305_600_000);
        let ctx = day.live_time_context().expect("context");
        let range = edited_selection_range(&ctx, "10:20", "11:05", None).expect("valid edit");
        assert_eq!(range.end - range.start, 45 * 60_000);
        assert_eq!(
            day.span_for_utc(range),
            Some(TimeSpan::new(TimeOfDay::hm(10, 20), TimeOfDay::hm(11, 5)))
        );
        for (start, end) in [
            ("11:05", "10:20"),
            ("10:20", "10:20"),
            ("25:00", "26:00"),
            ("10:", "11:05"),
        ] {
            assert_eq!(
                edited_selection_range(&ctx, start, end, None),
                None,
                "{start} – {end}"
            );
        }
        assert_eq!(
            edited_selection_range(&ctx, "10:20", "11:05", Some(range.end - 1)),
            None
        );
        assert_eq!(
            edited_selection_range(&ctx, "10:20", "11:05", Some(range.end)),
            Some(range)
        );
    }

    #[test]
    fn shell_release_outside_tile_then_zoom_mouse_and_keyboard_activation() {
        let mut shell = shell();
        let subject = DetailsSubject::Segment(crate::model::SegmentId::new(1));
        shell
            .today_screen
            .timeline_input(TimelineInput::Down(&down(240.)));
        assert_eq!(
            shell
                .today_screen
                .timeline_input(TimelineInput::Move(&movement(
                    120.,
                    Some(MouseButton::Left)
                ))),
            TimelineEffect::Redraw
        );
        assert_eq!(
            shell.today_screen.view().span().start(),
            TimeOfDay::hm(9, 0)
        );
        shell
            .today_screen
            .timeline_input(TimelineInput::Up { now_utc_ms: None });
        assert!(
            shell.today_screen.pan.is_none(),
            "releasing outside the originating tile ends the drag"
        );
        shell
            .today_screen
            .timeline_input(TimelineInput::Zoom(ZoomStep::Out));
        let zoomed = shell.today_screen.view();
        shell
            .today_screen
            .timeline_input(TimelineInput::Move(&movement(60., Some(MouseButton::Left))));
        assert_eq!(
            shell.today_screen.view(),
            zoomed,
            "a press from elsewhere cannot resume the old pan"
        );
        shell
            .today_screen
            .timeline_input(TimelineInput::Down(&down(240.)));
        let click = ClickEvent::Mouse(gpui_kit::MouseClickEvent {
            down: down(240.),
            up: gpui_kit::MouseUpEvent {
                button: MouseButton::Left,
                position: point(px(240.), px(10.)),
                modifiers: Default::default(),
                click_count: 1,
            },
        });
        assert_eq!(
            shell.today_screen.timeline_input(TimelineInput::Activate {
                event: &click,
                subject,
                now_utc_ms: None,
            }),
            TimelineEffect::Select(subject)
        );
        shell
            .today_screen
            .timeline_input(TimelineInput::Down(&down(240.)));
        shell
            .today_screen
            .timeline_input(TimelineInput::Move(&movement(
                120.,
                Some(MouseButton::Left),
            )));
        assert_eq!(
            shell.today_screen.timeline_input(TimelineInput::Activate {
                event: &click,
                subject,
                now_utc_ms: None,
            }),
            TimelineEffect::None,
            "mouse release after a drag does not select"
        );
        shell
            .today_screen
            .timeline_input(TimelineInput::Down(&down(240.)));
        shell
            .today_screen
            .timeline_input(TimelineInput::Move(&movement(
                120.,
                Some(MouseButton::Left),
            )));
        assert_eq!(
            shell.today_screen.timeline_input(TimelineInput::Activate {
                event: &ClickEvent::default(),
                subject,
                now_utc_ms: None,
            }),
            TimelineEffect::Select(subject),
            "keyboard and accessibility activation must bypass mouse suppression"
        );
    }

    #[test]
    fn select_mode_below_threshold_clicks_and_drag_opens_snapped_range_or_cancels_on_escape() {
        const DAY_START: i64 = 1_795_219_200_000;
        const MINUTE_MS: i64 = 60_000;
        const HOUR_MS: i64 = 60 * MINUTE_MS;

        let mut shell = shell();
        shell.today_screen.day = live_day_for_test(DAY_START, DAY_START + 24 * HOUR_MS);
        shell.today_screen.drag_mode = TimelineDragMode::Select;
        shell.today_screen.plot_origin_x = Some(100.);
        shell.today_screen.plot_width = Some(480.);
        let subject = DetailsSubject::Segment(crate::model::SegmentId::new(1));

        // Sub-threshold horizontal jitter keeps existing click selection behavior.
        shell
            .today_screen
            .timeline_input(TimelineInput::Down(&down(220.)));
        assert_eq!(
            shell
                .today_screen
                .timeline_input(TimelineInput::Move(&movement(
                    222.,
                    Some(MouseButton::Left)
                ))),
            TimelineEffect::None
        );
        let click = ClickEvent::Mouse(gpui_kit::MouseClickEvent {
            down: down(220.),
            up: gpui_kit::MouseUpEvent {
                button: MouseButton::Left,
                position: point(px(222.), px(10.)),
                modifiers: Default::default(),
                click_count: 1,
            },
        });
        assert_eq!(
            shell.today_screen.timeline_input(TimelineInput::Activate {
                event: &click,
                subject,
                now_utc_ms: None,
            }),
            TimelineEffect::Select(subject)
        );

        // Dragging past threshold in [08:00, 12:00) (2 px/min) from 09:00 to 11:00 with
        // today clamped to 10:30:40 emits CreateRange([09:00, 10:30)).
        shell
            .today_screen
            .timeline_input(TimelineInput::Down(&down(220.)));
        assert_eq!(
            shell
                .today_screen
                .timeline_input(TimelineInput::Move(&movement(
                    460.,
                    Some(MouseButton::Left)
                ))),
            TimelineEffect::Redraw
        );
        assert_eq!(
            shell.today_screen.timeline_input(TimelineInput::Up {
                now_utc_ms: Some(DAY_START + 10 * HOUR_MS + 30 * MINUTE_MS + 40_000),
            }),
            TimelineEffect::CreateRange(UtcRange {
                start: DAY_START + 9 * HOUR_MS,
                end: DAY_START + 10 * HOUR_MS + 30 * MINUTE_MS,
            })
        );

        // Escape cancels an active drag without creating an annotation or selecting the tile.
        shell
            .today_screen
            .timeline_input(TimelineInput::Down(&down(220.)));
        shell
            .today_screen
            .timeline_input(TimelineInput::Move(&movement(
                340.,
                Some(MouseButton::Left),
            )));
        assert_eq!(
            shell.today_screen.timeline_input(TimelineInput::CancelDrag),
            TimelineEffect::Redraw
        );
        assert_eq!(
            shell.today_screen.timeline_input(TimelineInput::Activate {
                event: &click,
                subject,
                now_utc_ms: None,
            }),
            TimelineEffect::None
        );
    }
    #[test]
    fn shell_unpressed_move_zoom_and_full_day_clear_pan() {
        for input in [
            TimelineInput::Move(&movement(120., None)),
            TimelineInput::Zoom(ZoomStep::In),
            TimelineInput::ToggleFullDay,
        ] {
            let mut shell = shell();
            shell
                .today_screen
                .timeline_input(TimelineInput::Down(&down(240.)));
            shell
                .today_screen
                .timeline_input(TimelineInput::Move(&movement(
                    120.,
                    Some(MouseButton::Left),
                )));
            shell.today_screen.timeline_input(input);
            assert!(shell.today_screen.pan.is_none());
        }
    }

    #[test]
    fn formatted_tick_widths_control_spacing_and_edge_clipping() {
        let scale = ScaleFactor::try_new(1.).expect("scale");
        let short = PlotGeometry::new(
            600.,
            scale,
            1.,
            View::full_day(),
            |time| time.to_string(),
            |_| 36.,
        )
        .expect("plot");
        let long = PlotGeometry::new(
            600.,
            scale,
            1.,
            View::full_day(),
            |time| format!("{time} AM"),
            |label| {
                assert!(label.ends_with(" AM"), "measure the actual formatted label");
                96.
            },
        )
        .expect("plot");
        assert!(long.ticks.len() < short.ticks.len());
        for pair in long.ticks.windows(2) {
            let [left, right] = pair else {
                unreachable!("two ticks");
            };
            assert!(
                (right.tick.fraction - left.tick.fraction) * long.width
                    >= (left.width + right.width) / 2. + 8.
            );
        }
        let shown: Vec<_> = long.labels().collect();
        assert!(
            shown
                .iter()
                .all(|tick| tick.tick.fraction > 0. && tick.tick.fraction < 1.)
        );
        assert!(shown.iter().all(|tick| tick.width == 96.));
    }

    #[test]
    fn enlarged_clock_labels_do_not_overlap_on_25_hour_days() {
        let span = TimeSpan::new(
            TimeOfDay::START,
            TimeOfDay::from_elapsed_millis(25 * 60 * 60 * 1000),
        );
        let geometry = PlotGeometry::new(
            480.,
            ScaleFactor::try_new(1.25).expect("scale"),
            1.,
            View::new(span).expect("day"),
            |time| format!("{time} PM"),
            |_| 216.,
        )
        .expect("plot");
        let labels: Vec<_> = geometry.labels().collect();
        assert!(!labels.is_empty());
        for pair in labels.windows(2) {
            let [left, right] = pair else {
                unreachable!("pair");
            };
            let gap = geometry.grid.snap(right.tick.fraction)
                - geometry.grid.snap(left.tick.fraction)
                - (left.width + right.width) / 2.;
            assert!(gap >= TICK_LABEL_GAP);
        }
    }

    #[test]
    fn high_contrast_labels_use_window_pair_and_their_own_row_height() {
        let theme = ThemeBundle::embedded().expect("theme");
        let mut colors: SystemColors =
            serde_json::from_str(include_str!("../../../themes/preview-high-contrast.json"))
                .expect("colors");
        colors.window_text = colors.highlight;
        let palette = Palette::high_contrast(&colors);
        for factor in [1., 2.25] {
            let ui = Widgets {
                palette: &palette,
                metrics: theme.tokens.metrics(),
                text_scale: TextScale::try_new(factor).expect("text scale"),
            };
            for height in [AppShell::track_height(&ui), AppShell::lane_height(&ui)] {
                let mut label =
                    ui.block_label(height, "Title".into(), palette.text_on(palette.accent_fill));
                let style = label.style();
                assert_eq!(style.background, Some(colors.window.into()));
                assert_eq!(style.text_style().color, Some(colors.window_text));
                assert_eq!(
                    style.size.height,
                    Some((height - 2. * ui.metrics.layout.divider).into())
                );
            }
        }
    }

    #[test]
    fn simulated_tile_drag_pans_and_suppresses_selection_even_after_returning_to_origin() {
        let view =
            View::new(TimeSpan::new(TimeOfDay::hm(8, 0), TimeOfDay::hm(12, 0))).expect("view");
        let mut gesture = PanGesture::new(240., view);
        assert_eq!(gesture.move_to(239.), None);
        assert!(gesture.selects(), "small pointer jitter is a click");
        let panned = gesture
            .panned_to(120., 480., TimeSpan::DAY)
            .expect("drag pans");
        assert_eq!(panned.span().start(), TimeOfDay::hm(9, 0));
        assert!(!gesture.selects(), "drag must not select a tile");
        gesture.move_to(240.);
        assert!(!gesture.selects(), "returning to the origin remains a drag");
        assert!(
            PanGesture::new(240., view).selects(),
            "the next click may select"
        );
    }
}
