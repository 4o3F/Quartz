//! Rules page events and shell-owned placement of the category panel and menus.

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window, div,
};
use quartz_schema::topic::LocalDate;

use crate::app::{
    shell::{AppShell, Page, pages::rules::RulesScreen, side_panel::SidePanel},
    widgets::Widgets,
};

#[derive(Debug)]
pub(in crate::app::shell) enum RulesEvent {
    CategoryPanel(bool),
    Mutated,
    LeavePage(Page),
}
impl EventEmitter<RulesEvent> for RulesScreen {}

#[derive(Debug)]
pub(in crate::app::shell) struct RulesLayers {
    pub(in crate::app::shell) page: Entity<RulesScreen>,
    pub(in crate::app::shell) panel: Entity<RulesLayer>,
    pub(in crate::app::shell) menus: Entity<RulesLayer>,
}

#[derive(Debug)]
pub(in crate::app::shell) struct RulesLayer {
    page: Entity<RulesScreen>,
    panel: bool,
}
impl RulesLayer {
    pub(super) fn new(page: Entity<RulesScreen>, panel: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
        Self { page, panel }
    }
}
impl Render for RulesLayer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.page.update(cx, |page, cx| {
            let shared_tokens = page.context.env.read(cx).tokens.clone();
            let shared_mode = page.context.env.read(cx).mode;
            let shared_text_scale = page.context.env.read(cx).text_scale;
            let shared_placement = page.context.nav.read(cx).placement;
            let ui = Widgets::new(&shared_tokens, shared_mode, shared_text_scale);
            if self.panel {
                div()
                    .flex()
                    .h_full()
                    .flex_shrink_0()
                    .child(page.categories.update(cx, |store, cx| {
                        div().track_focus(store.focus()).children(
                            store.model().category_editor().map(|draft| {
                                store.render_category_editor_pane(&ui, draft, shared_placement, cx)
                            }),
                        )
                    }))
            } else {
                div()
                    .absolute()
                    .inset_0()
                    .children(page.render_rules_menu(&ui, cx))
                    .children(
                        page.categories
                            .update(cx, |store, cx| store.render_menu(&ui, cx)),
                    )
            }
        })
    }
}

impl AppShell {
    pub(in crate::app::shell) fn new_rules(
        context: crate::app::shell::shell_context::PageContext,
        app_icons: Entity<crate::app::shell::app_icons::AppIcons>,
        categories: Entity<crate::app::shell::pages::categories::CategoryStore>,
        cx: &mut Context<Self>,
    ) -> RulesLayers {
        cx.subscribe(
            &categories,
            |this, _, event: &crate::app::shell::pages::categories::CategoryEvent, cx| {
                match event {
                    crate::app::shell::pages::categories::CategoryEvent::Panel(true) => {
                        this.open_side_panel(SidePanel::CategoryEditor, cx);
                    }
                    crate::app::shell::pages::categories::CategoryEvent::Panel(false) => {
                        if this.side_panel == Some(SidePanel::CategoryEditor) {
                            this.side_panel = None;
                            this.sync_panel_context(cx);
                        }
                    }
                }
                cx.notify();
            },
        )
        .detach();
        let page = cx.new(|cx| RulesScreen::new(context, app_icons, categories, cx));
        cx.subscribe(&page, |this, _, event: &RulesEvent, cx| {
            match event {
                RulesEvent::CategoryPanel(true) => {
                    this.open_side_panel(SidePanel::CategoryEditor, cx);
                }
                RulesEvent::CategoryPanel(false) => {
                    if this.side_panel == Some(SidePanel::CategoryEditor) {
                        this.side_panel = None;
                        this.sync_panel_context(cx);
                    }
                }
                RulesEvent::Mutated => this.on_week_rules_mutated(cx),
                RulesEvent::LeavePage(page) => this.set_page(*page, cx),
            }
            cx.notify();
        })
        .detach();
        let panel = cx.new(|cx| RulesLayer::new(page.clone(), true, cx));
        let menus = cx.new(|cx| RulesLayer::new(page.clone(), false, cx));
        RulesLayers { page, panel, menus }
    }

    pub(in crate::app::shell) fn rules_page(&self) -> &Entity<RulesScreen> {
        &self.rules_layers.page
    }

    pub(in crate::app::shell) fn open_rules_page(&mut self, cx: &mut Context<Self>) {
        self.sync_shell_context(cx);
        self.rules_page().update(cx, |page, cx| {
            page.activate(cx);
            cx.notify();
        });
    }

    pub(in crate::app::shell) fn ensure_rules_categories(&mut self, cx: &mut Context<Self>) {
        self.sync_shell_context(cx);
        self.categories
            .update(cx, |store, cx| store.ensure_loaded(cx));
    }

    pub(in crate::app::shell) fn reload_rules_categories(&mut self, cx: &mut Context<Self>) {
        self.sync_shell_context(cx);
        self.categories.update(cx, |store, cx| store.reload(cx));
    }

    pub(in crate::app::shell) fn open_privacy_rule(
        &mut self,
        condition: crate::model::rule_editor::PrefilledCondition,
        cx: &mut Context<Self>,
    ) {
        self.sync_shell_context(cx);
        self.rules_page()
            .update(cx, |page, cx| page.open_privacy_rule(condition, cx));
    }

    pub(in crate::app::shell) fn open_prefilled_classification_rule_set(
        &mut self,
        prefill: crate::model::ClassificationRulePrefill,
        cx: &mut Context<Self>,
    ) {
        self.sync_shell_context(cx);
        self.rules_page().update(cx, |page, cx| {
            page.open_prefilled_classification_rule_set(prefill, cx)
        });
    }

    pub(crate) fn day_changed(&mut self, date: LocalDate, cx: &mut Context<Self>) {
        self.today_page()
            .update(cx, |page, cx| page.on_annotations_day_changed(date, cx));
        self.on_week_day_changed(date, cx);
        self.rules_page()
            .update(cx, |page, cx| page.on_day_changed(date, cx));
        if matches!(self.page, Page::Today | Page::Week) {
            cx.notify();
        }
    }

    pub(in crate::app::shell) fn on_rules_mutated(&mut self, cx: &mut Context<Self>) {
        self.sync_shell_context(cx);
        self.rules_page()
            .update(cx, |page, cx| page.refresh_unclassified_after_rules(cx));
        self.on_week_rules_mutated(cx);
    }

    pub(in crate::app::shell) fn close_rules_category_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.categories
            .update(cx, |store, cx| store.close_panel(cx))
    }
}
