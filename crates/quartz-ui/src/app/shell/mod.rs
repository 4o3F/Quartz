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
mod rules_screen;
mod selfreg;
mod selfreg_screen;
mod settings;
mod settings_host;
mod settings_screen;
mod side_panel;
mod stat_grid;
mod synced_input;
mod timeline;
mod today;
mod today_screen;
mod unclassified;
mod week;
mod week_host;
mod week_screen;

#[cfg(any(test, feature = "preview"))]
use crate::model::Details;

#[cfg(feature = "preview")]
use gpui_kit::{StatefulInteractiveElement as _, prelude::FluentBuilder as _};

use std::{fmt, rc::Rc};

use rules_screen::RulesScreen;
use selfreg_screen::SelfRegScreen;
use settings_screen::SettingsScreen;
use today_screen::TodayScreen;
use week_screen::WeekScreen;

use gpui_kit::{
    AnyElement, App, Bounds, Canvas, Context, Div, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render, ScrollHandle, Stateful,
    Styled as _, Window, canvas, component::ActiveTheme as _, deferred, div, px,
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
    model::{Day, DaySource, DetailsSubject, SegmentId, TimeOfDay},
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
    #[cfg(any(test, feature = "preview"))]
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
            #[cfg(any(test, feature = "preview"))]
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

/// Root view of the main window; headless controller tests supply unit focus handles.
#[derive(Debug)]
pub(crate) struct AppShell<
    Focus = FocusHandle,
    Settings = Entity<SettingsScreen>,
    Week = Entity<WeekScreen>,
> {
    app_icons: app_icons::AppIcons,
    live: Option<live::LivePage>,
    #[cfg(feature = "preview")]
    preview: Option<preview::PreviewDay>,
    #[cfg(feature = "preview")]
    component_gallery: bool,
    #[cfg(feature = "preview")]
    templates_gallery: bool,
    preview_scroll: Option<ScrollHandle>,
    today_screen: TodayScreen,
    formatter: Formatter,
    tokens: Rc<Tokens>,
    page: Page,
    /// The navigation the user chose; the layout may show the rail instead (07 section 2).
    nav: NavLayout,
    text_scale: LiveTextScale,
    settings_screen: Settings,
    settings_layers: Option<settings_host::SettingsLayers>,
    selfreg_enabled: Option<bool>,
    side_panel: Option<side_panel::SidePanel>,
    /// The placement the previous frame used, to notice when the panel starts to float.
    placement: PanelPlacement,
    /// Focus of the details panel, so `Esc` reaches it while it floats.
    panel_focus: Focus,
    /// Focus of the main area, where it returns when the panel closes.
    root_focus: Focus,
    rules_screen: RulesScreen,
    rules_focus: Focus,
    week_screen: Week,
    selfreg_screen: SelfRegScreen,
}

impl AppShell {
    pub(crate) fn query_generations(&self) -> QueryGenerations {
        QueryGenerations {
            day: self
                .live
                .as_ref()
                .map_or_else(Default::default, |live| live.generation),
            details: self.today_screen.detail_generation,
        }
    }
    pub(crate) fn resume_queries(&mut self, previous: QueryGenerations) {
        let next = previous.next();
        if let Some(live) = &mut self.live {
            live.generation = next.day;
        }
        self.today_screen.detail_generation = next.details;
    }
    /// Builds the shell from its initial state; re-reads the text size whenever `window` is
    /// activated, since Windows has no notification the window can rely on while in the background.
    #[must_use]
    pub(crate) fn new(init: ShellInit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_activation(window, |this, _, cx| {
            this.refresh_text_scale(cx);
        })
        .detach();
        let today_screen = TodayScreen::new(init.day, init.details, init.range);
        let side_panel = today_screen
            .details
            .as_ref()
            .map(|_| side_panel::SidePanel::Details);
        let (settings_screen, settings_layers) = Self::new_settings(
            settings_screen::SettingsContext {
                formatter: init.formatter,
                tokens: init.tokens.clone(),
                text_scale: init.text_scale.current(),
                today: today_screen.day.date(),
                first_weekday: None,
                hour_cycle: None,
                mode: cx.theme().mode,
            },
            cx,
        );
        let week_screen = Self::new_week(
            week_screen::WeekContext {
                formatter: init.formatter,
                tokens: init.tokens.clone(),
                text_scale: init.text_scale.current(),
                today: today_screen.day.date(),
                first_weekday: None,
                mode: cx.theme().mode,
            },
            cx,
        );
        Self {
            app_icons: Default::default(),
            live: None,
            #[cfg(feature = "preview")]
            preview: None,
            #[cfg(feature = "preview")]
            component_gallery: false,
            #[cfg(feature = "preview")]
            templates_gallery: false,
            preview_scroll: None,
            today_screen,
            formatter: init.formatter,
            tokens: init.tokens,
            page: init.page,
            nav: NavLayout::Expanded,
            text_scale: init.text_scale,
            settings_screen,
            settings_layers: Some(settings_layers),
            selfreg_enabled: None,
            side_panel,
            placement: PanelPlacement::Closed,
            panel_focus: cx.focus_handle(),
            root_focus: cx.focus_handle(),
            rules_screen: RulesScreen::new(),
            rules_focus: cx.focus_handle(),
            week_screen,
            selfreg_screen: SelfRegScreen::new(),
        }
    }

    /// Shows the tooltip of `segment` as if the pointer were at `position`.
    #[cfg(feature = "preview")]
    pub(crate) fn show_tooltip(&mut self, segment: SegmentId, position: Point<Pixels>) {
        self.today_screen.hover = Some(Hover {
            target: HoverTarget::Segment(segment),
            position,
        });
    }

    /// The layout of a window `window` wide with the current navigation choice and panel.
    fn layout_in(&self, window: &Window) -> ShellLayout {
        let has_panel = self.side_panel.is_some();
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

    fn select(&mut self, subject: DetailsSubject, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open_side_panel(side_panel::SidePanel::Details, cx) {
            return;
        }
        if matches!(self.today_screen.day.source(), DaySource::Live(_)) {
            self.select_live_details(subject, cx);
        } else {
            self.today_screen.details = None;
            #[cfg(any(test, feature = "preview"))]
            {
                self.today_screen.details = open_details(&self.today_screen.day, subject);
            }
        }
        self.show_details_tab();
        self.today_screen.hover = None;
        self.today_screen.segment_menu = None;
        if self.today_screen.details.is_some() {
            window.focus(&self.panel_focus, cx);
        }
        cx.notify();
    }

    fn toggle_nav(&mut self, cx: &mut Context<Self>) {
        self.nav = self.nav.toggled();
        cx.notify();
    }

    fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == Page::Settings && !self.settings_screen.read(cx).can_leave() {
            return;
        }
        if self.page == Page::SelfReg && self.selfreg_screen.selfreg.busy {
            return;
        }
        if page == Page::SelfReg && !self.selfreg_visible() {
            return;
        }
        if self.page == Page::SelfReg && page != self.page && self.selfreg_screen.selfreg_view.dirty
        {
            self.selfreg_screen.selfreg_view.leave = Some(page);
            cx.notify();
            return;
        }
        if self.page != page {
            if self.page == Page::Rules && self.rules_screen.rule_editor.is_open() {
                match self
                    .rules_screen
                    .rule_editor
                    .request_leave(crate::model::LeaveTarget::LeavePage)
                {
                    crate::model::LeaveDecision::Proceed(_) => {
                        self.rules_screen.rule_editor_validate_task = None;
                        self.rules_screen.pending_leave_page = None;
                    }
                    crate::model::LeaveDecision::NeedsConfirm => {
                        self.rules_screen.pending_leave_page = Some(page);
                        cx.notify();
                        return;
                    }
                    crate::model::LeaveDecision::Busy => {
                        return;
                    }
                }
            }
            if self.page == Page::Rules && self.rules_screen.rule_import.is_open() {
                if self
                    .rules_screen
                    .rule_import
                    .session()
                    .is_some_and(|session| {
                        session.importing == crate::model::MutationActivity::Busy
                    })
                {
                    return;
                }
                self.rules_screen.close_rule_import_silently();
            }
            if self.page == Page::Settings {
                self.close_settings_source(cx);
            }
            if self.leave_side_panel_page(page) {
                self.send_detail_intent(None, cx);
            }
            if self.page == Page::SelfReg {
                self.close_policy_panel();
            }
            self.page = page;
            self.today_screen.hover = None;
            self.today_screen.pan = None;
            self.today_screen.range_select = None;
            self.today_screen.segment_menu = None;
            self.settings_screen
                .update(cx, |page, cx| page.reset_navigation(cx));

            if page == Page::Rules {
                self.open_rules_page(cx);
            }
            if page == Page::Week {
                self.open_week_page(cx);
            }
            if page == Page::SelfReg {
                if self.selfreg_screen.selfreg_view.form.is_some() {
                    self.open_side_panel(side_panel::SidePanel::SelfregForm, cx);
                }
                self.open_selfreg_page(cx);
                if matches!(
                    self.selfreg_screen.selfreg_view.form,
                    Some(selfreg::Form::Policy(_))
                ) {
                    self.load_policy_rule_choices(cx);
                }
            }
            if page == Page::Settings {
                self.settings_screen
                    .update(cx, |page, cx| page.open_settings_page(cx));
            }
            cx.notify();
        }
    }

    fn set_hover(&mut self, target: HoverTarget, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.today_screen.set_hover(target, position) {
            cx.notify();
        }
    }

    fn clear_hover(&mut self, target: HoverTarget, cx: &mut Context<Self>) {
        if self.today_screen.clear_hover(target) {
            cx.notify();
        }
    }
}

/// Opens the details of `subject`; `None` when it is not part of `day`, so no panel is open.
#[cfg(any(test, feature = "preview"))]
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
        self.sync_adjudication(window, cx);
        self.sync_selfreg_inputs(window, cx);
        let (font_family, mode) = {
            let theme = cx.theme();
            (theme.font_family.clone(), theme.mode)
        };
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let ui = Widgets::new(&tokens, mode, self.text_scale.current());
        #[cfg(feature = "preview")]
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
        self.sync_settings_context(layout, frame.arrangement, cx);
        self.sync_week_context(cx);
        let page = match self.page {
            Page::Today => self.render_today(&ui, &frame, cx).into_any_element(),
            Page::Week => self.week_screen.clone().into_any_element(),
            Page::Rules => self.render_rules(&ui, &frame, cx).into_any_element(),
            Page::SelfReg => self.render_selfreg(&ui, &frame, cx).into_any_element(),
            Page::Settings => self.settings_screen.clone().into_any_element(),
        };
        let measure = TextMeasure::new(window, ui, font_family.clone());
        let suppress_tooltip = self.today_screen.segment_menu.is_some()
            || self
                .today_screen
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
        use side_panel::SidePanel;
        let panel = match self.side_panel {
            Some(SidePanel::CategoryEditor) => {
                self.rules_screen.rules.category_editor().map(|draft| {
                    self.render_category_editor_pane(&ui, draft, layout.panel, cx)
                        .into_any_element()
                })
            }
            Some(SidePanel::SelfregForm) => {
                self.selfreg_screen
                    .selfreg_view
                    .form
                    .as_ref()
                    .map(|form| match form {
                        selfreg::Form::Chain(_) => self
                            .render_chain_panel(&ui, layout.panel, cx)
                            .into_any_element(),
                        selfreg::Form::Policy(_) => self
                            .render_policy_form_panel(&ui, layout.panel, cx)
                            .into_any_element(),
                    })
            }
            Some(SidePanel::PolicySettle) => self
                .render_policy_panel(&ui, layout.panel, cx)
                .map(IntoElement::into_any_element),
            Some(SidePanel::Adjudication) => Some(
                self.render_adjudicate_panel(&ui, layout.panel, cx)
                    .into_any_element(),
            ),
            Some(SidePanel::Annotation) => Some(
                self.render_annotations_panel(&ui, layout.panel, cx)
                    .into_any_element(),
            ),
            Some(SidePanel::Details) => {
                self.today_screen
                    .details
                    .as_ref()
                    .map(|details| match &details.content {
                        #[cfg(any(test, feature = "preview"))]
                        PanelContent::Fixture(content) => self
                            .render_details(&ui, &measure, content, layout.panel, cx)
                            .into_any_element(),
                        PanelContent::Live(panel) => self
                            .render_live_details(&ui, &measure, panel, layout.panel, cx)
                            .into_any_element(),
                    })
            }
            Some(SidePanel::SignalSourceCreate) => self
                .settings_layers
                .as_ref()
                .map(|layers| layers.panel.clone().into_any_element()),
            None => None,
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
                this.settings_screen
                    .update(cx, |page, cx| page.dismiss_index(cx));
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.page == Page::Settings
                    && this
                        .settings_screen
                        .update(cx, |page, cx| page.handle_index_key(event, cx))
                {
                    cx.stop_propagation();
                    return;
                }
                if this.dismiss_shell_side_panel_on_escape(event, window, cx) {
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
                    this.selfreg_screen.select_selfreg_tab(
                        if this.selfreg_screen.selfreg_view.tab == selfreg::Tab::Focus {
                            selfreg::Tab::Policies
                        } else {
                            selfreg::Tab::Focus
                        },
                    );
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if this.page == Page::Settings
                    && this
                        .settings_screen
                        .update(cx, |page, cx| page.handle_key(event, cx))
                {
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape" {
                    if this.dismiss_timeline_transient(cx) {
                        cx.stop_propagation();
                        return;
                    }
                    if this.today_screen.calendar.take().is_some() {
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if this.page == Page::Settings
                        && this
                            .settings_screen
                            .update(cx, |page, cx| page.dismiss_open_calendar(cx))
                    {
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
                    && this.handle_rules_key(event, window, cx) == rules::KeyHandled::Handled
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
            .children(
                self.settings_layers
                    .as_ref()
                    .map(|layers| deferred(layers.dialogs.clone())),
            )
            .children(self.render_focus_dialog(&ui, cx).map(deferred))
            .children(self.render_policy_dialog(&ui, cx).map(deferred))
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
                this.close_side_panel(window, cx);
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
