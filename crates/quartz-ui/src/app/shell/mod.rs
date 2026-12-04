//! The application shell: title bar, navigation, pages and the right-hand details panel (07 section 2).

mod adjudicate_panel;
mod annotation_editor;
mod app_icons;
mod calendar;
mod categories;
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
mod rules_host;
mod rules_screen;
mod rules_state;
mod selfreg;
mod selfreg_host;
mod selfreg_screen;
mod settings;
mod settings_host;
mod settings_screen;
mod side_panel;
mod stat_grid;
mod synced_input;
mod timeline;
mod today;
mod today_host;
mod today_screen;
mod today_state;
mod unclassified;
mod week;
mod week_host;
mod week_screen;

#[cfg(any(test, feature = "preview"))]
use crate::model::Details;

#[cfg(feature = "preview")]
use gpui_kit::{ScrollHandle, StatefulInteractiveElement as _, prelude::FluentBuilder as _};

use std::rc::Rc;

use selfreg_screen::SelfRegScreen;
use settings_screen::SettingsScreen;
use today_screen::TodayScreen;
use week_screen::WeekScreen;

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

/// Root view of the main window and host for independently rendered pages.
#[derive(Debug)]
pub(crate) struct AppShell {
    #[cfg(feature = "preview")]
    component_gallery: bool,
    #[cfg(feature = "preview")]
    templates_gallery: bool,
    #[cfg(feature = "preview")]
    preview_scroll: Option<ScrollHandle>,
    today_layers: today_host::TodayLayers,
    formatter: Formatter,
    tokens: Rc<Tokens>,
    page: Page,
    nav: NavLayout,
    text_scale: LiveTextScale,
    settings_screen: Entity<SettingsScreen>,
    settings_layers: settings_host::SettingsLayers,
    selfreg_enabled: Option<bool>,
    side_panel: Option<side_panel::SidePanel>,
    placement: PanelPlacement,
    root_focus: FocusHandle,
    rules_layers: rules_host::RulesLayers,
    categories: Entity<categories::CategoryStore>,
    week_screen: Entity<WeekScreen>,
    selfreg_layers: selfreg_host::SelfRegLayers,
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
        let today_state = today_state::TodayState::new(init.day, init.details, init.range);
        let side_panel = today_state
            .details
            .as_ref()
            .map(|_| side_panel::SidePanel::Details);
        let (settings_screen, settings_layers) = Self::new_settings(
            settings_screen::SettingsContext {
                formatter: init.formatter,
                tokens: init.tokens.clone(),
                text_scale: init.text_scale.current(),
                today: today_state.day.date(),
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
                today: today_state.day.date(),
                first_weekday: None,
                mode: cx.theme().mode,
            },
            cx,
        );
        let app_icons = cx.new(app_icons::AppIcons::new);
        let categories = cx.new(|cx| categories::CategoryStore::new(init.formatter, cx));
        let rules_layers = Self::new_rules(
            rules_screen::RulesContext {
                formatter: init.formatter,
                tokens: init.tokens.clone(),
                text_scale: init.text_scale.current(),
                today: today_state.day.date(),
                mode: cx.theme().mode,
            },
            app_icons.clone(),
            categories.clone(),
            cx,
        );
        let selfreg_layers = Self::new_selfreg(
            selfreg_screen::SelfRegContext {
                formatter: init.formatter,
                tokens: init.tokens.clone(),
                text_scale: init.text_scale.current(),
                mode: cx.theme().mode,
            },
            cx,
        );
        let today_layers = Self::new_today(
            today_state,
            today_screen::TodayContext {
                formatter: init.formatter,
                tokens: init.tokens.clone(),
                text_scale: init.text_scale.current(),
                mode: cx.theme().mode,
            },
            categories.clone(),
            app_icons,
            cx,
        );
        Self {
            #[cfg(feature = "preview")]
            component_gallery: false,
            #[cfg(feature = "preview")]
            templates_gallery: false,
            #[cfg(feature = "preview")]
            preview_scroll: None,
            today_layers,
            formatter: init.formatter,
            tokens: init.tokens,
            page: init.page,
            nav: NavLayout::Expanded,
            text_scale: init.text_scale,
            settings_screen,
            settings_layers,
            selfreg_enabled: None,
            side_panel,
            placement: PanelPlacement::Closed,
            root_focus: cx.focus_handle(),
            rules_layers,
            categories,
            week_screen,
            selfreg_layers,
        }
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

    fn toggle_nav(&mut self, cx: &mut Context<Self>) {
        self.nav = self.nav.toggled();
        cx.notify();
    }

    /// Applies an accepted page change and discards Today overlays.
    fn change_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == page {
            return;
        }
        self.page = page;
        self.today_page().update(cx, |page, cx| {
            page.state.reset_navigation();
            cx.notify();
        });
    }

    fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == Page::Settings && !self.settings_screen.read(cx).can_leave() {
            return;
        }
        if self.page == Page::SelfReg && self.selfreg_page().read(cx).selfreg.busy {
            return;
        }
        if page == Page::SelfReg && !self.selfreg_visible() {
            return;
        }
        if self.page == Page::SelfReg
            && page != self.page
            && self.selfreg_page().read(cx).selfreg_view.dirty
        {
            self.selfreg_page().update(cx, |page_state, cx| {
                page_state.selfreg_view.leave = Some(page);
                cx.notify();
            });
            cx.notify();
            return;
        }
        if self.page != page {
            if self.page == Page::Rules {
                if !self
                    .rules_page()
                    .update(cx, |rules, cx| rules.request_leave_page(page, cx))
                {
                    return;
                }
                let category_panel_open =
                    self.side_panel == Some(side_panel::SidePanel::CategoryEditor);
                self.rules_page().update(cx, |rules, cx| {
                    if category_panel_open {
                        rules.categories.update(cx, |store, cx| {
                            store.close_panel(cx);
                        });
                    }
                    rules.active = false;
                    cx.notify();
                });
            }
            if self.page == Page::Settings {
                self.close_settings_source(cx);
            }
            if self.leave_side_panel_page_with_selfreg(page, cx) {
                self.send_detail_intent(None, cx);
            }
            if self.page == Page::SelfReg {
                self.close_policy_panel(cx);
            }
            self.change_page(page, cx);
            self.sync_selfreg_data_context(cx);
            self.settings_screen
                .update(cx, |page, cx| page.reset_navigation(cx));

            if page == Page::Rules {
                self.open_rules_page(cx);
            }
            if page == Page::Week {
                self.open_week_page(cx);
            }
            if page == Page::SelfReg {
                if self.selfreg_page().read(cx).selfreg_view.form.is_some() {
                    self.open_side_panel(side_panel::SidePanel::SelfregForm, cx);
                }
                self.open_selfreg_page(cx);
                if matches!(
                    self.selfreg_page().read(cx).selfreg_view.form,
                    Some(selfreg::Form::Policy(_))
                ) {
                    self.selfreg_page()
                        .update(cx, |page, cx| page.load_policy_rule_choices(cx));
                }
            }
            if page == Page::Settings {
                self.settings_screen
                    .update(cx, |page, cx| page.open_settings_page(cx));
            }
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
        let width = f32::from(window.viewport_size().width);
        let arrangement =
            layout.arrangement(width, ui.text_scale.for_gpui(), &ui.metrics.shell_sizes());
        let focus_two_columns =
            layout.effective_width(width, ui.text_scale.for_gpui(), &ui.metrics.shell_sizes())
                >= 640.;
        self.sync_today_context(layout, arrangement, cx);
        self.sync_settings_context(layout, arrangement, cx);
        self.sync_week_context(cx);
        self.sync_rules_context(layout, arrangement, cx);
        self.sync_selfreg_context(layout, arrangement, focus_two_columns, cx);
        let page = match self.page {
            Page::Today => self.today_page().clone().into_any_element(),
            Page::Week => self.week_screen.clone().into_any_element(),
            Page::Rules => self.rules_page().clone().into_any_element(),
            Page::SelfReg => self.selfreg_page().clone().into_any_element(),
            Page::Settings => self.settings_screen.clone().into_any_element(),
        };
        use side_panel::SidePanel;
        let panel = self.side_panel.map(|panel| match panel {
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
                if this.page == Page::SelfReg
                    && this
                        .selfreg_page()
                        .update(cx, |page, cx| page.handle_key(event, cx))
                {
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
                    if this.today_page().update(cx, |page, cx| {
                        let closed = page.state.calendar.take().is_some();
                        if closed {
                            cx.notify();
                        }
                        closed
                    }) {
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
                    && this
                        .today_page()
                        .update(cx, |page, cx| page.handle_today_key(event, cx))
                        == rules::KeyHandled::Handled
                {
                    cx.stop_propagation();
                    return;
                }
                if this.page == Page::Rules
                    && this
                        .rules_page()
                        .update(cx, |page, cx| page.handle_rules_key(event, window, cx))
                        == rules::KeyHandled::Handled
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
