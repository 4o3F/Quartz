//! The application shell: title bar, navigation, pages and the right-hand details panel (07 section 2).

mod app_icons;
mod calendar;
mod charts;
mod coordination;
mod live;
mod nav;
mod page_lifecycle;
mod pages;
#[cfg(feature = "preview")]
mod preview;
mod progress;
mod shell_context;
mod side_panel;
mod synced_input;

#[cfg(any(test, feature = "preview"))]
use crate::model::Details;

use std::rc::Rc;

use crate::app::shell::pages::{settings::SettingsScreen, week::WeekScreen};

use gpui_kit::{
    AppContext as _, Context, Div, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Pixels, Point, Render, Stateful, Styled as _, Window,
    component::ActiveTheme as _, deferred, div, px,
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
    timeline_scale::View,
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
    /// Order for page-owned global transients, before ordinary page input.
    const LIFECYCLE_ORDER: [Self; 5] = [
        Self::SelfReg,
        Self::Today,
        Self::Week,
        Self::Rules,
        Self::Settings,
    ];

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
    Live(crate::app::shell::pages::today::live_details::LivePanel),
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

/// Root view of the main window and host for independently rendered pages.
pub(crate) struct AppShell {
    #[cfg(feature = "preview")]
    preview: preview::ShellPreview,
    context: shell_context::PageContext,
    snapshot: Option<quartz_schema::state::StateSnapshot>,
    today_layers: crate::app::shell::pages::today::host::TodayLayers,
    nav: NavLayout,
    text_scale: LiveTextScale,
    settings_screen: Entity<SettingsScreen>,
    settings_layers: crate::app::shell::pages::settings::host::SettingsLayers,
    root_focus: FocusHandle,
    rules_layers: crate::app::shell::pages::rules::host::RulesLayers,
    categories: Entity<crate::app::shell::pages::categories::CategoryStore>,
    week_screen: Entity<WeekScreen>,
    selfreg_layers: crate::app::shell::pages::selfreg::host::SelfRegLayers,
}

impl std::fmt::Debug for AppShell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppShell")
            .field("context", &self.context)
            .field("nav", &self.nav)
            .field("text_scale", &self.text_scale)
            .finish_non_exhaustive()
    }
}

impl AppShell {
    /// Builds the shell from its initial state; re-reads the text size whenever `window` is
    /// activated, since Windows has no notification the window can rely on while in the background.
    #[must_use]
    pub(crate) fn new(init: ShellInit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_activation(window, |this, _, cx| {
            this.refresh_text_scale(cx);
        })
        .detach();
        let today_state = crate::app::shell::pages::today::state::TodayState::new(
            init.day,
            init.details,
            init.range,
        );
        let side_panel = today_state
            .has_details()
            .then_some(side_panel::SidePanel::Details);
        let env = cx.new(|cx| shell_context::AppEnv {
            formatter: init.formatter,
            tokens: init.tokens.clone(),
            text_scale: init.text_scale.current(),
            mode: cx.theme().mode,
            today: today_state.date(),
            first_weekday: None,
            hour_cycle: None,
            enabled: None,
            link: None,
        });
        let nav = cx.new(|_| shell_context::ShellNav {
            page: init.page,
            panel: side_panel,
            placement: PanelPlacement::Closed,
            arrangement: crate::layout::ChartArrangement::Stacked,
            focus_two_columns: false,
        });
        let context = shell_context::PageContext { env, nav };
        let app_icons = cx.new(app_icons::AppIcons::new);
        let categories =
            cx.new(|cx| crate::app::shell::pages::categories::CategoryStore::new(&context, cx));
        let (settings_screen, settings_layers) = Self::new_settings(context.clone(), cx);
        let week_screen = Self::new_week(context.clone(), categories.clone(), cx);
        let rules_layers =
            Self::new_rules(context.clone(), app_icons.clone(), categories.clone(), cx);
        let selfreg_layers = Self::new_selfreg(context.clone(), categories.clone(), cx);
        let today_layers = Self::new_today(
            today_state,
            context.clone(),
            categories.clone(),
            app_icons,
            window,
            cx,
        );
        let mut shell = Self {
            #[cfg(feature = "preview")]
            preview: Default::default(),
            context,
            snapshot: None,
            today_layers,
            nav: NavLayout::Expanded,
            text_scale: init.text_scale,
            settings_screen,
            settings_layers,
            root_focus: cx.focus_handle(),
            rules_layers,
            categories,
            week_screen,
            selfreg_layers,
        };
        cx.observe_window_bounds(window, |this, window, cx| {
            this.update_window_layout(window, cx);
            cx.notify();
        })
        .detach();
        cx.observe_in(&shell.context.nav, window, |this, _, window, cx| {
            this.update_window_layout(window, cx);
        })
        .detach();
        cx.observe_in(&shell.context.env, window, |this, _, window, cx| {
            this.update_window_layout(window, cx);
        })
        .detach();
        cx.observe_global::<gpui_kit::component::Theme>(|this, cx| {
            this.refresh_shell_context(cx);
            cx.notify();
        })
        .detach();
        cx.observe_global::<crate::app::system_theme::SystemTheme>(|this, cx| {
            this.refresh_shell_context(cx);
            cx.notify();
        })
        .detach();
        shell.update_window_layout(window, cx);
        shell
    }

    /// The layout of a window `window` wide with the current navigation choice and panel.
    fn layout_in(&self, window: &Window, cx: &gpui_kit::App) -> ShellLayout {
        let has_panel = self.side_panel(cx).is_some();
        let panel = if has_panel {
            PanelState::Open
        } else {
            PanelState::Closed
        };
        ShellLayout::resolve(
            f32::from(window.viewport_size().width),
            self.nav,
            panel,
            &self.tokens(cx).metrics().shell_sizes(),
        )
    }

    fn update_window_layout(&mut self, window: &Window, cx: &mut Context<Self>) {
        let layout = self.layout_in(window, cx);
        self.enter_placement(layout.panel, window, cx);
        let width = f32::from(window.viewport_size().width);
        let sizes = self.tokens(cx).metrics().shell_sizes();
        let text_scale = self.text_scale.current().for_gpui();
        self.refresh_shell_layout(
            layout.panel,
            layout.arrangement(width, text_scale, &sizes),
            layout.focus_two_columns(width, text_scale, &sizes),
            cx,
        );
    }

    /// Re-reads the text size (see [`LiveTextScale::refresh`]).
    fn refresh_text_scale(&mut self, cx: &mut Context<Self>) {
        if self.text_scale.refresh() == TextScaleChange::Changed {
            self.refresh_shell_context(cx);
            cx.notify();
        }
    }

    fn toggle_nav(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.nav = self.nav.toggled();
        self.update_window_layout(window, cx);
        cx.notify();
    }

    /// Applies an accepted page change after the current page clears its transients.
    fn change_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page(cx) == page {
            return;
        }
        self.deactivate_page(cx);
        self.set_current_page(page, cx);
    }

    fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.set_page_with(page, page_lifecycle::LeaveDecision::Check, cx);
    }

    fn set_page_with(
        &mut self,
        page: Page,
        decision: page_lifecycle::LeaveDecision,
        cx: &mut Context<Self>,
    ) {
        if page == Page::SelfReg && !self.selfreg_visible(cx) {
            return;
        }
        if self.can_leave_page(page, decision, cx) == page_lifecycle::LeaveOutcome::BlockAndPrompt {
            return;
        }
        if self.page(cx) != page {
            if self.leave_side_panel_page_with_selfreg(page, cx) {
                self.send_detail_intent(None, cx);
            }
            self.change_page(page, cx);
            self.navigation_changed(cx);
            self.activate_page(cx);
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
        let (font_family, mode) = {
            let theme = cx.theme();
            (theme.font_family.clone(), theme.mode)
        };
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let ui = Widgets::new(&tokens, mode, self.text_scale.current());
        #[cfg(feature = "preview")]
        if let Some(gallery) = self.render_gallery(&ui, font_family.clone(), window) {
            return gallery;
        }
        let layout = self.layout_in(window, cx);
        let page = self.page_element(cx);
        use side_panel::SidePanel;
        let panel = self.side_panel(cx).map(|panel| match panel {
            SidePanel::CategoryEditor => self.rules_layers.panel.clone().into_any_element(),
            SidePanel::SelfregForm | SidePanel::PolicySettle | SidePanel::Adjudication => {
                self.selfreg_layers.panel.clone().into_any_element()
            }
            SidePanel::Annotation | SidePanel::Details => {
                self.today_layers.panel.clone().into_any_element()
            }
            SidePanel::SignalSourceCreate => self.settings_layers.panel.clone().into_any_element(),
        });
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
                this.handle_pointer_down(cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.handle_root_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .bg(ui.palette.window_background)
            .text_color(ui.palette.text_primary)
            .font_family(font_family)
            .ramp(&ui, Ramp::Body)
            .child(ui.title_bar(self.formatter(cx).text(Msg::AppName), window))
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
            .child(deferred(self.today_layers.overlays.clone()))
            .child(deferred(self.rules_layers.menus.clone()))
            .child(deferred(self.today_layers.dialogs.clone()))
            .child(deferred(self.settings_layers.dialogs.clone()))
            .child(deferred(self.selfreg_layers.dialogs.clone()))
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
