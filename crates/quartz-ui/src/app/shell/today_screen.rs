//! Today page entity, including live queries, inputs, focus and local rendering.

use super::{
    DaySource, DetailsSubject, Frame, HoverTarget, Page, PanelContent,
    categories::CategoryStore,
    live::LivePage,
    side_panel::SidePanel,
    today_host::{TodayEvent, TodayHost},
    today_state::TodayState,
};
use crate::{
    app::{measure::TextMeasure, tokens::Tokens, widgets::Widgets},
    format::Formatter,
    layout::{ChartArrangement, PanelPlacement},
    text_scale::TextScale,
    timeline_scale::ScaleFactor,
};
use gpui_kit::{
    AnyElement, App, Bounds, Canvas, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, ScrollHandle, Styled as _, Window, canvas,
    component::ActiveTheme as _, div,
};
use std::rc::Rc;

#[derive(Debug)]
pub(super) struct TodayContext {
    pub(super) formatter: Formatter,
    pub(super) tokens: Rc<Tokens>,
    pub(super) text_scale: TextScale,
    pub(super) mode: gpui_kit::component::ThemeMode,
}

#[derive(Debug)]
pub(crate) struct TodayScreen {
    pub(super) state: TodayState,
    pub(super) live: Option<LivePage>,
    #[cfg(feature = "preview")]
    pub(super) preview: Option<super::preview::PreviewDay>,
    pub(super) preview_scroll: Option<ScrollHandle>,
    pub(super) formatter: Formatter,
    pub(super) tokens: Rc<Tokens>,
    pub(super) text_scale: TextScale,
    pub(super) mode: gpui_kit::component::ThemeMode,
    pub(super) active: bool,
    pub(super) side_panel: Option<SidePanel>,
    pub(super) placement: PanelPlacement,
    pub(super) arrangement: ChartArrangement,
    pub(super) root_focus: FocusHandle,
    pub(super) panel_focus: FocusHandle,
    categories: Entity<CategoryStore>,
    host: TodayHost,
    pub(super) app_icons: Entity<super::app_icons::AppIcons>,
}

impl TodayScreen {
    pub(super) fn sync_context(
        &mut self,
        frame: &super::page_lifecycle::PageFrame,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let active = frame.page == super::Page::Today;

        let changed = self.formatter != frame.formatter
            || self.text_scale != frame.text_scale
            || !std::rc::Rc::ptr_eq(&self.tokens, &frame.tokens)
            || self.mode != frame.mode
            || self.active != active
            || self.side_panel != frame.panel
            || self.placement != frame.placement
            || self.arrangement != frame.arrangement;
        self.formatter = frame.formatter;
        self.text_scale = frame.text_scale;
        self.tokens = frame.tokens.clone();
        self.mode = frame.mode;
        self.active = active;
        self.side_panel = frame.panel;
        self.placement = frame.placement;
        self.arrangement = frame.arrangement;
        if changed {
            cx.notify();
        }
    }

    pub(super) fn new(
        state: TodayState,
        context: TodayContext,
        categories: Entity<CategoryStore>,
        app_icons: Entity<super::app_icons::AppIcons>,
        host: TodayHost,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&categories, |_, _, cx| cx.notify()).detach();
        cx.observe(&app_icons, |_, _, cx| cx.notify()).detach();
        Self {
            state,
            live: None,
            #[cfg(feature = "preview")]
            preview: None,
            preview_scroll: None,
            formatter: context.formatter,
            tokens: context.tokens,
            text_scale: context.text_scale,
            mode: context.mode,
            active: false,
            side_panel: None,
            placement: PanelPlacement::Closed,
            arrangement: ChartArrangement::Stacked,
            root_focus: cx.focus_handle(),
            panel_focus: cx.focus_handle(),
            categories,
            host,
            app_icons,
        }
    }
    pub(super) fn activate(&mut self, _cx: &mut gpui_kit::Context<Self>) {}

    pub(super) fn live_hour_cycle(&self) -> Option<quartz_protocol::state::HourCycle> {
        self.live.as_ref().and_then(|live| {
            live.snapshot
                .locale
                .as_ref()
                .map(|locale| locale.hour_cycle)
        })
    }

    pub(super) fn sync_panel(&mut self, panel: Option<SidePanel>, cx: &mut Context<Self>) {
        self.side_panel = panel;
        cx.notify();
    }

    pub(super) fn has_details(&self) -> bool {
        self.state.details.is_some()
    }

    pub(super) fn clear_pointer_hover(&mut self, cx: &mut Context<Self>) {
        self.state.hover = None;
        cx.notify();
    }

    pub(super) fn dismiss_annotation_draft(&mut self, cx: &mut Context<Self>) -> bool {
        let dismissed = self.state.dismiss_annotation_draft();
        if dismissed {
            cx.notify();
        }
        dismissed
    }

    pub(super) fn leave_panel_page(&mut self, cx: &mut Context<Self>) -> bool {
        self.side_panel = None;
        self.state.annotation_editor.close_draft();
        let had_details = self.state.details.take().is_some();
        cx.notify();
        had_details
    }

    pub(super) fn replace_panel(
        &mut self,
        current: Option<SidePanel>,
        next: Option<SidePanel>,
        cx: &mut Context<Self>,
    ) -> bool {
        let accepted = self.state.cancel_panel(current, next);
        if accepted {
            self.side_panel = next;
            cx.notify();
        }
        accepted
    }

    pub(super) fn close_annotation_draft(&mut self, cx: &mut Context<Self>) {
        self.state.annotation_editor.close_draft();
        cx.notify();
    }

    pub(super) fn panel_focus(&self) -> &gpui_kit::FocusHandle {
        &self.panel_focus
    }

    pub(super) fn can_leave(
        &self,
        _: Page,
        _: &mut Context<Self>,
    ) -> super::page_lifecycle::LeaveOutcome {
        super::page_lifecycle::LeaveOutcome::Allow
    }

    pub(super) fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.state.reset_navigation();
        cx.notify();
    }

    pub(super) fn dismiss_transient(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.dismiss_timeline_transient(cx) {
            return true;
        }
        if self.state.calendar.take().is_some() {
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn handle_priority_key(
        &mut self,
        _: &gpui_kit::KeyDownEvent,
        _: &mut gpui_kit::Context<Self>,
    ) -> bool {
        false
    }

    pub(super) fn category_store(&self) -> &Entity<CategoryStore> {
        &self.categories
    }
    pub(super) fn select(
        &mut self,
        subject: DetailsSubject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open_side_panel(SidePanel::Details, cx) {
            return;
        }
        if matches!(self.state.day.source(), DaySource::Live(_)) {
            self.select_live_details(subject, cx);
        } else {
            self.state.details = None;
            #[cfg(any(test, feature = "preview"))]
            {
                self.state.details = super::open_details(&self.state.day, subject);
            }
        }
        self.show_details_tab(cx);
        self.state.hover = None;
        self.state.segment_menu = None;
        if self.state.details.is_some() {
            window.focus(&self.panel_focus, cx);
        }
        cx.notify();
    }
    pub(super) fn set_hover(
        &mut self,
        target: HoverTarget,
        position: gpui_kit::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.state.set_hover(target, position) {
            cx.notify();
        }
    }
    pub(super) fn clear_hover(&mut self, target: HoverTarget, cx: &mut Context<Self>) {
        if self.state.clear_hover(target) {
            cx.notify();
        }
    }
    pub(super) fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::Navigate(page));
    }
    pub(super) fn open_side_panel(&mut self, panel: SidePanel, cx: &mut Context<Self>) -> bool {
        if !self.host.open_panel(panel, cx) {
            return false;
        }
        self.side_panel = Some(panel);
        true
    }
    pub(super) fn close_side_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.side_panel == Some(SidePanel::Annotation)
            && self.state.annotation_editor.mutating() == crate::model::MutationActivity::Busy
        {
            return;
        }
        cx.emit(TodayEvent::Panel(None));
        window.focus(&self.root_focus, cx);
    }
    pub(super) fn show_details_tab(&mut self, cx: &mut Context<Self>) {
        self.side_panel = self.state.details.as_ref().map(|_| SidePanel::Details);
        cx.emit(TodayEvent::Panel(self.side_panel));
    }
    pub(super) fn annotation_visibility(&self) -> crate::model::PageVisibility {
        if self.side_panel == Some(SidePanel::Annotation) {
            crate::model::PageVisibility::Visible
        } else {
            crate::model::PageVisibility::Hidden
        }
    }
    pub(super) fn handle_side_panel_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dismiss_timeline_transient(cx) {
            return;
        }
        if self.side_panel == Some(SidePanel::Annotation) && self.state.dismiss_annotation_draft() {
            cx.notify();
            return;
        }
        self.close_side_panel(window, cx);
    }
    pub(super) fn dismiss_overlay_on_escape(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            self.handle_side_panel_escape(window, cx);
            cx.stop_propagation();
        }
    }
    pub(super) fn ensure_rules_categories(&mut self, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::EnsureCategories);
    }
    pub(super) fn reload_rules_categories(&mut self, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::ReloadCategories);
    }
    pub(super) fn on_rules_mutated(&mut self, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::RulesMutated);
    }
    pub(super) fn open_prefilled_classification_rule_set(
        &mut self,
        prefill: crate::model::ClassificationRulePrefill,
        cx: &mut Context<Self>,
    ) {
        cx.emit(TodayEvent::Classification(prefill));
    }
    pub(super) fn open_privacy_rule(
        &mut self,
        condition: crate::model::rule_editor::PrefilledCondition,
        cx: &mut Context<Self>,
    ) {
        cx.emit(TodayEvent::Privacy(condition));
    }

    pub(super) fn bounds_layer(
        &self,
        cx: &Context<Self>,
        build: impl FnOnce(&TodayLayerCx<'_>) -> AnyElement + 'static,
    ) -> Canvas<AnyElement> {
        let entity = cx.entity();
        canvas(
            move |bounds, window, app| {
                let mut element = build(&TodayLayerCx {
                    page: entity.read(app),
                    entity: &entity,
                    bounds,
                    window,
                    app,
                });
                element.prepaint_as_root(bounds.origin, bounds.size.into(), window, app);
                element
            },
            |_, mut element, window, app| element.paint(window, app),
        )
        .absolute()
        .size_full()
    }
    pub(super) fn render_panel(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ui = Widgets::new(&self.tokens, self.mode, self.text_scale);
        let measure = TextMeasure::new(window, ui, cx.theme().font_family.clone());
        match self.side_panel {
            Some(SidePanel::Annotation) => Some(
                self.render_annotations_panel(&ui, self.placement, cx)
                    .into_any_element(),
            ),
            Some(SidePanel::Details) => {
                self.state
                    .details
                    .as_ref()
                    .map(|details| match &details.content {
                        #[cfg(any(test, feature = "preview"))]
                        PanelContent::Fixture(content) => self
                            .render_details(&ui, &measure, content, self.placement, cx)
                            .into_any_element(),
                        PanelContent::Live(panel) => self
                            .render_live_details(&ui, &measure, panel, self.placement, cx)
                            .into_any_element(),
                    })
            }
            _ => None,
        }
    }
}

pub(super) struct TodayLayerCx<'a> {
    pub(super) page: &'a TodayScreen,
    pub(super) entity: &'a Entity<TodayScreen>,
    pub(super) bounds: Bounds<Pixels>,
    pub(super) window: &'a Window,
    pub(super) app: &'a App,
}
impl std::fmt::Debug for TodayLayerCx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TodayLayerCx")
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}
impl TodayLayerCx<'_> {
    pub(super) fn with_ui<R>(
        &self,
        build: impl FnOnce(&Widgets<'_>, &TextMeasure<'_>, ScaleFactor) -> R,
    ) -> R {
        let tokens = crate::app::system_theme::SystemTheme::tokens(self.app);
        let theme = self.app.theme();
        let ui = Widgets::new(&tokens, theme.mode, self.page.text_scale);
        let measure = TextMeasure::new(self.window, ui, theme.font_family.clone());
        let scale = ScaleFactor::try_new(self.window.scale_factor())
            .expect("GPUI reports a positive, finite window scale factor");
        build(&ui, &measure, scale)
    }
    pub(super) fn listen<E>(
        &self,
        handler: impl Fn(&mut TodayScreen, &E, &mut Window, &mut Context<TodayScreen>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        self.window.listener_for(self.entity, handler)
    }
}
impl Render for TodayScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_annotation_inputs_if_needed(window, cx);
        self.sync_selection_inputs(window, cx);
        let tokens = self.tokens.clone();
        let ui = Widgets::new(&tokens, self.mode, self.text_scale);
        let measure = TextMeasure::new(window, ui, cx.theme().font_family.clone());
        let frame = Frame {
            measure: &measure,
            arrangement: self.arrangement,
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.root_focus)
            .child(self.render_today(&ui, &frame, cx))
    }
}
