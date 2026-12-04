//! Settings page events and the shell-owned placement of its panels and dialogs.

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window, div,
};
use quartz_protocol as wire;

use crate::{
    app::{
        shell::{AppShell, Page, pages::settings::SettingsScreen, side_panel::SidePanel},
        widgets::Widgets,
    },
    link::LoadDataErrorCode,
};

#[derive(Debug)]
pub(in crate::app::shell) enum SettingsEvent {
    Enabled(bool),
    CatalogLoading,
    Chains(wire::selfreg::FocusChainsResponse),
    CatalogError(LoadDataErrorCode),
    SourcePanel(bool),
}
impl EventEmitter<SettingsEvent> for SettingsScreen {}

#[derive(Debug)]
pub(in crate::app::shell) struct SettingsLayers {
    pub(in crate::app::shell) panel: Entity<SettingsLayer>,
    pub(in crate::app::shell) dialogs: Entity<SettingsLayer>,
}

/// A separately rendered Settings surface placed by the shell and invalidated by the page.
#[derive(Debug)]
pub(in crate::app::shell) struct SettingsLayer {
    page: Entity<SettingsScreen>,
    panel: bool,
}
impl SettingsLayer {
    pub(super) fn new(page: Entity<SettingsScreen>, panel: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
        Self { page, panel }
    }
}
impl Render for SettingsLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.page.update(cx, |page, cx| {
            let shared = page.context.read(cx).clone();
            let ui = Widgets::new(&shared.tokens, shared.mode, shared.text_scale);
            if self.panel {
                div()
                    .flex()
                    .h_full()
                    .flex_shrink_0()
                    .track_focus(&page.panel_focus)
                    .children(page.render_source_dialog(&ui, shared.placement, window, cx))
            } else {
                let source = (!page.source_panel_open())
                    .then(|| page.render_source_dialog(&ui, shared.placement, window, cx))
                    .flatten();
                div()
                    .absolute()
                    .inset_0()
                    .children(
                        (page.context.read(cx).page == crate::app::shell::Page::Settings)
                            .then(|| page.render_settings_dialog(&ui, cx))
                            .flatten(),
                    )
                    .children(source)
            }
        })
    }
}

impl AppShell {
    pub(in crate::app::shell) fn new_settings(
        context: Entity<crate::app::shell::shell_context::ShellContext>,
        cx: &mut Context<Self>,
    ) -> (Entity<SettingsScreen>, SettingsLayers) {
        let page = cx.new(|cx| SettingsScreen::new(context, cx));
        cx.subscribe(&page, |this, _, event: &SettingsEvent, cx| {
            match event {
                SettingsEvent::Enabled(enabled) => {
                    this.selfreg_enabled = Some(*enabled);
                    this.on_selfreg_snapshot(cx);
                }
                SettingsEvent::CatalogLoading => this.selfreg_page().update(cx, |page, cx| {
                    page.catalog_loading();
                    cx.notify();
                }),
                SettingsEvent::Chains(chains) => this.selfreg_page().update(cx, |page, cx| {
                    page.apply_chains(chains.clone());
                    cx.notify();
                }),
                SettingsEvent::CatalogError(error) => {
                    this.selfreg_page().update(cx, |page, cx| {
                        page.catalog_failed(error.clone());
                        cx.notify();
                    });
                }
                SettingsEvent::SourcePanel(true) => {
                    this.open_side_panel(SidePanel::SignalSourceCreate, cx);
                }
                SettingsEvent::SourcePanel(false) => {
                    if this.side_panel != Some(SidePanel::SignalSourceCreate) {
                        return;
                    }
                    this.side_panel = None;
                    this.sync_panel_context(cx);
                }
            }
            cx.notify();
        })
        .detach();
        let panel = cx.new(|cx| SettingsLayer::new(page.clone(), true, cx));
        let dialogs = cx.new(|cx| SettingsLayer::new(page.clone(), false, cx));
        (page, SettingsLayers { panel, dialogs })
    }

    pub(in crate::app::shell) fn load_selfreg_data(&mut self, cx: &mut Context<Self>) {
        self.settings_screen
            .update(cx, |page, cx| page.load_selfreg_data(cx));
    }
    pub(in crate::app::shell) fn close_settings_source(&mut self, cx: &mut Context<Self>) -> bool {
        let closed = self.settings_screen.update(cx, |page, cx| {
            let closed = page.close_source_dialog_state();
            if closed {
                cx.notify();
            }
            closed
        });
        if closed && self.side_panel == Some(SidePanel::SignalSourceCreate) {
            self.side_panel = None;
            self.sync_panel_context(cx);
        }
        closed
    }
}

impl AppShell {
    pub(crate) fn selfreg_changed(
        &mut self,
        snapshot: wire::selfreg::SelfregSnapshot,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg_page().read(cx).ignores_snapshot(&snapshot) {
            return;
        }
        if self.selfreg_enabled.is_some() {
            self.selfreg_enabled = Some(snapshot.enabled);
        }
        self.settings_screen.update(cx, |page, cx| {
            page.observe_selfreg_snapshot(&snapshot);
            cx.notify();
        });
        if !snapshot.enabled && self.side_panel == Some(SidePanel::SignalSourceCreate) {
            self.side_panel = None;
            self.sync_panel_context(cx);
        }
        self.selfreg_page().update(cx, |page, cx| {
            page.apply_snapshot(snapshot);
            cx.notify();
        });
        self.on_selfreg_snapshot(cx);
        cx.notify();
    }
    pub(crate) fn selfreg_conflict(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::SelfReg {
            self.selfreg_page().update(cx, |page, cx| {
                page.version_conflict();
                cx.notify();
            });
        }
        self.load_selfreg_data(cx);
        if self.page == Page::SelfReg {
            self.open_selfreg_page(cx);
        }
        cx.notify();
    }
}
