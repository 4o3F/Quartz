//! Settings page events and the shell-owned placement of its panels and dialogs.

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window, component::ActiveTheme as _, div,
};
use quartz_protocol as wire;

use super::{
    AppShell, Page,
    settings_screen::{SettingsContext, SettingsScreen},
    side_panel::SidePanel,
};
use crate::{
    app::widgets::Widgets,
    layout::{ChartArrangement, ShellLayout},
    link::LoadDataErrorCode,
};

#[derive(Debug)]
pub(super) enum SettingsEvent {
    Enabled(bool),
    CatalogLoading,
    Chains(wire::selfreg::FocusChainsResponse),
    CatalogError(LoadDataErrorCode),
    SourcePanel(bool),
}
impl EventEmitter<SettingsEvent> for SettingsScreen {}

#[derive(Debug)]
pub(super) struct SettingsLayers {
    pub(super) panel: Entity<SettingsLayer>,
    pub(super) dialogs: Entity<SettingsLayer>,
}

/// A separately rendered Settings surface placed by the shell and invalidated by the page.
#[derive(Debug)]
pub(super) struct SettingsLayer {
    page: Entity<SettingsScreen>,
    panel: bool,
}
impl SettingsLayer {
    fn new(page: Entity<SettingsScreen>, panel: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
        Self { page, panel }
    }
}
impl Render for SettingsLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.page.update(cx, |page, cx| {
            let ui = Widgets::new(&page.tokens, page.mode, page.text_scale);
            if self.panel {
                div()
                    .flex()
                    .h_full()
                    .flex_shrink_0()
                    .track_focus(&page.panel_focus)
                    .children(page.render_source_dialog(&ui, page.placement, window, cx))
            } else {
                let source = (!page.source_panel_open())
                    .then(|| page.render_source_dialog(&ui, page.placement, window, cx))
                    .flatten();
                div()
                    .absolute()
                    .inset_0()
                    .children(
                        page.active
                            .then(|| page.render_settings_dialog(&ui, cx))
                            .flatten(),
                    )
                    .children(source)
            }
        })
    }
}

impl AppShell {
    pub(super) fn new_settings(
        context: SettingsContext,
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
                    page.selfreg.loading = true;
                    cx.notify();
                }),
                SettingsEvent::Chains(chains) => this.selfreg_page().update(cx, |page, cx| {
                    page.selfreg.apply_chains(chains.clone());
                    cx.notify();
                }),
                SettingsEvent::CatalogError(error) => {
                    this.selfreg_page().update(cx, |page, cx| {
                        page.selfreg.loading = false;
                        page.selfreg.error = Some(error.clone());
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
                }
            }
            cx.notify();
        })
        .detach();
        let panel = cx.new(|cx| SettingsLayer::new(page.clone(), true, cx));
        let dialogs = cx.new(|cx| SettingsLayer::new(page.clone(), false, cx));
        (page, SettingsLayers { panel, dialogs })
    }

    /// Passes frame context without invalidating the page when values have not changed.
    pub(super) fn sync_settings_context(
        &mut self,
        layout: ShellLayout,
        arrangement: ChartArrangement,
        cx: &mut Context<Self>,
    ) {
        let formatter = self.formatter;
        let scale = self.text_scale.current();
        let today = self.current_logical_today(cx);
        let first_weekday = self.effective_first_weekday(cx);
        let active = self.page == Page::Settings;
        let hour_cycle = self
            .day_snapshot(cx)
            .and_then(|snapshot| snapshot.locale)
            .map(|locale| locale.hour_cycle);
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let mode = cx.theme().mode;
        self.settings_screen.update(cx, |page, cx| {
            let changed = !std::rc::Rc::ptr_eq(&page.tokens, &tokens)
                || page.mode != mode
                || page.active != active
                || page.formatter != formatter
                || page.text_scale != scale
                || page.today != today
                || page.first_weekday != first_weekday
                || page.hour_cycle != hour_cycle
                || page.arrangement != arrangement
                || page.placement != layout.panel;
            if page.formatter != formatter {
                page.settings_selects.mark_dirty();
            }
            page.tokens = tokens;
            page.mode = mode;
            page.active = active;
            page.formatter = formatter;
            page.text_scale = scale;
            page.today = today;
            page.first_weekday = first_weekday;
            page.hour_cycle = hour_cycle;
            page.arrangement = arrangement;
            page.placement = layout.panel;
            if changed {
                cx.notify();
            }
        });
    }

    pub(super) fn load_selfreg_data(&mut self, cx: &mut Context<Self>) {
        self.settings_screen
            .update(cx, |page, cx| page.load_selfreg_data(cx));
    }
    pub(super) fn close_settings_source(&mut self, cx: &mut Context<Self>) -> bool {
        let closed = self.settings_screen.update(cx, |page, cx| {
            let closed = page.close_source_dialog_state();
            if closed {
                cx.notify();
            }
            closed
        });
        if closed && self.side_panel == Some(SidePanel::SignalSourceCreate) {
            self.side_panel = None;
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
        if self
            .selfreg_page()
            .read(cx)
            .selfreg
            .snapshot
            .as_ref()
            .is_some_and(|old| {
                old.instance_id == snapshot.instance_id && old.version > snapshot.version
            })
        {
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
        }
        self.selfreg_page().update(cx, |page, cx| {
            page.observe_toast_feedback(snapshot.toast_feedback);
            page.selfreg.apply_snapshot(snapshot);
            cx.notify();
        });
        self.on_selfreg_snapshot(cx);
        cx.notify();
    }
    pub(crate) fn selfreg_conflict(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::SelfReg {
            self.selfreg_page().update(cx, |page, cx| {
                page.selfreg.version_conflict();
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
