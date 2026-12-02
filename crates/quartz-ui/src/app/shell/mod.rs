//! The application shell: title bar, navigation, pages and the right-hand details panel (07 section 2).

mod adjudicate_panel;
mod annotation_editor;
mod app_icons;
mod calendar;
mod charts;
mod details;
mod details_more;
mod live;
mod live_details;
mod nav;
mod pending;
mod policy_tree;
#[cfg(feature = "preview")]
mod preview;
mod progress;
mod ranking;
mod rule_editor;
mod rule_import;
mod rules;
mod selfreg;
mod settings;
mod stat_grid;
mod timeline;
mod today;
mod unclassified;
mod week;

use std::{fmt, rc::Rc};

use gpui_kit::{
    AnyElement, App, Bounds, Canvas, Context, Div, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render, ScrollHandle, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, component::ActiveTheme as _,
    deferred, div, prelude::FluentBuilder as _, px,
};

use super::{
    measure::TextMeasure,
    metrics::Ramp,
    tokens::Tokens,
    widgets::{RampExt as _, Widgets},
};
use crate::{
    format::{Formatter, Msg},
    layout::{NavLayout, PanelPlacement, PanelState, ShellLayout},
    model::{Day, DaySource, Details, DetailsSubject, RankingKind, SegmentId, TimeOfDay},
    text_scale::{LiveTextScale, TextScaleChange},
    timeline_scale::{ScaleFactor, View},
};

/// Query generations retained across window destruction to reject late replies from older windows.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct QueryGenerations {
    pub day: crate::link::DayGeneration,
    pub details: crate::link::DetailGeneration,
}
impl QueryGenerations {
    pub(crate) fn next(self) -> Self {
        Self {
            day: self.day.next(),
            details: self.details.next(),
        }
    }
}
/// Top-level pages of the navigation (07 section 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Page {
    Today,
    Week,
    Rules,
    SelfReg,
    Settings,
}

impl Page {
    /// Pages listed at the top of the navigation; settings sits at the bottom.
    const NAV_ITEMS: [Self; 4] = [Self::Today, Self::Week, Self::SelfReg, Self::Rules];

    /// Navigation icon.
    const fn icon(self) -> super::icons::NavigationIcon {
        match self {
            Self::Today => super::icons::NavigationIcon::CalendarToday,
            Self::Week => super::icons::NavigationIcon::CalendarWorkWeek,
            Self::Rules => super::icons::NavigationIcon::TagMultiple,
            Self::SelfReg => super::icons::NavigationIcon::TargetArrow,
            Self::Settings => super::icons::NavigationIcon::Settings,
        }
    }

    /// Navigation label and page title.
    const fn label(self) -> Msg {
        match self {
            Self::Today => Msg::NavToday,
            Self::Week => Msg::NavWeek,
            Self::Rules => Msg::NavRules,
            Self::SelfReg => Msg::NavSelfreg,
            Self::Settings => Msg::NavSettings,
        }
    }

    /// Element id of the navigation item.
    const fn element_id(self) -> &'static str {
        match self {
            Self::Today => "nav-today",
            Self::Week => "nav-week",
            Self::Rules => "nav-rules",
            Self::SelfReg => "nav-selfreg",
            Self::Settings => "nav-settings",
        }
    }
}

/// Which tracks the timeline shows below the category main track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum LaneMode {
    Swimlanes,
    CategoryOnly,
}

/// Visible time range of the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum RangeChoice {
    /// First to last activity with 15 minutes of margin (07 section 4.1).
    Activity,
    FullDay,
    /// A view reached by zooming; never empty.
    Zoomed(View),
}

/// What the pointer is over in the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum HoverTarget {
    Segment(SegmentId),
    /// The main-track block starting at this time; main-track blocks never overlap.
    MainBlock(TimeOfDay),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Hover {
    pub(crate) target: HoverTarget,
    pub(crate) position: Point<Pixels>,
}

/// What the pages need to know about the current frame.
#[derive(Debug)]
pub(super) struct Frame<'a> {
    pub(super) measure: &'a TextMeasure<'a>,
    pub(super) arrangement: crate::layout::ChartArrangement,
    pub(super) focus_two_columns: bool,
}

/// What a bounds-driven layer sees when it builds its elements during prepaint.
pub(super) struct LayerCx<'a> {
    pub(super) shell: &'a AppShell,
    pub(super) entity: &'a Entity<AppShell>,
    /// The laid-out bounds of the layer, in window coordinates.
    pub(super) bounds: Bounds<Pixels>,
    pub(super) window: &'a Window,
    pub(super) app: &'a App,
}

impl fmt::Debug for LayerCx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayerCx")
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}

impl LayerCx<'_> {
    /// Runs `build` with the widgets, text measure and window scale factor of this frame.
    pub(super) fn with_ui<R>(
        &self,
        build: impl FnOnce(&Widgets<'_>, &TextMeasure<'_>, ScaleFactor) -> R,
    ) -> R {
        let tokens = crate::app::system_theme::SystemTheme::tokens(self.app);
        let theme = self.app.theme();
        let ui = Widgets::new(&tokens, theme.mode, self.shell.text_scale.current());
        let measure = TextMeasure::new(self.window, ui, theme.font_family.clone());
        let scale = ScaleFactor::try_new(self.window.scale_factor())
            .expect("GPUI reports a positive, finite window scale factor");
        build(&ui, &measure, scale)
    }

    /// A listener that runs `handler` on the shell, as `Context::listener` does for the
    /// render-time elements.
    pub(super) fn listen<E>(
        &self,
        handler: impl Fn(&mut AppShell, &E, &mut Window, &mut Context<AppShell>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        self.window.listener_for(self.entity, handler)
    }
}

impl AppShell {
    /// A canvas filling its parent whose elements are built from the parent's laid-out bounds,
    /// during prepaint of the same frame. Nothing is measured one frame late and nothing
    /// requests a frame by itself: the layer repaints exactly when its parent does.
    pub(super) fn bounds_layer(
        &self,
        cx: &Context<Self>,
        build: impl FnOnce(&LayerCx<'_>) -> AnyElement + 'static,
    ) -> Canvas<AnyElement> {
        let entity = cx.entity();
        canvas(
            move |bounds, window, app| {
                let mut element = {
                    let shell = entity.read(app);
                    build(&LayerCx {
                        shell,
                        entity: &entity,
                        bounds,
                        window,
                        app,
                    })
                };
                element.prepaint_as_root(bounds.origin, bounds.size.into(), window, app);
                element
            },
            |_, mut element, window, app| element.paint(window, app),
        )
        .absolute()
        .size_full()
    }
}

/// Initial state of the shell, so a preview can open any page.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ShellInit {
    pub(crate) day: Day,
    pub(crate) formatter: Formatter,
    pub(crate) tokens: Rc<Tokens>,
    pub(crate) page: Page,
    pub(crate) details: Option<DetailsSubject>,
    /// The visible time range the timeline opens with.
    pub(crate) range: RangeChoice,
    /// The text scale the window opens with and where later values come from.
    pub(crate) text_scale: LiveTextScale,
}

/// The open details sidebar: its subject and the content computed when it opened.
#[derive(Debug)]
enum PanelContent {
    Fixture(Details),
    Live(live_details::LivePanel),
}
#[derive(Debug)]
struct OpenDetails {
    subject: DetailsSubject,
    content: PanelContent,
}

impl OpenDetails {
    fn span(&self, day: &Day) -> Option<crate::model::TimeSpan> {
        match &self.content {
            PanelContent::Fixture(details) => {
                details.interval.as_ref().map(|interval| interval.span)
            }
            PanelContent::Live(panel) => match &panel.request.target {
                crate::link::DetailTarget::Segment { range, .. } => day.span_for_utc(*range),
                crate::link::DetailTarget::App(_) | crate::link::DetailTarget::Document { .. } => {
                    None
                }
            },
        }
    }
}

/// Whether a GPUI text input entity needs to be updated from its view model during render.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum InputSyncState {
    #[default]
    Synced,
    NeedsSync,
}

/// Root view of the main window; headless controller tests supply unit focus handles.
#[derive(Debug)]
pub(crate) struct AppShell<Focus = FocusHandle> {
    app_icons: app_icons::AppIcons,
    live: Option<live::LivePage>,
    #[cfg(feature = "preview")]
    preview: Option<preview::PreviewDay>,
    component_gallery: bool,
    templates_gallery: bool,
    preview_scroll: Option<ScrollHandle>,
    calendar: Option<calendar::CalendarMonth>,
    day: Day,
    formatter: Formatter,
    tokens: Rc<Tokens>,
    page: Page,
    /// The navigation the user chose; the layout may show the rail instead (07 section 2).
    nav: NavLayout,
    details: Option<OpenDetails>,
    detail_generation: crate::link::DetailGeneration,
    text_scale: LiveTextScale,
    /// Scroll position of the details panel, kept across beside and overlay placement.
    details_scroll: ScrollHandle,
    settings_scroll: ScrollHandle,
    settings_active_group: usize,
    settings_scroll_target: Option<usize>,
    settings_index_open: bool,
    settings_backups_expanded: bool,
    rules_compact_detail: bool,
    rules_collapsed: std::collections::BTreeSet<String>,
    rules_menu: Option<rules::RulesMenu>,
    category_drag_gap: Option<(quartz_protocol::Uuid, bool)>,
    /// The placement the previous frame used, to notice when the panel starts to float.
    placement: PanelPlacement,
    /// Focus of the details panel, so `Esc` reaches it while it floats.
    panel_focus: Focus,
    /// Focus of the main area, where it returns when the panel closes.
    root_focus: Focus,
    rules: crate::model::RulesPage,
    rules_focus: Focus,
    category_name_input: Option<Entity<gpui_kit::component::input::InputState>>,
    category_name_focused: bool,
    rule_editor: crate::model::RuleEditor,
    rule_editor_key_input: Option<Entity<gpui_kit::component::input::InputState>>,
    rule_editor_text_input: Option<Entity<gpui_kit::component::input::EditorState>>,
    rule_editor_key_sync: InputSyncState,
    rule_editor_text_sync: InputSyncState,
    rule_editor_diagnostics: Vec<quartz_protocol::rules::RuleDiagnostic>,
    rule_editor_diagnostic_palette: Option<(gpui_kit::Hsla, gpui_kit::Hsla)>,
    rule_editor_gutter: Option<gpui_kit::base::input::GutterDecorationCollection>,
    rule_editor_error_background: Option<gpui_kit::base::input::RangeDecorationCollection>,
    rule_editor_validate_task: Option<gpui_kit::Task<()>>,
    rule_import: crate::model::RuleImport,
    rule_import_text_input: Option<Entity<gpui_kit::component::input::EditorState>>,
    rule_import_text_sync: InputSyncState,
    rule_import_validate_task: Option<gpui_kit::Task<()>>,
    unclassified: crate::model::UnclassifiedQueue,
    unclassified_search_input: Option<Entity<gpui_kit::component::input::InputState>>,
    unclassified_search_sync: InputSyncState,
    unclassified_query_task: Option<gpui_kit::Task<()>>,
    week: crate::model::WeekPage,
    settings: crate::model::SettingsPage,
    selfreg: crate::model::selfreg::SelfRegPage,
    selfreg_view: selfreg::View,
    adjudication: adjudicate_panel::Adjudication,
    selfreg_settings: crate::model::selfreg::settings::SelfregSettingsCard,
    selfreg_inputs: settings::selfreg::SelfregInputs,
    settings_language_select: Option<
        Entity<
            gpui_kit::component::select::SelectState<
                Vec<settings::SelectOption<quartz_protocol::settings::UiLanguageSetting>>,
            >,
        >,
    >,
    settings_hour_cycle_select: Option<
        Entity<
            gpui_kit::component::select::SelectState<
                Vec<settings::SelectOption<quartz_protocol::settings::HourCycleSetting>>,
            >,
        >,
    >,
    settings_first_weekday_select: Option<
        Entity<
            gpui_kit::component::select::SelectState<
                Vec<settings::SelectOption<quartz_protocol::settings::FirstDayOfWeekSetting>>,
            >,
        >,
    >,
    settings_retention_select: Option<
        Entity<
            gpui_kit::component::select::SelectState<
                Vec<settings::SelectOption<quartz_protocol::settings::TitleRetention>>,
            >,
        >,
    >,
    settings_selects_sync: InputSyncState,
    settings_calendar: Option<settings::SettingsCalendar>,
    annotation_editor: crate::model::AnnotationEditor,
    annotation_start_input: Option<Entity<gpui_kit::component::input::InputState>>,
    annotation_end_input: Option<Entity<gpui_kit::component::input::InputState>>,
    annotation_label_input: Option<Entity<gpui_kit::component::input::InputState>>,
    annotation_note_input: Option<Entity<gpui_kit::component::input::TextareaState>>,
    annotation_inputs_sync: InputSyncState,
    pending_leave_page: Option<Page>,
    ranking: RankingKind,
    lanes: LaneMode,
    range: RangeChoice,
    hover: Option<Hover>,
    plot_origin_x: Option<f32>,
    plot_origin_y: Option<Pixels>,
    plot_width: Option<f32>,
    drag_mode: timeline::TimelineDragMode,
    pan: Option<timeline::PanGesture>,
    range_select: Option<crate::timeline_scale::RangeSelectGesture>,
    segment_menu: Option<timeline::SegmentContextMenu>,
    today_menu: Option<today::TodayMenu>,
    delete_related: Option<details_more::DeleteRelated>,
    selected_range: Option<crate::link::UtcRange>,
    selection_inputs: Option<timeline::SelectionInputs>,
}

impl AppShell {
    pub(crate) fn query_generations(&self) -> QueryGenerations {
        QueryGenerations {
            day: self
                .live
                .as_ref()
                .map_or_else(Default::default, |live| live.generation),
            details: self.detail_generation,
        }
    }
    pub(crate) fn resume_queries(&mut self, previous: QueryGenerations) {
        let next = previous.next();
        if let Some(live) = &mut self.live {
            live.generation = next.day;
        }
        self.detail_generation = next.details;
    }
    /// Builds the shell from its initial state; re-reads the text size whenever `window` is
    /// activated, since Windows has no notification the window can rely on while in the background.
    #[must_use]
    pub(crate) fn new(init: ShellInit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_activation(window, |this, _, cx| {
            this.refresh_text_scale(cx);
        })
        .detach();
        let details = init
            .details
            .and_then(|subject| open_details(&init.day, subject));
        Self {
            app_icons: Default::default(),
            live: None,
            #[cfg(feature = "preview")]
            preview: None,
            component_gallery: false,
            templates_gallery: false,
            preview_scroll: None,
            calendar: None,
            day: init.day,
            formatter: init.formatter,
            tokens: init.tokens,
            page: init.page,
            nav: NavLayout::Expanded,
            details,
            detail_generation: crate::link::DetailGeneration::default(),
            text_scale: init.text_scale,
            details_scroll: ScrollHandle::new(),
            settings_scroll: ScrollHandle::new(),
            settings_active_group: 0,
            settings_scroll_target: None,
            settings_index_open: false,
            settings_backups_expanded: true,
            rules_compact_detail: false,
            rules_collapsed: Default::default(),
            rules_menu: None,
            category_drag_gap: None,
            placement: PanelPlacement::Closed,
            panel_focus: cx.focus_handle(),
            root_focus: cx.focus_handle(),
            rules: crate::model::RulesPage::new(),
            rules_focus: cx.focus_handle(),
            category_name_input: None,
            category_name_focused: false,
            rule_editor: crate::model::RuleEditor::new(),
            rule_editor_key_input: None,
            rule_editor_text_input: None,
            rule_editor_key_sync: InputSyncState::Synced,
            rule_editor_text_sync: InputSyncState::Synced,
            rule_editor_diagnostics: Vec::new(),
            rule_editor_diagnostic_palette: None,
            rule_editor_gutter: None,
            rule_editor_error_background: None,
            rule_editor_validate_task: None,
            rule_import: crate::model::RuleImport::new(),
            rule_import_text_input: None,
            rule_import_text_sync: InputSyncState::Synced,
            rule_import_validate_task: None,
            unclassified: crate::model::UnclassifiedQueue::new(),
            unclassified_search_input: None,
            unclassified_search_sync: InputSyncState::Synced,
            unclassified_query_task: None,
            week: crate::model::WeekPage::new(),
            settings: crate::model::SettingsPage::new(),
            selfreg: Default::default(),
            selfreg_view: Default::default(),
            adjudication: Default::default(),
            selfreg_settings: Default::default(),
            selfreg_inputs: Default::default(),
            settings_language_select: None,
            settings_hour_cycle_select: None,
            settings_first_weekday_select: None,
            settings_retention_select: None,
            settings_selects_sync: InputSyncState::Synced,
            settings_calendar: None,
            annotation_editor: crate::model::AnnotationEditor::new(),
            annotation_start_input: None,
            annotation_end_input: None,
            annotation_label_input: None,
            annotation_note_input: None,
            annotation_inputs_sync: InputSyncState::Synced,
            pending_leave_page: None,
            ranking: RankingKind::default(),
            lanes: LaneMode::Swimlanes,
            range: init.range,
            hover: None,
            plot_origin_x: None,
            plot_origin_y: None,
            plot_width: None,
            drag_mode: timeline::TimelineDragMode::default(),
            pan: None,
            range_select: None,
            segment_menu: None,
            today_menu: None,
            delete_related: None,
            selected_range: None,
            selection_inputs: None,
        }
    }

    /// Shows the tooltip of `segment` as if the pointer were at `position`.
    #[cfg_attr(
        all(not(test), not(feature = "preview")),
        expect(dead_code, reason = "used by preview fixtures and their model tests")
    )]
    pub(crate) fn show_tooltip(&mut self, segment: SegmentId, position: Point<Pixels>) {
        self.hover = Some(Hover {
            target: HoverTarget::Segment(segment),
            position,
        });
    }

    /// The subject of the open details sidebar.
    fn details_subject(&self) -> Option<DetailsSubject> {
        self.details
            .as_ref()
            .and_then(|details| match &details.content {
                PanelContent::Fixture(_) => Some(details.subject),
                PanelContent::Live(panel) => (self.day.detail_request(details.subject).as_ref()
                    == Some(&panel.request))
                .then_some(details.subject),
            })
    }

    /// Right-side surfaces sharing `shell.tsx::Panel` participate in the same layout decision.
    fn has_side_panel(&self) -> bool {
        (self.page == Page::Rules
            && self.rules.active_tab() == crate::model::RulesTab::Categories
            && self.rules.category_editor().is_some())
            || self.details.is_some()
            || self.annotation_editor.is_panel_open()
            || (self.page == Page::SelfReg && self.selfreg_view.form.is_some())
            || self.adjudication_open()
            || matches!(
                self.selfreg_view.panel,
                Some(selfreg::PolicyPanel::Settle(_))
            )
            || self.page == Page::Settings
                && matches!(
                    self.selfreg_settings.dialog,
                    crate::model::selfreg::settings::SourceDialog::Create(_)
                )
    }

    /// The layout of a window `window` wide with the current navigation choice and panel.
    fn layout_in(&self, window: &Window) -> ShellLayout {
        let has_panel = self.has_side_panel();
        let panel = if has_panel {
            PanelState::Open
        } else {
            PanelState::Closed
        };
        ShellLayout::resolve(
            f32::from(window.viewport_size().width),
            self.nav,
            panel,
            &self.tokens.metrics().shell_sizes(),
        )
    }

    /// Re-reads the text size (see [`LiveTextScale::refresh`]).
    fn refresh_text_scale(&mut self, cx: &mut Context<Self>) {
        if self.text_scale.refresh() == TextScaleChange::Changed {
            cx.notify();
        }
    }

    /// Notes the placement of this frame. When the panel starts to float, the tooltip of the
    /// content below it is dropped and the keyboard focus moves into the panel, so `Esc` reaches
    /// it whether it opened floating or a resize made it float (07 section 2.2).
    fn enter_placement(
        &mut self,
        placement: PanelPlacement,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let previous = std::mem::replace(&mut self.placement, placement);
        if placement == PanelPlacement::Overlay && previous != PanelPlacement::Overlay {
            self.hover = None;
            let focus = self.panel_focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        } else if placement == PanelPlacement::Closed && previous != PanelPlacement::Closed {
            let focus = self.root_focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
    }

    fn select(&mut self, subject: DetailsSubject, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.day.source(), DaySource::Live(_)) {
            self.select_live_details(subject, cx);
        } else {
            self.details = open_details(&self.day, subject);
        }
        let _ = self
            .annotation_editor
            .select_tab(crate::model::TodayPanelTab::Details);
        self.hover = None;
        self.segment_menu = None;
        if self.details.is_some() {
            window.focus(&self.panel_focus, cx);
        }
        cx.notify();
    }

    fn close_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Rules
            && self.rules.category_editor().is_some()
            && self.rules.category_mutating() == crate::model::MutationActivity::Busy
        {
            return;
        }
        self.segment_menu = None;
        self.rules.close_category_editor();
        self.cancel_details(cx);
        self.annotation_editor.close_panel();
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    /// Closes the panel on `Esc` while it floats over the main area (07 section 2.2).
    fn dismiss_overlay_on_escape(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            if self.dismiss_timeline_transient(cx) {
                cx.stop_propagation();
                return;
            }
            if self.has_side_panel() {
                if self.annotation_editor.is_panel_open()
                    && self.annotation_editor.active_tab()
                        == crate::model::TodayPanelTab::Annotations
                {
                    self.handle_annotations_escape(window, cx);
                } else {
                    self.close_details(window, cx);
                }
                cx.stop_propagation();
            }
        }
    }

    fn toggle_nav(&mut self, cx: &mut Context<Self>) {
        self.nav = self.nav.toggled();
        cx.notify();
    }

    fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == Page::Settings && !self.selfreg_settings.can_close_dialog() {
            return;
        }
        if self.page == Page::SelfReg && self.selfreg_view.busy {
            return;
        }
        if page == Page::SelfReg && !self.selfreg_visible() {
            return;
        }
        if self.page == Page::SelfReg && page != self.page && self.selfreg_view.dirty {
            self.selfreg_view.leave = Some(page);
            cx.notify();
            return;
        }
        if self.page != page {
            if self.page == Page::Rules && self.rule_editor.is_open() {
                match self
                    .rule_editor
                    .request_leave(crate::model::LeaveTarget::LeavePage)
                {
                    crate::model::LeaveDecision::Proceed(_) => {
                        self.rule_editor_validate_task = None;
                        self.pending_leave_page = None;
                    }
                    crate::model::LeaveDecision::NeedsConfirm => {
                        self.pending_leave_page = Some(page);
                        cx.notify();
                        return;
                    }
                    crate::model::LeaveDecision::Busy => {
                        return;
                    }
                }
            }
            if self.page == Page::Rules && self.rule_import.is_open() {
                if self.rule_import.session().is_some_and(|session| {
                    session.importing == crate::model::MutationActivity::Busy
                }) {
                    return;
                }
                self.close_rule_import_silently();
            }
            if self.page == Page::SelfReg && page != self.page {
                self.close_policy_panel();
                self.close_review_state();
            }
            if self.page == Page::Settings {
                self.close_source_dialog(cx);
            }
            self.page = page;
            self.hover = None;
            self.pan = None;
            self.range_select = None;
            self.segment_menu = None;
            self.settings_calendar = None;
            self.settings_index_open = false;
            self.cancel_details(cx);
            self.annotation_editor.close_panel();
            if page == Page::Rules {
                self.open_rules_page(cx);
            }
            if page == Page::Week {
                self.open_week_page(cx);
            }
            if page == Page::SelfReg {
                self.open_selfreg_page(cx);
                if matches!(self.selfreg_view.form, Some(selfreg::Form::Policy(_))) {
                    self.load_policy_rule_choices(cx);
                }
            }
            if page == Page::Settings {
                self.open_settings_page(cx);
            }
            cx.notify();
        }
    }

    fn set_hover(&mut self, target: HoverTarget, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.hover.map(|hover| hover.target) != Some(target) {
            self.hover = Some(Hover { target, position });
            cx.notify();
        }
    }

    fn clear_hover(&mut self, target: HoverTarget, cx: &mut Context<Self>) {
        if self.hover.map(|hover| hover.target) == Some(target) {
            self.hover = None;
            cx.notify();
        }
    }
}

/// Opens the details of `subject`; `None` when it is not part of `day`, so no panel is open.
fn open_details(day: &Day, subject: DetailsSubject) -> Option<OpenDetails> {
    day.fixture_details(subject).map(|content| OpenDetails {
        subject,
        content: PanelContent::Fixture(content),
    })
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.bind_icon_view(cx);
        self.sync_rule_editor_inputs_if_needed(window, cx);
        self.sync_rule_import_input_if_needed(window, cx);
        self.sync_unclassified_search_input_if_needed(window, cx);
        self.sync_annotation_inputs_if_needed(window, cx);
        self.sync_selection_inputs(window, cx);
        self.sync_settings_selects_if_needed(window, cx);
        self.sync_adjudication(window, cx);
        self.sync_selfreg_inputs(window, cx);
        let (font_family, mode) = {
            let theme = cx.theme();
            (theme.font_family.clone(), theme.mode)
        };
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let ui = Widgets::new(&tokens, mode, self.text_scale.current());
        if self.component_gallery || self.templates_gallery {
            let title = if self.templates_gallery {
                "Quartz · 页面模板"
            } else {
                "Quartz · 组件库"
            };
            let gallery = if self.templates_gallery {
                ui.templates_gallery()
            } else {
                ui.component_gallery()
            };
            return div()
                .flex()
                .flex_col()
                .size_full()
                .font_family(font_family)
                .child(ui.title_bar(title.into(), window))
                .child(div().flex_1().min_h(px(0.)).child(
                    gallery.when_some(self.preview_scroll.as_ref(), |gallery, scroll| {
                        gallery.track_scroll(scroll)
                    }),
                ));
        }
        let layout = self.layout_in(window);
        self.enter_placement(layout.panel, window, cx);
        let measure = TextMeasure::new(window, ui, font_family.clone());
        let frame = Frame {
            measure: &measure,
            focus_two_columns: layout.effective_width(
                f32::from(window.viewport_size().width),
                ui.text_scale.for_gpui(),
                &ui.metrics.shell_sizes(),
            ) >= 640.,
            arrangement: layout.arrangement(
                f32::from(window.viewport_size().width),
                ui.text_scale.for_gpui(),
                &ui.metrics.shell_sizes(),
            ),
        };
        let page = match self.page {
            Page::Today => self.render_today(&ui, &frame, cx).into_any_element(),
            Page::Week => self.render_week(&ui, &frame, cx).into_any_element(),
            Page::Rules => self.render_rules(&ui, &frame, cx).into_any_element(),
            Page::SelfReg => self.render_selfreg(&ui, &frame, cx).into_any_element(),
            Page::Settings => self
                .render_settings(&ui, frame.arrangement, window, cx)
                .into_any_element(),
        };
        let measure = TextMeasure::new(window, ui, font_family.clone());
        let suppress_tooltip = self.segment_menu.is_some()
            || self
                .range_select
                .is_some_and(crate::timeline_scale::RangeSelectGesture::is_dragging);
        let tooltip = match (self.page, layout.panel, suppress_tooltip) {
            (Page::Today, PanelPlacement::Closed | PanelPlacement::Beside, false) => {
                self.render_tooltip(&ui)
            }
            (Page::Today, _, _)
            | (Page::Week | Page::Rules | Page::SelfReg | Page::Settings, _, _) => None,
        };
        let segment_menu = (self.page == Page::Today)
            .then(|| self.render_segment_context_menu(&ui, cx))
            .flatten();
        let source_panel = self.page == Page::Settings
            && matches!(
                self.selfreg_settings.dialog,
                crate::model::selfreg::settings::SourceDialog::Create(_)
            );
        let panel = if self.page == Page::Rules
            && self.rules.active_tab() == crate::model::RulesTab::Categories
            && self.rules.category_editor().is_some()
        {
            self.rules
                .category_editor()
                .map(|draft| self.render_category_editor_pane(&ui, draft, layout.panel, cx))
        } else if self.page == Page::SelfReg
            && matches!(self.selfreg_view.form, Some(selfreg::Form::Chain(_)))
        {
            Some(self.render_chain_panel(&ui, layout.panel, cx))
        } else if self.page == Page::SelfReg
            && matches!(self.selfreg_view.form, Some(selfreg::Form::Policy(_)))
        {
            Some(self.render_policy_form_panel(&ui, layout.panel, cx))
        } else if matches!(
            self.selfreg_view.panel,
            Some(selfreg::PolicyPanel::Settle(_))
        ) {
            self.render_policy_panel(&ui, layout.panel, cx)
        } else if self.adjudication_open() {
            Some(self.render_adjudicate_panel(&ui, layout.panel, cx))
        } else if self.annotation_editor.is_panel_open()
            && self.annotation_editor.active_tab() == crate::model::TodayPanelTab::Annotations
        {
            Some(self.render_annotations_panel(&ui, layout.panel, cx))
        } else {
            self.details.as_ref().map(|details| match &details.content {
                PanelContent::Fixture(content) => {
                    self.render_details(&ui, &measure, content, layout.panel, cx)
                }
                PanelContent::Live(panel) => {
                    self.render_live_details(&ui, &measure, panel, layout.panel, cx)
                }
            })
        };
        let panel = if source_panel {
            self.render_source_dialog(&ui, layout.panel, window, cx)
        } else {
            panel.map(IntoElement::into_any_element)
        };
        let (beside, overlay) = match layout.panel {
            PanelPlacement::Closed => (None, None),
            PanelPlacement::Beside => (panel, None),
            PanelPlacement::Overlay => (None, panel),
        };
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.root_focus)
            .on_any_mouse_down(cx.listener(|this, _, _, cx| {
                if this.settings_index_open {
                    this.settings_index_open = false;
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && this.settings_index_open {
                    this.settings_index_open = false;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape" && this.selfreg_view.panel.is_some() {
                    if !this.selfreg_view.busy {
                        this.close_policy_panel();
                        cx.notify();
                    }
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape" && this.adjudication.copy.is_some() {
                    this.adjudication.copy = None;
                    this.adjudication.copy_text = None;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape"
                    && (this.selfreg_view.start_flyout.is_some()
                        || this.selfreg_view.menu.is_some()
                        || this.selfreg_view.leave.is_some())
                {
                    this.selfreg_view.start_flyout = None;
                    this.selfreg_view.menu = None;
                    this.selfreg_view.leave = None;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape"
                    && this.page == Page::SelfReg
                    && this.selfreg_view.form.is_some()
                {
                    this.cancel_chain_form(cx);
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape" && this.adjudication_open() {
                    this.close_review(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if this.page == Page::SelfReg && this.selfreg_tree_key(&event.keystroke.key) {
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if this.page == Page::SelfReg
                    && event.keystroke.modifiers.control
                    && matches!(event.keystroke.key.as_str(), "pageup" | "pagedown")
                {
                    this.select_selfreg_tab(if this.selfreg_view.tab == selfreg::Tab::Focus {
                        selfreg::Tab::Policies
                    } else {
                        selfreg::Tab::Focus
                    });
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if this.handle_selfreg_key(event, cx) {
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape" {
                    if this.page == Page::Settings
                        && (!matches!(
                            this.settings.retention_confirm(),
                            crate::model::RetentionConfirm::None
                        ) || !matches!(
                            this.settings.delete_confirm(),
                            crate::model::DeleteRangeConfirm::None
                        ))
                    {
                        this.cancel_title_retention(cx);
                        this.cancel_delete_range(cx);
                        cx.stop_propagation();
                        return;
                    }
                    if this.dismiss_timeline_transient(cx) {
                        cx.stop_propagation();
                        return;
                    }
                    if this.calendar.take().is_some() {
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if this.settings_calendar.take().is_some() {
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                }
                if this.page == Page::Today
                    && this.handle_today_key(event, cx) == rules::KeyHandled::Handled
                {
                    cx.stop_propagation();
                    return;
                }
                if this.page == Page::Rules
                    && this.handle_rules_key(event, cx) == rules::KeyHandled::Handled
                {
                    cx.stop_propagation();
                }
            }))
            .bg(ui.palette.window_background)
            .text_color(ui.palette.text_primary)
            .font_family(font_family)
            .ramp(&ui, Ramp::Body)
            .child(ui.title_bar(self.formatter.text(Msg::AppName), window))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.))
                    .child(self.render_nav(&ui, layout, cx))
                    .child(
                        div()
                            .id("main-area")
                            .flex()
                            .flex_row()
                            .flex_1()
                            .min_w(px(0.))
                            .h_full()
                            .bg(ui.palette.fill_layer)
                            .border_t_1()
                            .border_l_1()
                            .border_color(ui.palette.stroke_card)
                            .rounded_tl(ui.metrics.radius.card)
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h_full()
                                    .child(page),
                            )
                            .children(beside),
                    ),
            )
            .children(overlay.map(|panel| deferred(self.overlay_layer(&ui, layout.nav, panel, cx))))
            .children(tooltip.map(deferred))
            .children(segment_menu.map(deferred))
            .children(self.render_today_menu(&ui, cx).map(deferred))
            .children(self.render_rules_menu(&ui, cx).map(deferred))
            .children(self.render_delete_related_dialog(&ui, cx).map(deferred))
            .children(self.render_settings_dialog(&ui, cx).map(deferred))
            .children(self.render_focus_dialog(&ui, cx).map(deferred))
            .children(self.render_policy_dialog(&ui, cx).map(deferred))
            .children(
                (!source_panel)
                    .then(|| self.render_source_dialog(&ui, layout.panel, window, cx))
                    .flatten()
                    .map(deferred),
            )
    }
}

impl AppShell {
    /// The floating details panel with the transparent layer that dismisses it on a click
    /// outside; the layer starts below the title bar so window buttons and dragging keep working
    /// (07 section 2.2).
    fn overlay_layer(
        &self,
        ui: &Widgets<'_>,
        nav: NavLayout,
        panel: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("details-scrim")
            .absolute()
            .top(ui.metrics.layout.title_bar_height)
            .left(ui.metrics.nav_width(nav))
            .right(px(0.))
            .bottom(px(0.))
            .occlude()
            .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                if this.page == Page::Settings
                    && matches!(
                        this.selfreg_settings.dialog,
                        crate::model::selfreg::settings::SourceDialog::Create(_)
                    )
                {
                    this.close_source_dialog(cx);
                } else if this.selfreg_view.panel.is_some() {
                    if !this.selfreg_view.busy {
                        this.close_policy_panel();
                        cx.notify();
                    }
                } else if this.page == Page::SelfReg && this.selfreg_view.form.is_some() {
                    if !this.selfreg_view.busy {
                        this.cancel_chain_form(cx);
                    }
                } else if this.adjudication_open() {
                    this.close_review(window, cx);
                } else {
                    this.close_details(window, cx);
                }
            }))
            .child(
                div()
                    .absolute()
                    .top(px(0.))
                    .right(px(0.))
                    .bottom(px(0.))
                    .occlude()
                    .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                    .child(panel),
            )
    }
}
