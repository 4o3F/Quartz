//! SelfReg events and shell-owned placement of its panel and dialogs.

use crate::{
    app::{
        shell::{
            AppShell, Page,
            pages::selfreg::{SelfRegScreen, view::Tab},
            side_panel::SidePanel,
        },
        widgets::Widgets,
    },
    model::selfreg::adjudication::Target,
};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div,
};
use quartz_schema as wire;

#[derive(Debug)]
pub(in crate::app::shell) enum SelfRegEvent {
    Panel(Option<SidePanel>),
    Navigate(Page),
    Review(Target),
    CreateRule,
}
impl EventEmitter<SelfRegEvent> for SelfRegScreen {}

#[derive(Debug)]
pub(in crate::app::shell) struct SelfRegLayers {
    pub(in crate::app::shell) page: Entity<SelfRegScreen>,
    pub(in crate::app::shell) panel: Entity<SelfRegLayer>,
    pub(in crate::app::shell) dialogs: Entity<SelfRegLayer>,
}

#[derive(Debug)]
pub(in crate::app::shell) struct SelfRegLayer {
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
            let shared_tokens = page.context.env.read(cx).tokens.clone();
            let shared_mode = page.context.env.read(cx).mode;
            let shared_text_scale = page.context.env.read(cx).text_scale;
            page.sync_adjudication(window, cx);
            let tokens = shared_tokens;
            let ui = Widgets::new(&tokens, shared_mode, shared_text_scale);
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
                    .children(page.policy_tree().render_policy_dialog(&ui, cx))
            }
        })
    }
}

impl AppShell {
    pub(in crate::app::shell) fn new_selfreg(
        context: crate::app::shell::shell_context::PageContext,
        categories: Entity<crate::app::shell::pages::categories::CategoryStore>,
        cx: &mut Context<Self>,
    ) -> SelfRegLayers {
        let page = cx.new(|cx| SelfRegScreen::new(context, categories, cx));
        cx.subscribe(&page, |this, _, event: &SelfRegEvent, cx| {
            this.handle_selfreg_event(event, cx)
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

    pub(in crate::app::shell) fn selfreg_page(&self) -> &Entity<SelfRegScreen> {
        &self.selfreg_layers.page
    }

    pub(in crate::app::shell) fn open_selfreg_page(&mut self, cx: &mut Context<Self>) {
        self.refresh_shell_context(cx);
        self.selfreg_page().update(cx, |page, cx| {
            page.open_selfreg_page(cx);
            cx.notify();
        });
    }

    pub(in crate::app::shell) fn close_policy_panel(&mut self, cx: &mut Context<Self>) {
        self.selfreg_page().update(cx, |page, cx| {
            page.close_policy_state();
            cx.notify();
        });
        if self.side_panel(cx) == Some(SidePanel::PolicySettle) {
            self.set_side_panel(None, cx);
        }
    }

    pub(in crate::app::shell) fn close_selfreg_panel_for(
        &mut self,
        next: Option<SidePanel>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.side_panel(cx) == next {
            return true;
        }
        let panel = self.side_panel(cx);
        self.selfreg_page().update(cx, |page, cx| {
            let closed = page.cancel_panel(panel);
            cx.notify();
            closed
        })
    }

    pub(in crate::app::shell) fn leave_side_panel_page_with_selfreg(
        &mut self,
        next: Page,
        cx: &mut Context<Self>,
    ) -> bool {
        if next != Page::SelfReg {
            let panel = self.side_panel(cx);
            self.selfreg_page().update(cx, |page, cx| {
                match panel {
                    Some(SidePanel::Adjudication) => page.close_review_state(),
                    Some(SidePanel::PolicySettle) => page.close_policy_state(),
                    _ => {}
                }
                cx.notify();
            });
        }
        self.leave_side_panel_page(next, cx)
    }

    pub(crate) fn open_selfreg_review(
        &mut self,
        intent: wire::selfreg::SelfregOpenReview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_shell_context(cx);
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
                page.selfreg.set_abandon(Some(
                    crate::model::selfreg::chains::AbandonConfirmation {
                        object,
                        generation,
                        version,
                    },
                ));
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
}
