//! Rules page events and shell-owned placement of the category panel and menus.

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window, component::ActiveTheme as _, div,
};
use quartz_protocol::topic::LocalDate;

use super::{
    AppShell, Page,
    rules_screen::{RulesContext, RulesScreen},
    side_panel::SidePanel,
};
use crate::{
    app::widgets::Widgets,
    layout::{ChartArrangement, ShellLayout},
};

#[derive(Debug)]
pub(super) enum RulesEvent {
    CategoryPanel(bool),
    Mutated,
    LeavePage(Page),
}
impl EventEmitter<RulesEvent> for RulesScreen {}

#[derive(Debug)]
pub(super) struct RulesLayers {
    pub(super) page: Entity<RulesScreen>,
    pub(super) panel: Entity<RulesLayer>,
    pub(super) menus: Entity<RulesLayer>,
}

#[derive(Debug)]
pub(super) struct RulesLayer {
    page: Entity<RulesScreen>,
    panel: bool,
}
impl RulesLayer {
    fn new(page: Entity<RulesScreen>, panel: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
        Self { page, panel }
    }
}
impl Render for RulesLayer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.page.update(cx, |page, cx| {
            let ui = Widgets::new(&page.tokens, page.mode, page.text_scale);
            if self.panel {
                div()
                    .flex()
                    .h_full()
                    .flex_shrink_0()
                    .child(page.categories.update(cx, |store, cx| {
                        div().track_focus(store.focus()).children(
                            store.model().category_editor().map(|draft| {
                                store.render_category_editor_pane(&ui, draft, page.placement, cx)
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
    pub(super) fn new_rules(
        context: RulesContext,
        app_icons: Entity<super::app_icons::AppIcons>,
        categories: Entity<super::categories::CategoryStore>,
        cx: &mut Context<Self>,
    ) -> RulesLayers {
        cx.subscribe(
            &categories,
            |this, _, event: &super::categories::CategoryEvent, cx| {
                match event {
                    super::categories::CategoryEvent::Changed => this.sync_week_categories(cx),
                    super::categories::CategoryEvent::Panel(true) => {
                        this.open_side_panel(SidePanel::CategoryEditor, cx);
                    }
                    super::categories::CategoryEvent::Panel(false) => {
                        if this.side_panel == Some(SidePanel::CategoryEditor) {
                            this.side_panel = None;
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
                    }
                }
                RulesEvent::Mutated => this.on_week_rules_mutated(cx),
                RulesEvent::LeavePage(page) => {
                    this.page = *page;
                    this.today_page().update(cx, |page, cx| {
                        page.state.hover = None;
                        cx.notify();
                    });
                    this.cancel_details(cx);
                }
            }
            cx.notify();
        })
        .detach();
        let panel = cx.new(|cx| RulesLayer::new(page.clone(), true, cx));
        let menus = cx.new(|cx| RulesLayer::new(page.clone(), false, cx));
        RulesLayers { page, panel, menus }
    }

    pub(super) fn rules_page(&self) -> &Entity<RulesScreen> {
        &self.rules_layers.page
    }

    pub(super) fn sync_rules_context(
        &mut self,
        layout: ShellLayout,
        arrangement: ChartArrangement,
        cx: &mut Context<Self>,
    ) {
        let formatter = self.formatter;
        let text_scale = self.text_scale.current();
        let today = self.current_logical_today(cx);
        let active = self.page == Page::Rules;
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let mode = cx.theme().mode;
        let link = self.live_link(cx);
        self.rules_page().update(cx, |page, cx| {
            let changed = !std::rc::Rc::ptr_eq(&page.tokens, &tokens)
                || page.mode != mode
                || page.active != active
                || page.formatter != formatter
                || page.text_scale != text_scale
                || page.today != today
                || page.arrangement != arrangement
                || page.placement != layout.panel;
            page.tokens = tokens;
            page.mode = mode;
            page.active = active;
            page.formatter = formatter;
            page.text_scale = text_scale;
            page.today = today;
            page.arrangement = arrangement;
            page.placement = layout.panel;
            page.categories.update(cx, |store, cx| {
                store.sync_layout(text_scale, arrangement, cx);
                store.sync_context(formatter, link.clone(), active, cx)
            });
            page.link = link;
            if changed {
                cx.notify();
            }
        });
    }

    pub(super) fn open_rules_page(&mut self, cx: &mut Context<Self>) {
        let today = self.current_logical_today(cx);
        let link = self.live_link(cx);
        self.categories.update(cx, |store, cx| {
            store.sync_context(self.formatter, link.clone(), true, cx)
        });
        self.rules_page().update(cx, |page, cx| {
            page.today = today;
            page.link = link;
            page.active = true;
            page.open_rules_page(cx);
            cx.notify();
        });
    }

    pub(super) fn ensure_rules_categories(&mut self, cx: &mut Context<Self>) {
        self.sync_rules_data_context(cx);
        self.categories
            .update(cx, |store, cx| store.ensure_loaded(cx));
    }

    pub(super) fn reload_rules_categories(&mut self, cx: &mut Context<Self>) {
        self.sync_rules_data_context(cx);
        self.categories.update(cx, |store, cx| store.reload(cx));
    }

    pub(super) fn open_privacy_rule(
        &mut self,
        condition: crate::model::rule_editor::PrefilledCondition,
        cx: &mut Context<Self>,
    ) {
        self.sync_rules_data_context(cx);
        self.rules_page()
            .update(cx, |page, cx| page.open_privacy_rule(condition, cx));
    }

    pub(super) fn open_prefilled_classification_rule_set(
        &mut self,
        prefill: crate::model::ClassificationRulePrefill,
        cx: &mut Context<Self>,
    ) {
        self.sync_rules_data_context(cx);
        self.rules_page().update(cx, |page, cx| {
            page.open_prefilled_classification_rule_set(prefill, cx)
        });
    }

    fn sync_rules_data_context(&mut self, cx: &mut Context<Self>) {
        let today = self.current_logical_today(cx);
        let link = self.live_link(cx);
        let formatter = self.formatter;
        let active = self.page == Page::Rules;
        self.categories.update(cx, |store, cx| {
            store.sync_context(formatter, link.clone(), active, cx)
        });
        self.rules_page().update(cx, |page, _| {
            page.today = today;
            page.link = link;
            page.formatter = formatter;
            page.active = active;
        });
    }

    pub(crate) fn day_changed(&mut self, date: LocalDate, cx: &mut Context<Self>) {
        self.today_page()
            .update(cx, |page, cx| page.on_annotations_day_changed(date, cx));
        self.on_week_day_changed(date, cx);
        let today = self.current_logical_today(cx);
        let active = self.page == Page::Rules;
        self.rules_page().update(cx, |page, cx| {
            page.today = today;
            page.active = active;
            page.on_day_changed(date, cx);
        });
        if matches!(self.page, Page::Today | Page::Week) {
            cx.notify();
        }
    }

    pub(super) fn on_rules_mutated(&mut self, cx: &mut Context<Self>) {
        self.sync_rules_data_context(cx);
        self.rules_page()
            .update(cx, |page, cx| page.refresh_unclassified_after_rules(cx));
        self.on_week_rules_mutated(cx);
    }

    pub(super) fn close_rules_category_panel(&mut self, cx: &mut Context<Self>) -> bool {
        self.categories
            .update(cx, |store, cx| store.close_panel(cx))
    }
}
