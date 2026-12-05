//! Today page entity, including live queries, inputs, focus and local rendering.

/// Fallback horizontal anchor when opening the classify menu via keyboard before plot layout.
const KEYBOARD_MENU_FALLBACK_X: f32 = 160.;
/// Horizontal inset from the plot left edge when opening the classify menu via keyboard `C`.
const KEYBOARD_MENU_OFFSET_X: f32 = 24.;
/// Vertical anchor when opening the classify menu via keyboard `C`.
const KEYBOARD_MENU_OFFSET_Y: f32 = 220.;

use crate::app::shell::coordination::{ShellSignal, ShellSignalOutcome};

use super::{
    annotation_editor::generate_annotation_id,
    timeline::{TimelineDragMode, TimelineEffect, TimelineInput},
};

use crate::{
    app::{
        measure::TextMeasure,
        shell::{
            DaySource, DetailsSubject, Frame, HoverTarget, LaneMode, Page, PanelContent,
            live::LivePage,
            pages::{
                categories::CategoryStore,
                today::{
                    host::{TodayEvent, TodayPanelAction},
                    state::TodayState,
                },
            },
            side_panel::SidePanel,
        },
        widgets::{Segment, Widgets},
    },
    format::Msg,
    layout::PanelPlacement,
    link::{LoadDataError, RequestCoreError, UtcRange},
    model::{
        AnnotationEditorEffect, DayTimeContext, SegmentId, TimeSpan, TodayPanelTab,
        unclassified::prefill_for_domain,
    },
    timeline_scale::{ScaleFactor, ZoomStep},
};
#[cfg(feature = "preview")]
use gpui_kit::ScrollHandle;
use gpui_kit::{
    AnyElement, App, Bounds, Canvas, ClickEvent, Context, Div, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseMoveEvent, ParentElement as _, Pixels,
    Point, Render, Stateful, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    component::ActiveTheme as _, div, point, px,
};

use quartz_schema as wire;
use quartz_schema::topic::LocalDate;

#[derive(Debug)]
pub(crate) struct TodayScreen {
    pub(in crate::app::shell) context: crate::app::shell::shell_context::PageContext,
    pub(super) state: TodayState,
    pub(super) live: Option<LivePage>,
    #[cfg(feature = "preview")]
    pub(super) preview: Option<crate::app::shell::preview::PreviewDay>,
    #[cfg(feature = "preview")]
    pub(super) preview_scroll: Option<ScrollHandle>,

    pub(super) root_focus: FocusHandle,
    pub(super) panel_focus: FocusHandle,
    categories: Entity<CategoryStore>,
    pub(super) app_icons: Entity<crate::app::shell::app_icons::AppIcons>,
}

impl TodayScreen {
    pub(in crate::app::shell) fn on_shell_signal(
        &mut self,
        signal: &ShellSignal<'_>,
        cx: &mut Context<Self>,
    ) -> ShellSignalOutcome {
        match signal {
            ShellSignal::DayChanged(date) => self.on_annotations_day_changed(*date, cx),
            ShellSignal::Connected { link, snapshot } => {
                self.connect((*link).clone(), (*snapshot).clone(), cx)
            }
            ShellSignal::StateChanged { snapshot, .. } => {
                self.state_changed((*snapshot).clone(), cx)
            }
            ShellSignal::Hiding => self.prepare_hide(),
            ShellSignal::Shown => self.on_shown(cx),
            _ => {}
        }
        ShellSignalOutcome::None
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn new(
        state: TodayState,
        context: crate::app::shell::shell_context::PageContext,
        categories: Entity<CategoryStore>,
        app_icons: Entity<crate::app::shell::app_icons::AppIcons>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        context.observe(crate::app::shell::Page::Today, cx);
        cx.observe_in(&cx.entity(), window, |this, _, window, cx| {
            this.sync_inputs(window, cx);
        })
        .detach();
        cx.subscribe_in(
            &context.env,
            window,
            |this, _, _: &crate::app::shell::shell_context::FormatterChanged, window, cx| {
                this.state.annotations.mark_inputs_dirty();
                this.sync_inputs(window, cx);
            },
        )
        .detach();
        cx.defer_in(window, |this, window, cx| this.sync_inputs(window, cx));

        cx.observe(&categories, |_, _, cx| cx.notify()).detach();
        cx.observe(&app_icons, |_, _, cx| cx.notify()).detach();
        Self {
            context,
            state,
            live: None,
            #[cfg(feature = "preview")]
            preview: None,
            #[cfg(feature = "preview")]
            preview_scroll: None,

            root_focus: cx.focus_handle(),
            panel_focus: cx.focus_handle(),
            categories,
            app_icons,
        }
    }
    pub(in crate::app::shell) fn activate(&mut self, _cx: &mut gpui_kit::Context<Self>) {}

    pub(in crate::app::shell) fn has_details(&self) -> bool {
        self.state.details.is_some()
    }

    pub(in crate::app::shell) fn clear_pointer_hover(&mut self, cx: &mut Context<Self>) {
        self.state.timeline.clear_pointer_hover();
        cx.notify();
    }

    pub(in crate::app::shell) fn dismiss_annotation_draft(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let dismissed = self.state.annotations.dismiss_draft();
        if dismissed {
            cx.notify();
        }
        dismissed
    }

    pub(in crate::app::shell) fn leave_panel_page(&mut self, cx: &mut Context<Self>) -> bool {
        self.state.annotations.close_draft();
        let had_details = self.state.details.take().is_some();
        cx.notify();
        had_details
    }

    pub(in crate::app::shell) fn replace_panel(
        &mut self,
        current: Option<SidePanel>,
        next: Option<SidePanel>,
        cx: &mut Context<Self>,
    ) -> bool {
        let accepted = self.state.cancel_panel(current, next);
        if accepted {
            cx.notify();
        }
        accepted
    }

    pub(in crate::app::shell) fn close_annotation_draft(&mut self, cx: &mut Context<Self>) {
        self.state.annotations.close_draft();
        cx.notify();
    }

    pub(in crate::app::shell) fn panel_focus(&self, _: &gpui_kit::App) -> gpui_kit::FocusHandle {
        self.panel_focus.clone()
    }

    pub(in crate::app::shell) fn can_leave(
        &self,
        _: Page,
        _: crate::app::shell::page_lifecycle::LeaveDecision,
        _: &mut Context<Self>,
    ) -> crate::app::shell::page_lifecycle::LeaveOutcome {
        crate::app::shell::page_lifecycle::LeaveOutcome::Allow
    }

    pub(in crate::app::shell) fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.state.reset_navigation();
        cx.notify();
    }

    pub(in crate::app::shell) fn dismiss_transient(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.dismiss_timeline_transient(cx) {
            return true;
        }
        if self.state.calendar.dismiss() {
            cx.notify();
            return true;
        }
        false
    }

    pub(in crate::app::shell) fn handle_priority_key(
        &mut self,
        _: &gpui_kit::KeyDownEvent,
        _: &mut gpui_kit::Context<Self>,
    ) -> bool {
        false
    }

    pub(in crate::app::shell) fn category_store(&self) -> &Entity<CategoryStore> {
        &self.categories
    }
    pub(in crate::app::shell) fn select(
        &mut self,
        subject: DetailsSubject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(TodayEvent::OpenPanel(TodayPanelAction::Select {
            subject,
            window: window.window_handle(),
        }));
    }

    fn select_after_panel_accepted(&mut self, subject: DetailsSubject, cx: &mut Context<Self>) {
        if matches!(self.state.day.source(), DaySource::Live(_)) {
            self.select_live_details(subject, cx);
        } else {
            self.state.details = None;
            #[cfg(any(test, feature = "preview"))]
            {
                self.state.details = crate::app::shell::open_details(&self.state.day, subject);
            }
        }
        self.show_details_tab(cx);
        self.state.timeline.clear_pointer_hover();
        self.state.timeline.dismiss_segment_menu();
        cx.notify();
    }

    pub(in crate::app::shell) fn apply_panel_action(
        &mut self,
        action: TodayPanelAction,
        cx: &mut Context<Self>,
    ) {
        let mut focus_window = None;
        match action {
            TodayPanelAction::Select { subject, window } => {
                self.select_after_panel_accepted(subject, cx);
                if self.state.details.is_some() {
                    focus_window = Some(window);
                }
            }
            TodayPanelAction::Annotations { window } => {
                self.state.ensure_annotation_day_context();
                let effect = self.state.annotations.load_if_needed();
                self.run_annotation_editor_effect(effect, cx);
                self.ensure_categories_loaded_for_annotations(cx);
                if window.is_some() {
                    self.state.timeline.clear_pointer_hover();
                }
                focus_window = window;
            }
            TodayPanelAction::CreateRange {
                range,
                category,
                window,
            } => {
                self.state.open_create_annotation_range(range, category);
                self.ensure_categories_loaded_for_annotations(cx);
                self.state.timeline.clear_pointer_hover();
                self.state.timeline.dismiss_segment_menu();
                focus_window = Some(window);
            }
            TodayPanelAction::CreateDefault => {
                self.state.open_create_annotation_default();
                self.ensure_categories_loaded_for_annotations(cx);
            }
            TodayPanelAction::Edit(uuid) => {
                let categories = self.category_store().clone();
                self.state
                    .annotations
                    .open_edit(&uuid, categories.read(cx).model().categories());
                self.ensure_categories_loaded_for_annotations(cx);
            }
        }
        if let Some(window) = focus_window {
            let focus = self.panel_focus.clone();
            let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
        }
        cx.notify();
    }
    pub(in crate::app::shell) fn set_hover(
        &mut self,
        target: HoverTarget,
        position: gpui_kit::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.state.timeline.set_hover(target, position) {
            cx.notify();
        }
    }
    pub(in crate::app::shell) fn clear_hover(
        &mut self,
        target: HoverTarget,
        cx: &mut Context<Self>,
    ) {
        if self.state.timeline.clear_hover(target) {
            cx.notify();
        }
    }
    pub(in crate::app::shell) fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::Navigate(page));
    }
    pub(in crate::app::shell) fn close_side_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell_panel = self.context.nav.read(cx).panel;

        if shell_panel == Some(SidePanel::Annotation)
            && self.state.annotations.mutating() == crate::model::MutationActivity::Busy
        {
            return;
        }
        cx.emit(TodayEvent::Panel(None));
        window.focus(&self.root_focus, cx);
    }
    pub(in crate::app::shell) fn show_details_tab(&mut self, cx: &mut Context<Self>) {
        let panel = self.state.details.as_ref().map(|_| SidePanel::Details);
        cx.emit(TodayEvent::Panel(panel));
    }

    pub(in crate::app::shell) fn annotation_visibility(
        &self,
        cx: &gpui_kit::App,
    ) -> crate::model::PageVisibility {
        let shell_panel = self.context.nav.read(cx).panel;

        if shell_panel == Some(SidePanel::Annotation) {
            crate::model::PageVisibility::Visible
        } else {
            crate::model::PageVisibility::Hidden
        }
    }
    pub(in crate::app::shell) fn handle_side_panel_escape(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell_panel = self.context.nav.read(cx).panel;

        if self.dismiss_panel_transient(shell_panel, cx) {
            return;
        }
        self.close_side_panel(window, cx);
    }
    pub(in crate::app::shell) fn dismiss_overlay_on_escape(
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
    pub(in crate::app::shell) fn ensure_rules_categories(&mut self, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::EnsureCategories);
    }
    pub(in crate::app::shell) fn reload_rules_categories(&mut self, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::ReloadCategories);
    }
    pub(in crate::app::shell) fn on_rules_mutated(&mut self, cx: &mut Context<Self>) {
        cx.emit(TodayEvent::RulesMutated);
    }
    pub(in crate::app::shell) fn open_prefilled_classification_rule_set(
        &mut self,
        prefill: crate::model::ClassificationRulePrefill,
        cx: &mut Context<Self>,
    ) {
        cx.emit(TodayEvent::Classification(prefill));
    }
    pub(in crate::app::shell) fn open_privacy_rule(
        &mut self,
        condition: crate::model::rule_editor::PrefilledCondition,
        cx: &mut Context<Self>,
    ) {
        cx.emit(TodayEvent::Privacy(condition));
    }

    pub(in crate::app::shell) fn render_panel(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shell_tokens = self.context.env.read(cx).tokens.clone();
        let shell_mode = self.context.env.read(cx).mode;
        let shell_text_scale = self.context.env.read(cx).text_scale;
        let shell_panel = self.context.nav.read(cx).panel;
        let shell_placement = self.context.nav.read(cx).placement;

        let ui = Widgets::new(&shell_tokens, shell_mode, shell_text_scale);
        let measure = TextMeasure::new(window, ui, cx.theme().font_family.clone());
        match shell_panel {
            Some(SidePanel::Annotation) => Some(
                self.render_annotations_panel(&ui, shell_placement, cx)
                    .into_any_element(),
            ),
            Some(SidePanel::Details) => {
                self.state
                    .details
                    .as_ref()
                    .map(|details| match &details.content {
                        #[cfg(any(test, feature = "preview"))]
                        PanelContent::Fixture(content) => self
                            .render_details(&ui, &measure, content, shell_placement, cx)
                            .into_any_element(),
                        PanelContent::Live(panel) => self
                            .render_live_details(&ui, &measure, panel, shell_placement, cx)
                            .into_any_element(),
                    })
            }
            _ => None,
        }
    }
}

pub(in crate::app::shell) struct TodayLayerCx<'a> {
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
    pub(in crate::app::shell) fn with_ui<R>(
        &self,
        build: impl FnOnce(&Widgets<'_>, &TextMeasure<'_>, ScaleFactor) -> R,
    ) -> R {
        let tokens = crate::app::system_theme::SystemTheme::tokens(self.app);
        let theme = self.app.theme();
        let ui = Widgets::new(
            &tokens,
            theme.mode,
            self.page.context.env.read(self.app).text_scale,
        );
        let measure = TextMeasure::new(self.window, ui, theme.font_family.clone());
        let scale = ScaleFactor::try_new(self.window.scale_factor())
            .expect("GPUI reports a positive, finite window scale factor");
        build(&ui, &measure, scale)
    }
    pub(in crate::app::shell) fn listen<E>(
        &self,
        handler: impl Fn(&mut TodayScreen, &E, &mut Window, &mut Context<TodayScreen>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        self.window.listener_for(self.entity, handler)
    }
}
impl Render for TodayScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shell_tokens = self.context.env.read(cx).tokens.clone();
        let shell_mode = self.context.env.read(cx).mode;
        let shell_text_scale = self.context.env.read(cx).text_scale;
        let shell_arrangement = self.context.nav.read(cx).arrangement;

        let tokens = shell_tokens;
        let ui = Widgets::new(&tokens, shell_mode, shell_text_scale);
        let measure = TextMeasure::new(window, ui, cx.theme().font_family.clone());
        let frame = Frame {
            measure: &measure,
            arrangement: shell_arrangement,
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.root_focus)
            .child(self.render_today(&ui, &frame, cx))
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn dismiss_panel_transient(
        &mut self,
        panel: Option<SidePanel>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.dismiss_timeline_transient(cx)
            || (panel == Some(SidePanel::Annotation) && self.dismiss_annotation_draft(cx))
    }
}

impl TodayScreen {
    pub(super) fn current_logical_today(&self) -> jiff::civil::Date {
        self.day_snapshot()
            .map(|snapshot| snapshot.logical_date)
            .unwrap_or_else(|| self.state.day.date())
    }
}

impl TodayScreen {
    pub(super) fn toggle_calendar(&mut self, cx: &mut Context<Self>) {
        if self
            .day_snapshot()
            .and_then(|snapshot| snapshot.locale)
            .is_none()
        {
            return;
        }
        self.state.calendar.toggle(self.state.day.date());
        self.state.timeline.clear_pointer_hover();
        cx.notify();
    }

    pub(super) fn move_calendar_month(
        &mut self,
        direction: crate::app::shell::calendar::MonthDirection,
        cx: &mut Context<Self>,
    ) {
        let Some(today) = self.day_snapshot().map(|snapshot| snapshot.logical_date) else {
            return;
        };
        if self.state.calendar.step(direction, today) {
            cx.notify();
        }
    }

    pub(super) fn select_calendar_date(&mut self, date: jiff::civil::Date, cx: &mut Context<Self>) {
        self.select_date(date, cx);
        self.state.calendar.dismiss();
        cx.notify();
    }
}

impl TodayScreen {
    pub(in crate::app::shell) fn toggle_annotations_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell_panel = self.context.nav.read(cx).panel;

        if shell_panel == Some(crate::app::shell::side_panel::SidePanel::Annotation)
            && self.state.annotations.draft().is_none()
        {
            if self.state.annotations.mutating() == crate::model::MutationActivity::Busy {
                return;
            }
            self.state.annotations.close_draft();
            self.show_details_tab(cx);
            if self.state.details.is_none() {
                window.focus(&self.root_focus, cx);
            }
            cx.notify();
            return;
        }
        cx.emit(super::host::TodayEvent::OpenPanel(
            super::host::TodayPanelAction::Annotations {
                window: Some(window.window_handle()),
            },
        ));
    }

    pub(in crate::app::shell) fn switch_today_panel_tab(
        &mut self,
        tab: TodayPanelTab,
        cx: &mut Context<Self>,
    ) {
        self.state.ensure_annotation_day_context();
        match tab {
            TodayPanelTab::Details => {
                self.show_details_tab(cx);
            }
            TodayPanelTab::Annotations => {
                cx.emit(super::host::TodayEvent::OpenPanel(
                    super::host::TodayPanelAction::Annotations { window: None },
                ));
                return;
            }
        }
        cx.notify();
    }

    pub(in crate::app::shell) fn ensure_categories_loaded_for_annotations(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.ensure_rules_categories(cx);
    }

    pub(in crate::app::shell) fn on_live_day_context_changed(
        &mut self,
        context: Option<DayTimeContext>,
        cx: &mut Context<Self>,
    ) {
        let effect = self
            .state
            .annotations
            .set_day_context(context, self.annotation_visibility(cx));
        self.run_annotation_editor_effect(effect, cx);
    }

    pub(super) fn on_annotations_day_changed(&mut self, date: LocalDate, cx: &mut Context<Self>) {
        let effect = self
            .state
            .annotations
            .on_day_changed(date, self.annotation_visibility(cx));
        self.run_annotation_editor_effect(effect, cx);
    }

    pub(in crate::app::shell) fn open_create_annotation_range(
        &mut self,
        range: crate::link::UtcRange,
        category: Option<wire::Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.annotations.mutating() == crate::model::MutationActivity::Busy {
            return;
        }
        cx.emit(super::host::TodayEvent::OpenPanel(
            super::host::TodayPanelAction::CreateRange {
                range,
                category,
                window: window.window_handle(),
            },
        ));
    }

    pub(in crate::app::shell) fn quick_classify_range(
        &mut self,
        range: crate::link::UtcRange,
        category: wire::Uuid,
        cx: &mut Context<Self>,
    ) {
        self.state.ensure_annotation_day_context();
        let rules = self.category_store().clone();
        let effect = self.state.annotations.quick_classify(
            range,
            category,
            rules.read(cx).model().categories(),
            generate_annotation_id,
        );
        self.run_annotation_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn open_create_annotation_default(&mut self, cx: &mut Context<Self>) {
        if self.state.annotations.mutating() == crate::model::MutationActivity::Busy {
            return;
        }
        cx.emit(super::host::TodayEvent::OpenPanel(
            super::host::TodayPanelAction::CreateDefault,
        ));
    }

    pub(super) fn open_edit_annotation(
        &mut self,
        uuid: wire::annotations::AnnotationId,
        cx: &mut Context<Self>,
    ) {
        cx.emit(super::host::TodayEvent::OpenPanel(
            super::host::TodayPanelAction::Edit(uuid),
        ));
    }

    pub(super) fn retry_annotations_load(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.annotations.refresh();
        self.run_annotation_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn submit_annotation_draft(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.annotations.submit(generate_annotation_id);
        self.run_annotation_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn confirm_delete_annotation(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.annotations.confirm_delete();
        self.run_annotation_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn run_annotation_editor_effect(
        &mut self,
        effect: AnnotationEditorEffect,
        cx: &mut Context<Self>,
    ) {
        match effect {
            AnnotationEditorEffect::None => {}
            AnnotationEditorEffect::Query {
                date,
                range,
                generation,
            } => {
                let Some(link) = self.live.as_ref().and_then(|live| live.link.clone()) else {
                    self.state.annotations.apply_loaded(
                        generation,
                        date,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                let request = wire::annotations::QueryAnnotationsRequest {
                    start_utc_ms: range.start,
                    end_utc_ms: range.end,
                };
                cx.spawn(async move |this, cx| {
                    let result = link.query_annotations(request).await;
                    let _ = this.update(cx, |this, cx| {
                        this.state
                            .annotations
                            .apply_loaded(generation, date, result);
                        cx.notify();
                    });
                })
                .detach();
            }
            AnnotationEditorEffect::Create { request, date } => {
                let Some(link) = self.live.as_ref().and_then(|live| live.link.clone()) else {
                    let _ = self.state.annotations.apply_write_finished(
                        date,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                        crate::model::PageVisibility::Hidden,
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.create_annotations(request).await.map(|_| ());
                    let _ = this.update(cx, |this, cx| {
                        let succeeded = result.is_ok();
                        let next = this.state.annotations.apply_write_finished(
                            date,
                            result,
                            this.annotation_visibility(cx),
                        );
                        this.run_annotation_editor_effect(next, cx);
                        if succeeded && this.state.day.date() == date {
                            this.retry_day(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            AnnotationEditorEffect::Update { request, date } => {
                let Some(link) = self.live.as_ref().and_then(|live| live.link.clone()) else {
                    let _ = self.state.annotations.apply_write_finished(
                        date,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                        crate::model::PageVisibility::Hidden,
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.update_annotations(request).await.map(|_| ());
                    let _ = this.update(cx, |this, cx| {
                        let succeeded = result.is_ok();
                        let next = this.state.annotations.apply_write_finished(
                            date,
                            result,
                            this.annotation_visibility(cx),
                        );
                        this.run_annotation_editor_effect(next, cx);
                        if succeeded && this.state.day.date() == date {
                            this.retry_day(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            AnnotationEditorEffect::Delete { request, date } => {
                let Some(link) = self.live.as_ref().and_then(|live| live.link.clone()) else {
                    let _ = self.state.annotations.apply_write_finished(
                        date,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                        crate::model::PageVisibility::Hidden,
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.delete_annotations(request).await.map(|_| ());
                    let _ = this.update(cx, |this, cx| {
                        let succeeded = result.is_ok();
                        let next = this.state.annotations.apply_write_finished(
                            date,
                            result,
                            this.annotation_visibility(cx),
                        );
                        this.run_annotation_editor_effect(next, cx);
                        if succeeded && this.state.day.date() == date {
                            this.retry_day(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    pub(in crate::app::shell) fn render_today_panel_tabs(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let shell_panel = self.context.nav.read(cx).panel;
        let shell_formatter = self.context.env.read(cx).formatter;

        if self.state.details.is_none()
            || !matches!(self.state.day.source(), crate::model::DaySource::Live(_))
        {
            return None;
        }
        let selected = match shell_panel {
            Some(crate::app::shell::side_panel::SidePanel::Annotation) => {
                TodayPanelTab::Annotations
            }
            _ => TodayPanelTab::Details,
        };
        Some(
            div()
                .px(ui.metrics.space.l)
                .pb(ui.metrics.space.s)
                .border_b_1()
                .border_color(ui.palette.stroke_divider)
                .child(ui.segmented(
                    "today-side-panel-tabs",
                    [
                        Segment {
                            id: "today-panel-tab-details",
                            label: shell_formatter.text(Msg::TodayAnnotationsTabDetails),
                            value: TodayPanelTab::Details,
                        },
                        Segment {
                            id: "today-panel-tab-annotations",
                            label: shell_formatter.text(Msg::TodayAnnotationsTabAnnotations),
                            value: TodayPanelTab::Annotations,
                        },
                    ],
                    selected,
                    |tab| {
                        cx.listener(move |this, _, _, cx| {
                            this.switch_today_panel_tab(tab, cx);
                        })
                    },
                )),
        )
    }

    pub(in crate::app::shell) fn render_annotations_panel(
        &self,
        ui: &Widgets<'_>,
        placement: PanelPlacement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let clock = |utc| self.clock_utc(utc, cx);
        let view = super::annotation_editor::AnnotationView {
            formatter: self.context.env.read(cx).formatter,
            day: &self.state.day,
            categories: self.category_store(),
            clock_utc: &clock,
        };
        let (header, body, footer) = self.state.annotations.render_parts(&view, ui, cx);

        ui.panel(
            "annotations-panel",
            placement,
            header,
            ui.panel_content("annotations-scroll")
                .track_scroll(&self.state.details_scroll)
                .child(body),
            Some(footer.into_any_element()),
        )
        .track_focus(&self.panel_focus)
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                this.handle_side_panel_escape(window, cx);
                cx.stop_propagation();
            }
        }))
    }
}

impl TodayScreen {
    pub(super) fn today_clamp_now_utc_ms(&self) -> Option<i64> {
        super::timeline::clamp_now_utc_ms(&self.state.day, self.live.as_ref())
    }

    pub(super) fn start_pointer_gesture(
        &mut self,
        event: &gpui_kit::MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let closed_menu = self.state.timeline.dismiss_segment_menu();
        self.state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::Down(event));
        if closed_menu {
            cx.notify();
        }
    }

    pub(super) fn finish_timeline_up(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let now_utc_ms = self.today_clamp_now_utc_ms();
        match self
            .state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::Up { now_utc_ms })
        {
            TimelineEffect::CreateRange(range) => {
                self.state.timeline.select_range(range);
                cx.notify();
            }
            TimelineEffect::Redraw => cx.notify(),
            TimelineEffect::None | TimelineEffect::Select(_) => {}
        }
    }

    pub(super) fn select_tile(
        &mut self,
        event: &ClickEvent,
        subject: DetailsSubject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now_utc_ms = self.today_clamp_now_utc_ms();
        match self.state.timeline.timeline_input(
            &self.state.day,
            TimelineInput::Activate {
                event,
                subject,
                now_utc_ms,
            },
        ) {
            TimelineEffect::Select(subject) => self.select(subject, window, cx),
            TimelineEffect::CreateRange(range) => {
                self.state.timeline.select_range(range);
                cx.notify();
            }
            TimelineEffect::Redraw => cx.notify(),
            TimelineEffect::None => {}
        }
        cx.stop_propagation();
    }

    pub(super) fn move_pointer_gesture(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self
            .state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::Move(event))
            == TimelineEffect::Redraw
        {
            cx.notify();
        }
    }

    pub(in crate::app::shell) fn handle_page_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.state.calendar.is_open()
            || self.state.annotations.draft().is_some()
            || !matches!(
                self.state.day.source(),
                crate::app::shell::DaySource::Live(_)
            )
        {
            return false;
        }
        let mods = &event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return false;
        }
        if !event.keystroke.key.eq_ignore_ascii_case("c") {
            return false;
        }
        let Some(range) = self.state.selected_segment_utc_range() else {
            return false;
        };
        let anchor_x = self
            .state
            .timeline
            .plot_origin_x()
            .unwrap_or(KEYBOARD_MENU_FALLBACK_X)
            + KEYBOARD_MENU_OFFSET_X;
        let domain = self
            .state
            .selected_classification_domain()
            .map(str::to_owned);
        self.open_classify_menu(
            range,
            point(px(anchor_x), px(KEYBOARD_MENU_OFFSET_Y)),
            domain.as_deref(),
            cx,
        );
        true
    }

    pub(super) fn open_segment_classify_menu(
        &mut self,
        id: SegmentId,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(segment) = self.state.day.segment(id) else {
            return;
        };
        let Some(range) = self.state.day.utc_range(segment.span) else {
            return;
        };
        let domain = segment.domain.clone();
        self.open_classify_menu(range, position, domain.as_deref(), cx);
    }

    pub(super) fn open_span_classify_menu(
        &mut self,
        span: TimeSpan,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(range) = self.state.day.utc_range(span) else {
            return;
        };
        self.open_classify_menu(range, position, None, cx);
    }

    pub(super) fn open_classify_menu(
        &mut self,
        range: UtcRange,
        position: Point<Pixels>,
        domain: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            self.state.day.source(),
            crate::app::shell::DaySource::Live(_)
        ) {
            return;
        }
        if self.state.annotations.day_context().is_none() {
            let context = self.state.day.live_time_context();
            let _ = self
                .state
                .annotations
                .set_day_context(context, crate::model::PageVisibility::Hidden);
        }
        self.ensure_categories_loaded_for_annotations(cx);
        self.state.calendar.dismiss();
        self.state
            .timeline
            .open_classify_menu(range, position, domain);
        cx.notify();
    }

    pub(super) fn create_domain_classification_rule(
        &mut self,
        domain: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(prefill) = prefill_for_domain(domain) else {
            return;
        };
        self.set_page(crate::app::shell::Page::Rules, cx);
        self.open_prefilled_classification_rule_set(prefill, cx);
    }

    pub(super) fn set_drag_mode(&mut self, mode: TimelineDragMode, cx: &mut Context<Self>) {
        self.state.timeline.set_drag_mode(mode);
        cx.notify();
    }

    pub(super) fn zoom(&mut self, step: ZoomStep, cx: &mut Context<Self>) {
        self.state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::Zoom(step));
        cx.notify();
    }

    pub(super) fn toggle_full_day(&mut self, cx: &mut Context<Self>) {
        self.state
            .timeline
            .timeline_input(&self.state.day, TimelineInput::ToggleFullDay);
        cx.notify();
    }

    pub(super) fn set_lanes(&mut self, lanes: LaneMode, cx: &mut Context<Self>) {
        self.state.timeline.set_lanes(lanes);
        cx.notify();
    }
}

impl TodayScreen {
    pub(super) fn timeline_view(&self) -> super::timeline::TimelineView<'_> {
        super::timeline::TimelineView {
            canvas: &self.state.timeline,
            day: &self.state.day,
            context: &self.context,
            details: self.state.details.as_ref(),
            annotations: &self.state.annotations,
            live: self.live.as_ref(),
            categories: self.category_store(),
            app_icons: &self.app_icons,
        }
    }
    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_selection_summary();
        self.state.annotations.sync_annotation_inputs_if_needed(
            self.context.env.read(cx).formatter,
            window,
            cx,
        );
        self.sync_selection_inputs(window, cx);
    }
    pub(super) fn sync_selection_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.today_clamp_now_utc_ms();
        self.state
            .timeline
            .sync_selection_inputs(&self.state.day, now, window, cx);
    }
    pub(super) fn update_selection_times(&mut self, cx: &mut Context<Self>) {
        let now = self.today_clamp_now_utc_ms();
        self.state
            .timeline
            .update_selection_times(&self.state.day, now, cx);
    }
    pub(super) fn sync_selection_summary(&mut self) {
        let now = self.today_clamp_now_utc_ms();
        self.state
            .timeline
            .sync_selection_summary(&self.state.day, now);
    }
}

pub(in crate::app::shell) fn page_bounds_layer(
    cx: &Context<TodayScreen>,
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

impl TodayScreen {
    pub(in crate::app::shell) fn dismiss_timeline_transient(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let dismissed = self.state.dismiss_timeline_transient();
        if dismissed {
            cx.notify();
        }
        dismissed
    }
}
