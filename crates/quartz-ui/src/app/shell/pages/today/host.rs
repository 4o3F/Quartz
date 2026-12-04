//! Today events, lifecycle forwarding and shell-owned placement of Today surfaces.
use crate::{
    app::{
        shell::{
            AppShell, Page, QueryGenerations,
            pages::today::{TodayScreen, state::TodayState},
            side_panel::SidePanel,
        },
        widgets::Widgets,
    },
    format::Formatter,
    link::{DayGeneration, DetailGeneration, DetailRequest, Link},
    model::QueryProgress,
};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div,
};
use quartz_schema::state::StateSnapshot;

/// A Today operation applied only after other pages accept panel replacement.
#[derive(Clone)]
pub(in crate::app::shell) enum TodayPanelAction {
    Select {
        subject: crate::model::DetailsSubject,
        window: gpui_kit::AnyWindowHandle,
    },
    Annotations {
        window: Option<gpui_kit::AnyWindowHandle>,
    },
    CreateRange {
        range: crate::link::UtcRange,
        category: Option<quartz_schema::Uuid>,
        window: gpui_kit::AnyWindowHandle,
    },
    CreateDefault,
    Edit(quartz_schema::annotations::AnnotationId),
}
impl TodayPanelAction {
    fn panel(&self) -> SidePanel {
        match self {
            Self::Select { .. } => SidePanel::Details,
            _ => SidePanel::Annotation,
        }
    }
}
impl std::fmt::Debug for TodayPanelAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TodayPanelAction([redacted])")
    }
}

pub(in crate::app::shell) enum TodayEvent {
    OpenPanel(TodayPanelAction),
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
            Self::OpenPanel(action) => f.debug_tuple("OpenPanel").field(action).finish(),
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
pub(in crate::app::shell) struct TodayLayers {
    pub(in crate::app::shell) page: Entity<TodayScreen>,
    pub(in crate::app::shell) panel: Entity<TodayLayer>,
    pub(in crate::app::shell) overlays: Entity<TodayLayer>,
    pub(in crate::app::shell) dialogs: Entity<TodayLayer>,
}
#[derive(Debug)]
pub(in crate::app::shell) struct TodayLayer {
    page: Entity<TodayScreen>,
    surface: TodaySurface,
}
#[derive(Debug, Clone, Copy)]
pub(super) enum TodaySurface {
    Panel,
    Overlays,
    Dialogs,
}
impl TodayLayer {
    pub(super) fn new(
        page: Entity<TodayScreen>,
        surface: TodaySurface,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
        Self { page, surface }
    }
}
impl Render for TodayLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.page.update(cx, |page, cx| {
            let shared_tokens = page.context.env.read(cx).tokens.clone();
            let shared_mode = page.context.env.read(cx).mode;
            let shared_text_scale = page.context.env.read(cx).text_scale;
            let shared_placement = page.context.nav.read(cx).placement;
            page.state.annotations.sync_annotation_inputs_if_needed(
                page.context.env.read(cx).formatter,
                window,
                cx,
            );
            page.sync_selection_inputs(window, cx);
            let tokens = shared_tokens;
            let ui = Widgets::new(&tokens, shared_mode, shared_text_scale);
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
                let tooltip = ((page.context.nav.read(cx).page == crate::app::shell::Page::Today)
                    && !suppressed
                    && shared_placement != crate::layout::PanelPlacement::Overlay)
                    .then(|| page.render_tooltip(&ui, cx))
                    .flatten();
                let menu = (page.context.nav.read(cx).page == crate::app::shell::Page::Today)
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
    pub(in crate::app::shell) fn today_page(&self) -> &Entity<TodayScreen> {
        &self.today_layers.page
    }
    pub(in crate::app::shell) fn new_today(
        state: TodayState,
        context: crate::app::shell::shell_context::PageContext,
        categories: Entity<crate::app::shell::pages::categories::CategoryStore>,
        app_icons: Entity<crate::app::shell::app_icons::AppIcons>,
        cx: &mut Context<Self>,
    ) -> TodayLayers {
        let page = cx.new(|cx| TodayScreen::new(state, context, categories, app_icons, cx));
        cx.subscribe(&page, |this, _, event: &TodayEvent, cx| {
            match event {
                TodayEvent::OpenPanel(action) => {
                    let panel = action.panel();
                    if this.accept_side_panel_change(Some(panel), cx) {
                        this.side_panel = Some(panel);
                        this.sync_panel_context(cx);
                        this.today_page()
                            .update(cx, |page, cx| page.apply_panel_action(action.clone(), cx));
                    }
                }
                TodayEvent::Panel(Some(panel)) => {
                    this.replace_side_panel(Some(*panel), cx);
                }
                TodayEvent::Panel(None) => {
                    let had_details = this.today_page().read(cx).has_details();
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
                        page.show_unclassified(cx);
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
            this.sync_panel_context(cx);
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
    pub(in crate::app::shell) fn live_link(&self, cx: &App) -> Option<Link> {
        self.today_page()
            .read(cx)
            .live
            .as_ref()
            .and_then(|live| live.link.clone())
    }
    pub(in crate::app::shell) fn day_snapshot<'a>(&self, cx: &'a App) -> Option<&'a StateSnapshot> {
        self.today_page().read(cx).day_snapshot()
    }
    pub(in crate::app::shell) fn current_logical_today(&self, cx: &App) -> jiff::civil::Date {
        self.today_page().read(cx).current_logical_today()
    }
    pub(in crate::app::shell) fn effective_first_weekday(
        &self,
        cx: &App,
    ) -> Option<jiff::civil::Weekday> {
        self.today_page().read(cx).effective_first_weekday()
    }
    pub(crate) fn connect(&mut self, link: Link, snapshot: StateSnapshot, cx: &mut Context<Self>) {
        let app_icons = self.today_page().read(cx).app_icons.clone();
        app_icons.update(cx, |icons, _| icons.link = Some(link.clone()));
        self.today_page()
            .update(cx, |page, cx| page.connect(link.clone(), snapshot, cx));
        self.sync_shell_context(cx);
        self.settings_screen.update(cx, |page, cx| {
            page.connect(cx);
        });
        match self.page {
            Page::Rules => self.open_rules_page(cx),
            Page::Week => self.open_week_page(cx),
            Page::Settings => self
                .settings_screen
                .update(cx, |page, cx| page.activate(cx)),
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
            page.observe_recording_snapshot(&snapshot, previous_today != new_today, cx);
        });
        self.today_page()
            .update(cx, |page, cx| page.state_changed(snapshot, cx));
        self.on_week_snapshot_changed(previous_today, cx);
        cx.notify();
    }
    pub(crate) fn prepare_hide(&mut self, cx: &mut Context<Self>) {
        self.close_policy_panel(cx);
        self.settings_screen.update(cx, |page, cx| {
            page.prepare_hide(cx);
        });
        self.rules_page().update(cx, |page, _| {
            page.prepare_hide();
        });
        self.today_page().update(cx, |page, _| page.prepare_hide());
        if matches!(
            self.side_panel,
            Some(SidePanel::Details | SidePanel::SignalSourceCreate)
        ) {
            self.side_panel = None;
            self.sync_panel_context(cx);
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
                .update(cx, |page, cx| page.activate(cx)),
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
    pub(in crate::app::shell) fn send_detail_intent(
        &mut self,
        request: Option<DetailRequest>,
        cx: &mut Context<Self>,
    ) {
        self.today_page()
            .update(cx, |page, cx| page.send_detail_intent(request, cx));
    }
    pub(in crate::app::shell) fn cancel_details(&mut self, cx: &mut Context<Self>) {
        if self.side_panel == Some(SidePanel::Details) {
            self.side_panel = None;
            self.sync_panel_context(cx);
        }
        self.today_page()
            .update(cx, |page, cx| page.cancel_details(cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panel_requests_redact_annotation_identity() {
        let private_id = "abcdef00-0000-4000-8000-000000000001";
        let action = TodayPanelAction::Edit(quartz_schema::annotations::AnnotationId(
            private_id.parse().expect("valid annotation UUID"),
        ));
        assert_eq!(action.panel(), SidePanel::Annotation);
        let event = TodayEvent::OpenPanel(action);
        for debug in [format!("{event:?}"), format!("{event:#?}")] {
            assert!(!debug.contains(private_id));
            assert!(debug.contains("[redacted]"));
        }
    }
    #[test]
    pub(super) fn rule_events_redact_private_values() {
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
