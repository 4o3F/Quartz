//! SelfReg events and shell-owned placement of its panel and dialogs.

use super::{
    AppShell, Page,
    selfreg::{Tab, View},
    selfreg_screen::{SelfRegContext, SelfRegScreen},
    side_panel::SidePanel,
};
use crate::{
    app::widgets::Widgets,
    layout::{ChartArrangement, ShellLayout},
    model::selfreg::adjudication::Target,
};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Window, component::ActiveTheme as _, div,
};
use quartz_protocol as wire;

#[derive(Debug)]
pub(super) enum SelfRegEvent {
    Panel(Option<SidePanel>),
    Navigate(Page),
    Review(Target),
    CreateRule,
}
impl EventEmitter<SelfRegEvent> for SelfRegScreen {}

#[derive(Debug)]
pub(super) struct SelfRegLayers {
    pub(super) page: Entity<SelfRegScreen>,
    pub(super) panel: Entity<SelfRegLayer>,
    pub(super) dialogs: Entity<SelfRegLayer>,
}

#[derive(Debug)]
pub(super) struct SelfRegLayer {
    page: Entity<SelfRegScreen>,
    panel: bool,
}
impl SelfRegLayer {
    fn new(page: Entity<SelfRegScreen>, panel: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
        Self { page, panel }
    }
}
impl Render for SelfRegLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.page.update(cx, |page, cx| {
            page.sync_adjudication(window, cx);
            let tokens = page.tokens.clone();
            let ui = Widgets::new(&tokens, page.mode, page.text_scale);
            if self.panel {
                div()
                    .flex()
                    .h_full()
                    .flex_shrink_0()
                    .children(page.render_panel(&ui, cx))
            } else {
                div()
                    .absolute()
                    .inset_0()
                    .children(page.render_focus_dialog(&ui, cx))
                    .children(page.render_policy_dialog(&ui, cx))
            }
        })
    }
}

impl AppShell {
    pub(super) fn new_selfreg(context: SelfRegContext, cx: &mut Context<Self>) -> SelfRegLayers {
        let page = cx.new(|cx| SelfRegScreen::new(context, cx));
        cx.subscribe(&page, |this, _, event: &SelfRegEvent, cx| {
            match event {
                SelfRegEvent::Panel(panel) => {
                    // The page has already run the previous SelfReg panel's cancel path.
                    if let Some(panel) = panel {
                        this.replace_side_panel(Some(*panel));
                    } else if matches!(
                        this.side_panel,
                        Some(
                            SidePanel::SelfregForm
                                | SidePanel::Adjudication
                                | SidePanel::PolicySettle
                        )
                    ) {
                        this.side_panel = None;
                    }
                }
                SelfRegEvent::Navigate(page) => this.set_page(*page, cx),
                SelfRegEvent::Review(target) => this.open_adjudication(target.clone(), cx),
                SelfRegEvent::CreateRule => {
                    let dirty = this.selfreg_page().update(cx, |page, _| {
                        std::mem::replace(&mut page.selfreg_view.dirty, false)
                    });
                    this.set_page(Page::Rules, cx);
                    this.selfreg_page()
                        .update(cx, |page, _| page.selfreg_view.dirty = dirty);
                    if this.page == Page::Rules {
                        this.rules_page().update(cx, |page, cx| {
                            page.open_new_rule_set(cx);
                            page.set_rule_editor_kind(wire::rules::RuleKind::PolicyCheck, cx);
                        });
                    }
                }
            }
            cx.notify();
        })
        .detach();
        let panel = cx.new(|cx| SelfRegLayer::new(page.clone(), true, cx));
        let dialogs = cx.new(|cx| SelfRegLayer::new(page.clone(), false, cx));
        SelfRegLayers {
            page,
            panel,
            dialogs,
        }
    }

    pub(super) fn selfreg_page(&self) -> &Entity<SelfRegScreen> {
        &self
            .selfreg_layers
            .as_ref()
            .expect("window initializes SelfReg layers")
            .page
    }

    pub(super) fn sync_selfreg_data_context(&mut self, cx: &mut Context<Self>) {
        let link = self.live.as_ref().map(|live| live.link.clone());
        let enabled = self.selfreg_enabled;
        let active = self.page == Page::SelfReg;
        let panel = self.side_panel;
        let formatter = self.formatter;
        let hour_cycle = self.live.as_ref().and_then(|live| {
            live.snapshot
                .locale
                .as_ref()
                .map(|locale| locale.hour_cycle)
        });
        self.selfreg_page().update(cx, |page, cx| {
            let changed = page.enabled != enabled
                || page.active != active
                || page.side_panel != panel
                || page.formatter != formatter
                || page.hour_cycle != hour_cycle;
            page.link = link;
            page.enabled = enabled;
            page.active = active;
            page.side_panel = panel;
            page.formatter = formatter;
            page.hour_cycle = hour_cycle;
            if changed {
                cx.notify();
            }
        });
    }

    pub(super) fn sync_selfreg_context(
        &mut self,
        layout: ShellLayout,
        arrangement: ChartArrangement,
        focus_two_columns: bool,
        cx: &mut Context<Self>,
    ) {
        self.sync_selfreg_data_context(cx);
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let mode = cx.theme().mode;
        let text_scale = self.text_scale.current();
        let categories = self.rules_page().read(cx).state.rules.categories().cloned();
        self.selfreg_page().update(cx, |page, cx| {
            let changed = !std::rc::Rc::ptr_eq(&page.tokens, &tokens)
                || page.mode != mode
                || page.text_scale != text_scale
                || page.placement != layout.panel
                || page.arrangement != arrangement
                || page.focus_two_columns != focus_two_columns
                || page.categories != categories;
            page.tokens = tokens;
            page.mode = mode;
            page.text_scale = text_scale;
            page.categories = categories;
            page.placement = layout.panel;
            page.arrangement = arrangement;
            page.focus_two_columns = focus_two_columns;
            if changed {
                cx.notify();
            }
        });
    }

    pub(super) fn open_selfreg_page(&mut self, cx: &mut Context<Self>) {
        self.sync_selfreg_data_context(cx);
        self.selfreg_page().update(cx, |page, cx| {
            page.open_selfreg_page(cx);
            cx.notify();
        });
    }

    pub(super) fn on_selfreg_snapshot(&mut self, cx: &mut Context<Self>) {
        self.sync_selfreg_data_context(cx);
        let changed = self.selfreg_page().update(cx, |page, cx| {
            let changed = page.sync_selfreg_instance();
            if !page.selfreg_visible() {
                page.selfreg.disable();
                page.selfreg_view = View::default();
                page.close_review_state();
            }
            cx.notify();
            changed
        });
        if changed {
            self.settings_screen
                .update(cx, |page, cx| page.reset_selfreg_instance(cx));
            if matches!(
                self.side_panel,
                Some(SidePanel::Adjudication | SidePanel::PolicySettle)
            ) {
                self.side_panel = None;
            }
        }
        if !self.selfreg_visible() {
            if matches!(
                self.side_panel,
                Some(
                    SidePanel::SignalSourceCreate
                        | SidePanel::SelfregForm
                        | SidePanel::Adjudication
                        | SidePanel::PolicySettle
                )
            ) {
                self.side_panel = None;
            }
            if self.page == Page::SelfReg {
                self.page = Page::Today;
            }
            return;
        }
        let source_version = self.settings_screen.read(cx).source_version();
        if changed
            || (self.page == Page::Settings
                && self
                    .selfreg_page()
                    .read(cx)
                    .selfreg
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.version > source_version))
        {
            self.load_selfreg_data(cx);
        }
        self.selfreg_page().update(cx, |page, cx| {
            page.finish_review_target();
            page.refresh_snapshot(cx);
            cx.notify();
        });
    }

    pub(super) fn close_policy_panel(&mut self, cx: &mut Context<Self>) {
        self.selfreg_page().update(cx, |page, cx| {
            page.close_policy_state();
            cx.notify();
        });
        if self.side_panel == Some(SidePanel::PolicySettle) {
            self.side_panel = None;
        }
    }

    pub(super) fn close_selfreg_panel_for(
        &mut self,
        next: Option<SidePanel>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.side_panel == next {
            return true;
        }
        let panel = self.side_panel;
        self.selfreg_page().update(cx, |page, cx| {
            let closed = page.cancel_panel(panel);
            cx.notify();
            closed
        })
    }

    pub(super) fn leave_side_panel_page_with_selfreg(
        &mut self,
        next: Page,
        cx: &mut Context<Self>,
    ) -> bool {
        if next != Page::SelfReg {
            let panel = self.side_panel;
            self.selfreg_page().update(cx, |page, cx| {
                match panel {
                    Some(SidePanel::Adjudication) => page.close_review_state(),
                    Some(SidePanel::PolicySettle) => page.close_policy_state(),
                    _ => {}
                }
                cx.notify();
            });
        }
        self.leave_side_panel_page(next)
    }

    pub(crate) fn open_selfreg_review(
        &mut self,
        intent: wire::selfreg::SelfregOpenReview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_selfreg_data_context(cx);
        if let wire::selfreg::SelfregOpenReview::Abandon {
            object,
            generation,
            version,
        } = intent
        {
            self.set_page(Page::SelfReg, cx);
            self.selfreg_page().update(cx, |page, cx| {
                page.selfreg_view.tab = Tab::Focus;
                page.selfreg_view.menu = None;
                page.selfreg.abandon = Some(crate::model::selfreg::chains::AbandonConfirmation {
                    object,
                    generation,
                    version,
                });
                page.open_selfreg_page(cx);
                cx.notify();
            });
        } else {
            self.selfreg_page().update(cx, |page, cx| {
                page.selfreg_view.open_review = None;
                page.adjudication.state.intent = Some(intent);
                page.sync_adjudication(window, cx);
                cx.notify();
            });
        }
        cx.notify();
    }

    fn open_adjudication(&mut self, target: Target, cx: &mut Context<Self>) {
        if self.live.is_none() || self.selfreg_page().read(cx).selfreg.busy {
            return;
        }
        if !self.open_side_panel(SidePanel::Adjudication, cx) {
            return;
        }
        if self.page == Page::Settings {
            self.close_settings_source(cx);
        }
        self.page = Page::SelfReg;
        self.cancel_details(cx);
        self.today_screen.annotation_editor.close_draft();
        self.sync_selfreg_data_context(cx);
        self.selfreg_page()
            .update(cx, |page, cx| page.begin_adjudication(target, cx));
    }
}

impl<F, S, W> AppShell<F, S, W> {
    pub(super) fn nav_pages(&self) -> impl Iterator<Item = Page> + '_ {
        Page::NAV_ITEMS
            .into_iter()
            .filter(|page| *page != Page::SelfReg || self.selfreg_visible())
    }
    pub(super) fn selfreg_visible(&self) -> bool {
        self.selfreg_enabled == Some(true)
    }
}
