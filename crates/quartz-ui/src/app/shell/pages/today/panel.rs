mod state;
pub(super) use state::TodayPanels;

use super::{
    TodayScreen,
    annotation_editor::generate_annotation_id,
    host::{TodayEvent, TodayPanelAction},
};
use crate::{
    app::{
        measure::TextMeasure,
        shell::{DaySource, DetailsSubject, PanelContent, side_panel::SidePanel},
        widgets::{Segment, Widgets},
    },
    format::Msg,
    layout::PanelPlacement,
    model::{AnnotationEditorEffect, DayTimeContext, TodayPanelTab},
};
use gpui_kit::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    component::ActiveTheme as _, div,
};
use quartz_schema::{self as wire, topic::LocalDate};

impl TodayScreen {
    pub(in crate::app::shell) fn dismiss_annotation_draft(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let dismissed = self.state.panels.annotations.dismiss_draft();
        if dismissed {
            cx.notify();
        }
        dismissed
    }

    pub(in crate::app::shell) fn leave_panel_page(&mut self, cx: &mut Context<Self>) -> bool {
        self.state.panels.annotations.close_draft();
        let had_details = self.state.panels.details.take().is_some();
        cx.notify();
        had_details
    }

    pub(in crate::app::shell) fn replace_panel(
        &mut self,
        current: Option<SidePanel>,
        next: Option<SidePanel>,
        cx: &mut Context<Self>,
    ) -> bool {
        let accepted = self
            .state
            .panels
            .cancel_panel(&mut self.state.timeline, current, next);
        if accepted {
            cx.notify();
        }
        accepted
    }

    pub(in crate::app::shell) fn close_annotation_draft(&mut self, cx: &mut Context<Self>) {
        self.state.panels.annotations.close_draft();
        cx.notify();
    }

    pub(in crate::app::shell) fn panel_focus(&self, _: &gpui_kit::App) -> gpui_kit::FocusHandle {
        self.panel_focus.clone()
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
            self.state.panels.details = None;
            #[cfg(any(test, feature = "preview"))]
            {
                self.state.panels.details =
                    crate::app::shell::open_details(&self.state.day, subject);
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
                if self.state.panels.details.is_some() {
                    focus_window = Some(window);
                }
            }
            TodayPanelAction::Annotations { window } => {
                self.state
                    .panels
                    .ensure_annotation_day_context(&self.state.day);
                let effect = self.state.panels.annotations.load_if_needed();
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
                self.state
                    .panels
                    .open_create_annotation_range(&self.state.day, range, category);
                self.ensure_categories_loaded_for_annotations(cx);
                self.state.timeline.clear_pointer_hover();
                self.state.timeline.dismiss_segment_menu();
                focus_window = Some(window);
            }
            TodayPanelAction::CreateDefault => {
                self.state
                    .panels
                    .open_create_annotation_default(&self.state.day);
                self.ensure_categories_loaded_for_annotations(cx);
            }
            TodayPanelAction::Edit(uuid) => {
                let categories = self.category_store().clone();
                self.state
                    .panels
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

    pub(in crate::app::shell) fn close_side_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell_panel = self.context.nav.read(cx).panel;

        if shell_panel == Some(SidePanel::Annotation)
            && self.state.panels.annotations.mutating() == crate::model::MutationActivity::Busy
        {
            return;
        }
        cx.emit(TodayEvent::Panel(None));
        window.focus(&self.root_focus, cx);
    }

    pub(in crate::app::shell) fn show_details_tab(&mut self, cx: &mut Context<Self>) {
        let panel = self
            .state
            .panels
            .details
            .as_ref()
            .map(|_| SidePanel::Details);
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
                    .panels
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

    pub(in crate::app::shell) fn dismiss_panel_transient(
        &mut self,
        panel: Option<SidePanel>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.dismiss_timeline_transient(cx)
            || (panel == Some(SidePanel::Annotation) && self.dismiss_annotation_draft(cx))
    }

    pub(in crate::app::shell) fn toggle_annotations_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell_panel = self.context.nav.read(cx).panel;

        if shell_panel == Some(crate::app::shell::side_panel::SidePanel::Annotation)
            && self.state.panels.annotations.draft().is_none()
        {
            if self.state.panels.annotations.mutating() == crate::model::MutationActivity::Busy {
                return;
            }
            self.state.panels.annotations.close_draft();
            self.show_details_tab(cx);
            if self.state.panels.details.is_none() {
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
        self.state
            .panels
            .ensure_annotation_day_context(&self.state.day);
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
            .panels
            .annotations
            .set_day_context(context, self.annotation_visibility(cx));
        self.run_annotation_editor_effect(effect, cx);
    }

    pub(super) fn on_annotations_day_changed(&mut self, date: LocalDate, cx: &mut Context<Self>) {
        let effect = self
            .state
            .panels
            .annotations
            .on_day_changed(date, self.annotation_visibility(cx));
        self.run_annotation_editor_effect(effect, cx);
    }

    pub(in crate::app::shell) fn open_create_annotation_range(
        &mut self,
        range: crate::request::UtcRange,
        category: Option<wire::Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.panels.annotations.mutating() == crate::model::MutationActivity::Busy {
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
        range: crate::request::UtcRange,
        category: wire::Uuid,
        cx: &mut Context<Self>,
    ) {
        self.state
            .panels
            .ensure_annotation_day_context(&self.state.day);
        let rules = self.category_store().clone();
        let effect = self.state.panels.annotations.quick_classify(
            range,
            category,
            rules.read(cx).model().categories(),
            generate_annotation_id,
        );
        self.run_annotation_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn open_create_annotation_default(&mut self, cx: &mut Context<Self>) {
        if self.state.panels.annotations.mutating() == crate::model::MutationActivity::Busy {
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
        let effect = self.state.panels.annotations.refresh();
        self.run_annotation_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn submit_annotation_draft(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.panels.annotations.submit(generate_annotation_id);
        self.run_annotation_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn confirm_delete_annotation(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.panels.annotations.confirm_delete();
        self.run_annotation_editor_effect(effect, cx);
        cx.notify();
    }

    pub(in crate::app::shell) fn render_today_panel_tabs(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let shell_panel = self.context.nav.read(cx).panel;
        let shell_formatter = self.context.env.read(cx).formatter;

        if self.state.panels.details.is_none()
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
        let (header, body, footer) = self.state.panels.annotations.render_parts(&view, ui, cx);

        ui.panel(
            "annotations-panel",
            placement,
            header,
            ui.panel_content("annotations-scroll")
                .track_scroll(&self.state.panels.details_scroll)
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

    pub(super) fn run_annotation_editor_effect(
        &mut self,
        effect: AnnotationEditorEffect,
        cx: &mut Context<Self>,
    ) {
        let link = self.data.live.as_ref().and_then(|live| live.link.clone());
        self.state.panels.annotations.run_effect(effect, link, cx);
    }
}
