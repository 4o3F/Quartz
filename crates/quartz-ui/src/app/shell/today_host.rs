//! Today events, lifecycle forwarding and shell-owned placement of Today surfaces.
use super::{
    AppShell, Page, QueryGenerations,
    side_panel::SidePanel,
    today_screen::{TodayContext, TodayScreen},
    today_state::TodayState,
};
use crate::{
    app::widgets::Widgets,
    format::Formatter,
    layout::{ChartArrangement, ShellLayout},
    link::{DayGeneration, DetailGeneration, DetailRequest, Link},
    model::QueryProgress,
};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, WeakEntity, Window, component::ActiveTheme as _, div,
};
use quartz_protocol::state::StateSnapshot;

/// Synchronous acceptance of shell-owned panel cancellation from Today input handlers.
#[derive(Debug)]
pub(super) struct TodayHost {
    shell: WeakEntity<AppShell>,
}
impl TodayHost {
    pub(super) fn open_panel(&self, panel: SidePanel, cx: &mut Context<TodayScreen>) -> bool {
        self.shell
            .update(cx, |shell, cx| {
                let accepted = shell.accept_side_panel_change(Some(panel), cx);
                if accepted {
                    shell.side_panel = Some(panel);
                }
                cx.notify();
                accepted
            })
            .unwrap_or(false)
    }
}

pub(super) enum TodayEvent {
    Panel(Option<SidePanel>),
    Navigate(Page),
    OpenUnclassified,
    EnsureCategories,
    ReloadCategories,
    RulesMutated,
    Classification(crate::model::ClassificationRulePrefill),
    Privacy(crate::model::rule_editor::PrefilledCondition),
}
impl std::fmt::Debug for TodayEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Panel(panel) => f.debug_tuple("Panel").field(panel).finish(),
            Self::Navigate(page) => f.debug_tuple("Navigate").field(page).finish(),
            Self::OpenUnclassified => f.write_str("OpenUnclassified"),
            Self::EnsureCategories => f.write_str("EnsureCategories"),
            Self::ReloadCategories => f.write_str("ReloadCategories"),
            Self::RulesMutated => f.write_str("RulesMutated"),
            Self::Classification(_) => f.write_str("Classification([redacted])"),
            Self::Privacy(_) => f.write_str("Privacy([redacted])"),
        }
    }
}
impl EventEmitter<TodayEvent> for TodayScreen {}
#[derive(Debug)]
pub(super) struct TodayLayers {
    pub(super) page: Entity<TodayScreen>,
    pub(super) panel: Entity<TodayLayer>,
    pub(super) overlays: Entity<TodayLayer>,
    pub(super) dialogs: Entity<TodayLayer>,
}
#[derive(Debug)]
pub(super) struct TodayLayer {
    page: Entity<TodayScreen>,
    surface: TodaySurface,
}
#[derive(Debug, Clone, Copy)]
enum TodaySurface {
    Panel,
    Overlays,
    Dialogs,
}
impl TodayLayer {
    fn new(page: Entity<TodayScreen>, surface: TodaySurface, cx: &mut Context<Self>) -> Self {
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
        Self { page, surface }
    }
}
impl Render for TodayLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.page.update(cx, |page, cx| {
            page.sync_annotation_inputs_if_needed(window, cx);
            page.sync_selection_inputs(window, cx);
            let tokens = page.tokens.clone();
            let ui = Widgets::new(&tokens, page.mode, page.text_scale);
            if matches!(self.surface, TodaySurface::Panel) {
                div()
                    .flex()
                    .h_full()
                    .flex_shrink_0()
                    .children(page.render_panel(window, cx))
            } else if matches!(self.surface, TodaySurface::Overlays) {
                let suppressed = page.state.segment_menu.is_some()
                    || page
                        .state
                        .range_select
                        .is_some_and(crate::timeline_scale::RangeSelectGesture::is_dragging);
                let tooltip = (page.active
                    && !suppressed
                    && page.placement != crate::layout::PanelPlacement::Overlay)
                    .then(|| page.render_tooltip(&ui, cx))
                    .flatten();
                let menu = page
                    .active
                    .then(|| page.render_segment_context_menu(&ui, cx))
                    .flatten();
                div()
                    .absolute()
                    .inset_0()
                    .children(tooltip)
                    .children(menu)
                    .children(page.render_today_menu(&ui, cx))
            } else {
                div()
                    .absolute()
                    .inset_0()
                    .children(page.render_delete_related_dialog(&ui, cx))
            }
        })
    }
}
impl AppShell {
    pub(super) fn today_page(&self) -> &Entity<TodayScreen> {
        &self.today_layers.page
    }
    pub(super) fn new_today(
        state: TodayState,
        context: TodayContext,
        categories: Entity<super::categories::CategoryStore>,
        app_icons: Entity<super::app_icons::AppIcons>,
        cx: &mut Context<Self>,
    ) -> TodayLayers {
        let host = TodayHost {
            shell: cx.entity().downgrade(),
        };
        let page = cx.new(|cx| TodayScreen::new(state, context, categories, app_icons, host, cx));
        cx.subscribe(&page, |this, _, event: &TodayEvent, cx| {
            match event {
                TodayEvent::Panel(Some(panel)) => {
                    this.replace_side_panel(Some(*panel), cx);
                }
                TodayEvent::Panel(None) => {
                    let had_details = this.today_page().read(cx).state.details.is_some();
                    if matches!(
                        this.side_panel,
                        Some(SidePanel::Details | SidePanel::Annotation)
                    ) && this.accept_side_panel_change(None, cx)
                        && this.replace_side_panel(None, cx)
                        && had_details
                    {
                        this.send_detail_intent(None, cx);
                    }
                }
                TodayEvent::Navigate(page) => this.set_page(*page, cx),
                TodayEvent::OpenUnclassified => {
                    this.set_page(Page::Rules, cx);
                    this.rules_page().update(cx, |page, cx| {
                        page.state
                            .rules
                            .set_active_tab(crate::model::RulesTab::Unclassified);
                        page.open_unclassified_tab(cx);
                        cx.notify();
                    });
                }
                TodayEvent::EnsureCategories => this.ensure_rules_categories(cx),
                TodayEvent::ReloadCategories => this.reload_rules_categories(cx),
                TodayEvent::RulesMutated => this.on_rules_mutated(cx),
                TodayEvent::Classification(prefill) => {
                    this.open_prefilled_classification_rule_set(prefill.clone(), cx)
                }
                TodayEvent::Privacy(condition) => this.open_privacy_rule(condition.clone(), cx),
            }
            let panel = this.side_panel;
            this.today_page().update(cx, |page, cx| {
                page.side_panel = panel;
                cx.notify();
            });
            cx.notify();
        })
        .detach();
        let panel = cx.new(|cx| TodayLayer::new(page.clone(), TodaySurface::Panel, cx));
        let overlays = cx.new(|cx| TodayLayer::new(page.clone(), TodaySurface::Overlays, cx));
        let dialogs = cx.new(|cx| TodayLayer::new(page.clone(), TodaySurface::Dialogs, cx));
        TodayLayers {
            page,
            panel,
            overlays,
            dialogs,
        }
    }
    pub(super) fn sync_today_context(
        &mut self,
        layout: ShellLayout,
        arrangement: ChartArrangement,
        cx: &mut Context<Self>,
    ) {
        let formatter = self.formatter;
        let text_scale = self.text_scale.current();
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let mode = cx.theme().mode;
        let active = self.page == Page::Today;
        let side_panel = self.side_panel;
        self.today_page().update(cx, |page, cx| {
            let changed = page.formatter != formatter
                || page.text_scale != text_scale
                || !std::rc::Rc::ptr_eq(&page.tokens, &tokens)
                || page.mode != mode
                || page.active != active
                || page.side_panel != side_panel
                || page.placement != layout.panel
                || page.arrangement != arrangement;
            page.formatter = formatter;
            page.text_scale = text_scale;
            page.tokens = tokens;
            page.mode = mode;
            page.active = active;
            page.side_panel = side_panel;
            page.placement = layout.panel;
            page.arrangement = arrangement;
            if changed {
                cx.notify();
            }
        });
    }
    pub(crate) fn query_generations(&self, cx: &App) -> QueryGenerations {
        let page = self.today_page().read(cx);
        QueryGenerations {
            day: page
                .live
                .as_ref()
                .map_or_else(Default::default, |live| live.generation),
            details: page.state.detail_generation,
        }
    }
    pub(crate) fn resume_queries(&mut self, previous: QueryGenerations, cx: &mut Context<Self>) {
        let next = previous.next();
        self.today_page().update(cx, |page, _| {
            if let Some(live) = &mut page.live {
                live.generation = next.day;
            }
            page.state.detail_generation = next.details;
        });
    }
    pub(super) fn live_link(&self, cx: &App) -> Option<Link> {
        self.today_page()
            .read(cx)
            .live
            .as_ref()
            .map(|live| live.link.clone())
    }
    pub(super) fn day_snapshot<'a>(&self, cx: &'a App) -> Option<&'a StateSnapshot> {
        self.today_page().read(cx).day_snapshot()
    }
    pub(super) fn current_logical_today(&self, cx: &App) -> jiff::civil::Date {
        self.today_page().read(cx).current_logical_today()
    }
    pub(super) fn effective_first_weekday(&self, cx: &App) -> Option<jiff::civil::Weekday> {
        self.today_page().read(cx).effective_first_weekday()
    }
    pub(crate) fn connect(&mut self, link: Link, snapshot: StateSnapshot, cx: &mut Context<Self>) {
        let app_icons = self.today_page().read(cx).app_icons.clone();
        app_icons.update(cx, |icons, _| icons.link = Some(link.clone()));
        self.today_page()
            .update(cx, |page, cx| page.connect(link.clone(), snapshot, cx));
        self.settings_screen.update(cx, |page, cx| {
            page.link = Some(link);
            page.load_selfreg_settings(cx);
        });
        match self.page {
            Page::Rules => self.open_rules_page(cx),
            Page::Week => self.open_week_page(cx),
            Page::Settings => self
                .settings_screen
                .update(cx, |page, cx| page.open_settings_page(cx)),
            Page::Today | Page::SelfReg => {}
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
        let previous_today = self.current_logical_today(cx);
        let new_today = snapshot.logical_date;
        self.settings_screen.update(cx, |page, cx| {
            page.settings
                .sync_browser_streams(&snapshot.browser_streams);
            page.settings
                .sync_recording_state(snapshot.recording, snapshot.stop_reason);
            if previous_today != new_today {
                page.settings.on_logical_date_changed(new_today);
                page.settings_calendar = None;
            }
            cx.notify();
        });
        self.today_page()
            .update(cx, |page, cx| page.state_changed(snapshot, formatter, cx));
        self.on_week_snapshot_changed(previous_today, cx);
        cx.notify();
    }
    pub(crate) fn prepare_hide(&mut self, cx: &mut Context<Self>) {
        self.close_policy_panel(cx);
        self.settings_screen.update(cx, |page, cx| {
            page.selfreg_settings.close_dialog();
            page.settings_calendar = None;
            cx.notify();
        });
        self.rules_page().update(cx, |page, _| {
            page.state.rule_editor_validate_task = None;
            page.state.rule_import_validate_task = None;
            page.state.unclassified_query_task = None;
        });
        self.today_page()
            .update(cx, |page, cx| page.prepare_hide(cx));
        if matches!(
            self.side_panel,
            Some(SidePanel::Details | SidePanel::SignalSourceCreate)
        ) {
            self.side_panel = None;
        }
    }
    pub(crate) fn on_shown(&mut self, cx: &mut Context<Self>) {
        match self.page {
            Page::Today => self.today_page().update(cx, |page, cx| page.on_shown(cx)),
            Page::Week => self.open_week_page(cx),
            Page::Rules => self.open_rules_page(cx),
            Page::SelfReg => self.open_selfreg_page(cx),
            Page::Settings => self
                .settings_screen
                .update(cx, |page, cx| page.open_settings_page(cx)),
        }
        cx.notify();
    }
    pub(crate) fn day_loading(&mut self, generation: DayGeneration, cx: &mut Context<Self>) {
        self.today_page()
            .update(cx, |page, cx| page.day_loading(generation, cx));
    }
    pub(crate) fn day_loaded(
        &mut self,
        generation: DayGeneration,
        result: Result<crate::link::DayData, crate::link::LoadDataError>,
        cx: &mut Context<Self>,
    ) {
        self.today_page()
            .update(cx, |page, cx| page.day_loaded(generation, result, cx));
    }
    pub(crate) fn detail_loading(&mut self, generation: DetailGeneration, cx: &mut Context<Self>) {
        self.today_page()
            .update(cx, |page, cx| page.detail_loading(generation, cx));
    }
    pub(crate) fn detail_progress(
        &mut self,
        generation: DetailGeneration,
        progress: QueryProgress,
        cx: &mut Context<Self>,
    ) {
        self.today_page().update(cx, |page, cx| {
            page.detail_progress(generation, progress, cx)
        });
    }
    pub(crate) fn detail_loaded(
        &mut self,
        generation: DetailGeneration,
        result: Result<crate::link::DetailData, crate::link::LoadDataError>,
        cx: &mut Context<Self>,
    ) {
        self.today_page()
            .update(cx, |page, cx| page.detail_loaded(generation, result, cx));
    }
    pub(super) fn send_detail_intent(
        &mut self,
        request: Option<DetailRequest>,
        cx: &mut Context<Self>,
    ) {
        self.today_page()
            .update(cx, |page, cx| page.send_detail_intent(request, cx));
    }
    pub(super) fn cancel_details(&mut self, cx: &mut Context<Self>) {
        if self.side_panel == Some(SidePanel::Details) {
            self.side_panel = None;
        }
        self.today_page()
            .update(cx, |page, cx| page.cancel_details(cx));
    }
    pub(super) fn dismiss_timeline_transient(&mut self, cx: &mut Context<Self>) -> bool {
        self.today_page()
            .update(cx, |page, cx| page.dismiss_timeline_transient(cx))
    }
    #[cfg(feature = "preview")]
    pub(crate) fn show_tooltip(
        &mut self,
        segment: crate::model::SegmentId,
        position: gpui_kit::Point<gpui_kit::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.today_page().update(cx, |page, cx| {
            page.state.hover = Some(super::Hover {
                target: super::HoverTarget::Segment(segment),
                position,
            });
            cx.notify();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rule_events_redact_private_values() {
        let value = "private.example";
        let condition = crate::model::rule_editor::PrefilledCondition {
            field: "web.domain",
            op: "equals",
            value: value.into(),
        };
        let events = [
            TodayEvent::Privacy(condition.clone()),
            TodayEvent::Classification(crate::model::ClassificationRulePrefill {
                slug_hint: value.into(),
                rule_label: value.into(),
                conditions: vec![condition],
            }),
        ];
        for event in events {
            for debug in [format!("{event:?}"), format!("{event:#?}")] {
                assert!(!debug.contains(value));
                assert!(debug.contains("[redacted]"));
            }
        }
    }
}
