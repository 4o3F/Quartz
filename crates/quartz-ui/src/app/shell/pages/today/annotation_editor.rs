//! Today saved-annotations side panel and general create/edit/delete annotation editor (M4-H13).
mod fields;

use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window,
    assets::IconName,
    component::input::{Input, InputEvent, InputState, Textarea, TextareaState},
    div,
    prelude::FluentBuilder as _,
    px,
};
use quartz_protocol as wire;
use quartz_protocol::topic::LocalDate;

use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::pages::today::TodayScreen,
        tokens::ContrastMode,
        widgets::{
            ButtonContent, ButtonStyle, ChipTone, ControlState, FieldOptions, InfoBarStyle,
            InputOptions, RampExt as _, Segment, SegmentOptions, SkeletonTone, Widgets,
        },
    },
    format::{Arg, Msg},
    layout::PanelPlacement,
    link::{LoadDataError, RequestCoreError},
    model::{
        AnnotationCategoryDisplay, AnnotationDraft, AnnotationEditorEffect, AnnotationEditorMode,
        AnnotationList, AnnotationWriteNotice, DayTimeContext, DeleteConfirmState,
        EndpointBoundary, EndpointRole, FoldChoice, LoadState, MutationActivity, OutsideDayHint,
        SavedAnnotationRow, TodayPanelTab, ValidateAnnotationDraftError,
        ValidateAnnotationTimeError, categories::CategoryArchiveState, format_note_excerpt,
        resolve_annotation_category,
    },
};

/// Static skeleton row count while loading saved annotations.
const ANNOTATION_SKELETON_ROWS: usize = 5;
/// Height of one static annotation skeleton card in logical pixels.
const ANNOTATION_SKELETON_HEIGHT: f32 = 56.;
/// Horizontal padding inside compact kind/status badges.
const BADGE_PADDING_X: f32 = 6.;
/// Vertical padding inside compact kind/status badges.
const BADGE_PADDING_Y: f32 = 2.;

/// Input entities sharing the annotation draft's synchronization request.
#[derive(Debug, Default)]
pub(in crate::app::shell) struct AnnotationInputs {
    pub(super) start: Option<Entity<InputState>>,
    pub(super) end: Option<Entity<InputState>>,
    pub(super) label: Option<Entity<InputState>>,
    pub(super) note: Option<Entity<TextareaState>>,
}

impl TodayScreen {
    /// Synchronizes GPUI text/editor input entities with programmatic draft transitions during
    /// render where `Window` is live.
    pub(in crate::app::shell) fn sync_annotation_inputs_if_needed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.state.annotation_inputs.take_dirty() {
            return;
        }
        let Some(draft) = self.state.annotation_editor.draft() else {
            return;
        };
        let start = draft.start_input.clone();
        let end = draft.end_input.clone();
        let label = draft.label_input.clone();
        let note = draft.note_input.clone();

        let time_placeholder = self
            .formatter
            .text(Msg::TodayAnnotationsEditorTimePlaceholder);
        let label_placeholder = self
            .formatter
            .text(Msg::TodayAnnotationsEditorLabelPlaceholder);
        let note_placeholder = self
            .formatter
            .text(Msg::TodayAnnotationsEditorNotePlaceholder);

        self.sync_annotation_start_input(&start, time_placeholder.clone(), window, cx);
        self.sync_annotation_end_input(&end, time_placeholder, window, cx);
        self.sync_annotation_label_input(&label, label_placeholder, window, cx);
        self.sync_annotation_note_input(&note, note_placeholder, window, cx);
    }

    pub(super) fn sync_annotation_start_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.state.annotation_inputs.state.start.clone() {
            input.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx);
                if state.value() != initial {
                    state.set_value(initial.to_owned(), window, cx);
                }
            });
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |state, cx| {
            state.set_value(initial.to_owned(), window, cx);
        });
        cx.subscribe(&input, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value().to_string();
                this.state.annotation_editor.set_start_input(value);
                cx.notify();
            }
        })
        .detach();
        self.state.annotation_inputs.state.start = Some(input);
    }

    pub(super) fn sync_annotation_end_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.state.annotation_inputs.state.end.clone() {
            input.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx);
                if state.value() != initial {
                    state.set_value(initial.to_owned(), window, cx);
                }
            });
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |state, cx| {
            state.set_value(initial.to_owned(), window, cx);
        });
        cx.subscribe(&input, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value().to_string();
                this.state.annotation_editor.set_end_input(value);
                cx.notify();
            }
        })
        .detach();
        self.state.annotation_inputs.state.end = Some(input);
    }

    pub(super) fn sync_annotation_label_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.state.annotation_inputs.state.label.clone() {
            input.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx);
                if state.value() != initial {
                    state.set_value(initial.to_owned(), window, cx);
                }
            });
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |state, cx| {
            state.set_value(initial.to_owned(), window, cx);
        });
        cx.subscribe(&input, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value().to_string();
                this.state.annotation_editor.set_label_input(value);
                cx.notify();
            }
        })
        .detach();
        self.state.annotation_inputs.state.label = Some(input);
    }

    pub(super) fn sync_annotation_note_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.state.annotation_inputs.state.note.clone() {
            editor.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx);
                if state.value() != initial {
                    state.set_value(initial.to_owned(), window, cx);
                }
            });
            return;
        }
        let editor = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder));
        editor.update(cx, |state, cx| {
            state.set_value(initial.to_owned(), window, cx);
        });
        cx.subscribe(&editor, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value().to_string();
                this.state.annotation_editor.set_note_input(value);
                cx.notify();
            }
        })
        .detach();
        self.state.annotation_inputs.state.note = Some(editor);
    }

    /// Toggles or opens the Today saved-annotations side panel from Today's date bar.
    pub(in crate::app::shell) fn toggle_annotations_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.side_panel == Some(crate::app::shell::side_panel::SidePanel::Annotation)
            && self.state.annotation_editor.draft().is_none()
        {
            if self.state.annotation_editor.mutating() == crate::model::MutationActivity::Busy {
                return;
            }
            self.state.annotation_editor.close_draft();
            self.show_details_tab(cx);
            if self.state.details.is_none() {
                window.focus(&self.root_focus, cx);
            }
            cx.notify();
            return;
        }
        if !self.open_side_panel(crate::app::shell::side_panel::SidePanel::Annotation, cx) {
            return;
        }
        self.state.ensure_annotation_day_context();
        let effect = self.state.annotation_editor.load_if_needed();
        self.run_annotation_editor_effect(effect, cx);
        self.ensure_categories_loaded_for_annotations(cx);
        self.state.hover = None;
        window.focus(&self.panel_focus, cx);
        cx.notify();
    }

    /// Switches between Details and Annotations inside Today's right-hand side panel.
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
                if !self.open_side_panel(crate::app::shell::side_panel::SidePanel::Annotation, cx) {
                    return;
                }
                let effect = self.state.annotation_editor.load_if_needed();
                self.run_annotation_editor_effect(effect, cx);
            }
        }
        if tab == TodayPanelTab::Annotations {
            self.ensure_categories_loaded_for_annotations(cx);
        }
        cx.notify();
    }

    /// Ensures the shared `CategoryCatalog` is loaded so annotation rows and picker resolve
    /// active categories without duplicating catalog state.
    pub(in crate::app::shell) fn ensure_categories_loaded_for_annotations(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.ensure_rules_categories(cx);
    }

    /// Updates the annotations model when the live day loads or changes dates.
    pub(in crate::app::shell) fn on_live_day_context_changed(
        &mut self,
        context: Option<DayTimeContext>,
        cx: &mut Context<Self>,
    ) {
        let effect = self
            .state
            .annotation_editor
            .set_day_context(context, self.annotation_visibility());
        self.run_annotation_editor_effect(effect, cx);
    }

    /// Handles a `day` topic push for `date`, refreshing annotations if that day is shown.
    pub(in crate::app::shell) fn on_annotations_day_changed(
        &mut self,
        date: LocalDate,
        cx: &mut Context<Self>,
    ) {
        let effect = self
            .state
            .annotation_editor
            .on_day_changed(date, self.annotation_visibility());
        self.run_annotation_editor_effect(effect, cx);
    }

    /// Opens the annotation editor in create mode for a preselected UTC range and optional typed
    /// category UUID (H14 drag-select and H15 context menu "Other…").
    pub(in crate::app::shell) fn open_create_annotation_range(
        &mut self,
        range: crate::link::UtcRange,
        category: Option<wire::Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.annotation_editor.mutating() == crate::model::MutationActivity::Busy {
            return;
        }
        if !self.open_side_panel(crate::app::shell::side_panel::SidePanel::Annotation, cx) {
            return;
        }
        self.state.open_create_annotation_range(range, category);
        self.ensure_categories_loaded_for_annotations(cx);
        self.state.hover = None;
        self.state.segment_menu = None;
        window.focus(&self.panel_focus, cx);
        cx.notify();
    }

    /// Directly creates a category-override annotation for `range` and active `category` (H15),
    /// then refreshes the shown day on success or surfaces the H13 write notice on failure.
    pub(in crate::app::shell) fn quick_classify_range(
        &mut self,
        range: crate::link::UtcRange,
        category: wire::Uuid,
        cx: &mut Context<Self>,
    ) {
        self.state.ensure_annotation_day_context();
        let rules = self.category_store().clone();
        let effect = self.state.annotation_editor.quick_classify(
            range,
            category,
            rules.read(cx).model().categories(),
            generate_annotation_id,
        );
        self.run_annotation_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn open_create_annotation_default(&mut self, cx: &mut Context<Self>) {
        if self.state.annotation_editor.mutating() == crate::model::MutationActivity::Busy {
            return;
        }
        if !self.open_side_panel(crate::app::shell::side_panel::SidePanel::Annotation, cx) {
            return;
        }
        self.state.open_create_annotation_default();
        self.ensure_categories_loaded_for_annotations(cx);
        cx.notify();
    }

    pub(super) fn open_edit_annotation(
        &mut self,
        uuid: wire::annotations::AnnotationId,
        cx: &mut Context<Self>,
    ) {
        if !self.open_side_panel(crate::app::shell::side_panel::SidePanel::Annotation, cx) {
            return;
        }
        let rules = self.category_store().clone();
        self.state
            .annotation_editor
            .open_edit(&uuid, rules.read(cx).model().categories());
        self.state.annotation_inputs.mark_dirty();
        self.ensure_categories_loaded_for_annotations(cx);
        cx.notify();
    }

    pub(super) fn retry_annotations_load(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.annotation_editor.refresh();
        self.run_annotation_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn submit_annotation_draft(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.annotation_editor.submit(generate_annotation_id);
        self.run_annotation_editor_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn confirm_delete_annotation(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.annotation_editor.confirm_delete();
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
                    self.state.annotation_editor.apply_loaded(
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
                            .annotation_editor
                            .apply_loaded(generation, date, result);
                        cx.notify();
                    });
                })
                .detach();
            }
            AnnotationEditorEffect::Create { request, date } => {
                let Some(link) = self.live.as_ref().and_then(|live| live.link.clone()) else {
                    let _ = self.state.annotation_editor.apply_write_finished(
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
                        let next = this.state.annotation_editor.apply_write_finished(
                            date,
                            result,
                            this.annotation_visibility(),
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
                    let _ = self.state.annotation_editor.apply_write_finished(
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
                        let next = this.state.annotation_editor.apply_write_finished(
                            date,
                            result,
                            this.annotation_visibility(),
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
                    let _ = self.state.annotation_editor.apply_write_finished(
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
                        let next = this.state.annotation_editor.apply_write_finished(
                            date,
                            result,
                            this.annotation_visibility(),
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

    /// Renders the `[Details | Annotations]` tab switcher inside Today's side panel whenever a
    /// live details subject is open.
    pub(in crate::app::shell) fn render_today_panel_tabs(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if self.state.details.is_none()
            || !matches!(self.state.day.source(), crate::model::DaySource::Live(_))
        {
            return None;
        }
        let selected = match self.side_panel {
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
                            label: self.formatter.text(Msg::TodayAnnotationsTabDetails),
                            value: TodayPanelTab::Details,
                        },
                        Segment {
                            id: "today-panel-tab-annotations",
                            label: self.formatter.text(Msg::TodayAnnotationsTabAnnotations),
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

    /// Renders the right-hand 360 px Today annotations side panel (list or create/edit editor).
    pub(in crate::app::shell) fn render_annotations_panel(
        &self,
        ui: &Widgets<'_>,
        placement: PanelPlacement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (header, body, footer) = match self.state.annotation_editor.draft() {
            Some(draft) => (
                self.render_annotation_editor_header(ui, draft, cx),
                self.render_annotation_editor_body(ui, draft, cx),
                Some(self.render_annotation_editor_footer(ui, draft, cx)),
            ),
            None => (
                self.render_annotations_list_header(ui, cx),
                self.render_annotations_list_body(ui, cx),
                Some(self.render_annotations_list_footer(ui, cx)),
            ),
        };

        ui.panel(
            "annotations-panel",
            placement,
            header,
            ui.panel_content("annotations-scroll")
                .track_scroll(&self.state.details_scroll)
                .child(body),
            footer.map(IntoElement::into_any_element),
        )
        .track_focus(&self.panel_focus)
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                this.handle_side_panel_escape(window, cx);
                cx.stop_propagation();
            }
        }))
    }

    pub(super) fn render_annotations_list_header(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Div {
        let count = self
            .state
            .annotation_editor
            .list()
            .map_or(0, |list| list.items.len());
        let subtitle = self.formatter.text_with(
            Msg::TodayAnnotationsSubtitle,
            &[
                Arg::Value.with(&self.formatter.month_day(self.state.day.date())),
                Arg::Count.with(&count.to_string()),
            ],
        );
        ui.panel_head(
            crate::app::widgets::HeaderOptions {
                title: &self.formatter.text(Msg::TodayAnnotationsTitle),
                description: Some(&subtitle),
                meta: None,
            },
            None,
            None,
            None,
            ui.icon_button(
                "annotations-close",
                Density::Standard,
                IconName::Close,
                self.formatter.text(Msg::SelfregClose),
                ControlState::Rest,
            )
            .on_click(cx.listener(|this, _, window, cx| this.close_side_panel(window, cx))),
        )
    }

    pub(super) fn render_annotations_list_footer(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Div {
        let label = ButtonContent::IconLabel(
            IconName::Plus,
            self.formatter.text(Msg::TodayAnnotationsActionNew),
        );
        let button = if self.state.annotation_editor.day_context().is_some() {
            ui.accent_button("annotations-new", Density::Standard, label)
                .on_click(cx.listener(|this, _, _, cx| this.open_create_annotation_default(cx)))
        } else {
            ui.disabled_button("annotations-new", Density::Standard, label)
        };
        div().flex().justify_end().child(button)
    }

    pub(super) fn render_annotations_list_body(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;

        match self.state.annotation_editor.list_state() {
            None | Some(LoadState::Loading) => {
                div()
                    .flex()
                    .flex_col()
                    .gap(space.s)
                    .children((0..ANNOTATION_SKELETON_ROWS).map(|_| {
                        ui.skeleton_block(SkeletonTone::Subtle)
                            .h(px(ANNOTATION_SKELETON_HEIGHT))
                            .w_full()
                            .rounded(ui.metrics.radius.overlay)
                    }))
            }
            Some(LoadState::Stale) => ui
                .card()
                .p(space.m)
                .flex()
                .flex_col()
                .gap(space.s)
                .child(
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(palette.text_secondary)
                        .child(self.formatter.text(Msg::TodayAnnotationsStaleMessage)),
                )
                .child(
                    div().child(
                        ui.button(
                            "annotations-retry-stale",
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::RetryDay)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.retry_annotations_load(cx))),
                    ),
                ),
            Some(LoadState::Failed(error)) => ui
                .card()
                .p(space.m)
                .flex()
                .flex_col()
                .gap(space.s)
                .child(
                    div()
                        .ramp(ui, Ramp::BodyStrong)
                        .child(self.formatter.text(Msg::TodayAnnotationsLoadFailedTitle)),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(palette.text_secondary)
                        .child(self.formatter.text(if error.is_busy() {
                            Msg::DayBusy
                        } else {
                            Msg::TodayAnnotationsLoadFailedMessage
                        })),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .font(ui.mono_font())
                        .text_color(palette.text_tertiary)
                        .child(error.code().to_string()),
                )
                .child(
                    div().child(
                        ui.button(
                            "annotations-retry-failed",
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::RetryDay)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.retry_annotations_load(cx))),
                    ),
                ),
            Some(LoadState::Ready(list)) => self.render_annotations_ready_list(ui, list, cx),
        }
    }

    pub(super) fn render_annotations_ready_list(
        &self,
        ui: &Widgets<'_>,
        list: &AnnotationList,
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;

        let truncated_banner = list.truncated.then(|| {
            ui.card()
                .p(space.m)
                .bg(palette.status_caution_bg)
                .border_color(
                    palette
                        .status_caution
                        .opacity(ui.metrics.opacity.notice_border),
                )
                .flex()
                .items_start()
                .gap(space.s)
                .child(ui.icon(
                    IconName::TriangleAlert,
                    Density::Compact,
                    palette.status_caution,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .whitespace_normal()
                        .ramp(ui, Ramp::Caption)
                        .text_color(palette.text_primary)
                        .child(self.formatter.text_with(
                            Msg::TodayAnnotationsTruncated,
                            &[Arg::Count.with(&list.items.len().to_string())],
                        )),
                )
        });

        if list.items.is_empty() {
            return div()
                .flex()
                .flex_col()
                .gap(space.m)
                .children(truncated_banner)
                .child(
                    ui.card()
                        .p(space.l)
                        .flex()
                        .flex_col()
                        .gap(space.s)
                        .child(
                            div()
                                .ramp(ui, Ramp::Body)
                                .text_color(palette.text_secondary)
                                .child(self.formatter.text(Msg::TodayAnnotationsEmpty)),
                        )
                        .child(
                            div().child(
                                ui.button(
                                    "annotations-empty-new",
                                    Density::Compact,
                                    ButtonContent::IconLabel(
                                        IconName::Plus,
                                        self.formatter.text(Msg::TodayAnnotationsActionNew),
                                    ),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.open_create_annotation_default(cx);
                                    },
                                )),
                            ),
                        ),
                );
        }

        let catalog = self.category_store().read(cx).model().categories();
        div()
            .flex()
            .flex_col()
            .mx(-space.m)
            .children(truncated_banner)
            .children(
                list.items
                    .iter()
                    .enumerate()
                    .map(|(index, row)| self.render_annotation_row(ui, index, row, catalog, cx)),
            )
    }

    pub(super) fn render_annotation_row(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        row: &SavedAnnotationRow,
        catalog: Option<&crate::model::CategoryCatalog>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = ui.palette;
        let category = row.category.as_ref().map(|category| {
            match resolve_annotation_category(category, catalog) {
                AnnotationCategoryDisplay::Known {
                    name,
                    color,
                    archive_state,
                } => div()
                    .flex()
                    .gap(ui.metrics.space.xs)
                    .child(ui.category_chip(color, self.formatter.category_name(&name)))
                    .when(archive_state == CategoryArchiveState::Archived, |row| {
                        row.child(ui.chip(
                            ChipTone::Muted,
                            self.formatter.text(Msg::RulesCategoriesBadgeArchived),
                        ))
                    }),
                AnnotationCategoryDisplay::Missing => div().child(ui.chip(
                    ChipTone::Caution,
                    self.formatter.text(Msg::TodayAnnotationsCategoryMissing),
                )),
            }
        });
        let label = row.label.clone().or_else(|| {
            row.label_preset
                .map(|preset| self.formatter.text(Msg::from(preset)))
        });
        let uuid = row.uuid.clone();
        div()
            .id(("annotation-row", index))
            .flex()
            .flex_col()
            .min_w(px(0.))
            .px(ui.metrics.space.m)
            .py(ui.metrics.space.s)
            .gap(ui.metrics.space.xxs)
            .border_b(ui.metrics.layout.divider)
            .border_color(palette.stroke_divider)
            .cursor_pointer()
            .hover(ui.subtle_hover())
            .on_click(
                cx.listener(move |this, _, _, cx| this.open_edit_annotation(uuid.clone(), cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(ui.metrics.space.s)
                    .child(
                        div()
                            .ramp(ui, Ramp::BodyStrong)
                            .tabular_figures()
                            .child(self.format_annotation_range(row)),
                    )
                    .child(ui.chip(
                        ChipTone::Neutral,
                        self.formatter.text(annotation_kind_msg(row.kind)),
                    )),
            )
            .children(label.map(|label| div().truncate().ramp(ui, Ramp::Body).child(label)))
            .children(
                row.note
                    .as_deref()
                    .and_then(format_note_excerpt)
                    .map(|note| {
                        div()
                            .truncate()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_secondary)
                            .child(note)
                    }),
            )
            .children(category)
    }

    pub(super) fn format_annotation_range(&self, row: &SavedAnnotationRow) -> String {
        if let Some(ctx) = self.state.annotation_editor.day_context() {
            let start = ctx.format_endpoint_hm(row.range.start, EndpointRole::Start);
            let end = ctx.format_endpoint_hm(row.range.end, EndpointRole::End);
            return format!("{start} – {end}");
        }
        if matches!(self.state.day.source(), crate::model::DaySource::Live(_)) {
            return format!(
                "{} – {}",
                self.clock_utc(row.range.start),
                self.clock_utc(row.range.end)
            );
        }
        String::new()
    }

    pub(super) fn render_annotation_editor_header(
        &self,
        ui: &Widgets<'_>,
        draft: &AnnotationDraft,
        cx: &Context<Self>,
    ) -> Div {
        let busy = self.state.annotation_editor.mutating() == MutationActivity::Busy;
        let title_msg = match &draft.mode {
            AnnotationEditorMode::Create { .. } => Msg::TodayAnnotationsEditorCreateTitle,
            AnnotationEditorMode::Edit { .. } => Msg::TodayAnnotationsEditorEditTitle,
        };
        let back_button = if busy {
            ui.disabled_button(
                "annotation-editor-back",
                Density::Standard,
                ButtonContent::Icon(IconName::ChevronLeft),
            )
        } else {
            ui.button_in_state(
                "annotation-editor-back",
                Density::Standard,
                ButtonContent::Icon(IconName::ChevronLeft),
                ButtonStyle::Subtle,
                ControlState::Rest,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.annotation_editor.close_draft();
                cx.notify();
            }))
        };
        let close_button = if busy {
            ui.disabled_button(
                "annotation-editor-close",
                Density::Standard,
                ButtonContent::Icon(IconName::Close),
            )
        } else {
            ui.button_in_state(
                "annotation-editor-close",
                Density::Standard,
                ButtonContent::Icon(IconName::Close),
                ButtonStyle::Subtle,
                ControlState::Rest,
            )
            .on_click(cx.listener(|this, _, window, cx| this.close_side_panel(window, cx)))
        };

        ui.panel_head(
            crate::app::widgets::HeaderOptions {
                title: &self.formatter.text(title_msg),
                description: Some(&self.formatter.month_day(self.state.day.date())),
                meta: None,
            },
            Some(back_button.into_any_element()),
            None,
            None,
            close_button,
        )
    }

    /// Renders the H13 write-error notice banner when a direct quick-classify write (H15) fails
    /// outside the annotation editor form.
    pub(in crate::app::shell) fn render_quick_annotation_notice(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let notice = self.state.annotation_editor.quick_notice()?;
        Some(
            self.render_annotation_write_notice(ui, notice).child(
                ui.button(
                    "quick-annotation-notice-dismiss",
                    Density::Compact,
                    ButtonContent::Icon(IconName::Close),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.annotation_editor.clear_quick_notice();
                    cx.notify();
                })),
            ),
        )
    }

    pub(super) fn render_annotation_write_notice(
        &self,
        ui: &Widgets<'_>,
        notice: &AnnotationWriteNotice,
    ) -> Div {
        let space = &ui.metrics.space;
        let colors = ui.info_bar_colors(InfoBarStyle::Critical);
        let msg = match notice {
            AnnotationWriteNotice::BadRequest { .. } => Msg::TodayAnnotationsErrorBadRequest,
            AnnotationWriteNotice::InvalidRange { .. } => Msg::TodayAnnotationsErrorInvalidRange,
            AnnotationWriteNotice::Stale { .. } => Msg::TodayAnnotationsErrorStale,
            AnnotationWriteNotice::Busy { .. } => Msg::TodayAnnotationsErrorBusy,
            AnnotationWriteNotice::Generic { .. } => Msg::TodayAnnotationsErrorGeneric,
            AnnotationWriteNotice::CategoryUnavailable { .. } => {
                Msg::TodayAnnotationsErrorCategoryUnavailable
            }
            AnnotationWriteNotice::NotFound { .. } => Msg::TodayAnnotationsErrorNotFound,
        };
        ui.card()
            .p(space.m)
            .bg(colors.background)
            .border_color(colors.border)
            .text_color(colors.foreground)
            .flex()
            .items_start()
            .gap(space.s)
            .child(ui.icon(IconName::CircleX, Density::Compact, colors.icon))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(space.xxs)
                    .child(
                        div()
                            .whitespace_normal()
                            .ramp(ui, Ramp::Caption)
                            .child(self.formatter.text(msg)),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .font(ui.mono_font())
                            .text_color(colors.secondary)
                            .child(notice.code().to_string()),
                    ),
            )
    }
}

fn render_readonly_endpoint(ui: &Widgets<'_>, text: &str) -> AnyElement {
    let space = &ui.metrics.space;
    let palette = ui.palette;
    div()
        .w_full()
        .min_h(ui.metrics.density(Density::Standard).control_height)
        .px(space.s)
        .py(space.xs)
        .rounded(ui.metrics.radius.control)
        .bg(palette.fill_card_secondary)
        .border_1()
        .border_color(palette.stroke_control)
        .flex()
        .items_center()
        .ramp(ui, Ramp::Body)
        .text_color(palette.text_secondary)
        .child(text.to_owned())
        .into_any_element()
}

fn annotation_input_content(
    ui: &Widgets<'_>,
    input: Option<&gpui_kit::Entity<InputState>>,
    value: &str,
    busy: bool,
    mono: bool,
) -> AnyElement {
    match input {
        Some(state) => Input::new(state)
            .appearance(false)
            .bordered(false)
            .p_0()
            .h(ui.line_height(Ramp::Body))
            .ramp(ui, Ramp::Body)
            .disabled(busy)
            .when(mono, |input| input.font(ui.mono_font()))
            .into_any_element(),
        None => div()
            .flex_1()
            .ramp(ui, Ramp::Body)
            .when(mono, |input| input.font(ui.mono_font()))
            .child(value.to_owned())
            .into_any_element(),
    }
}

const fn annotation_kind_msg(kind: wire::annotations::AnnotationKind) -> Msg {
    match kind {
        wire::annotations::AnnotationKind::CategoryOverride => {
            Msg::TodayAnnotationsKindCategoryOverride
        }
        wire::annotations::AnnotationKind::OfflineActivity => {
            Msg::TodayAnnotationsKindOfflineActivity
        }
        wire::annotations::AnnotationKind::ActiveOverride => {
            Msg::TodayAnnotationsKindActiveOverride
        }
        wire::annotations::AnnotationKind::DismissedAway => Msg::TodayAnnotationsKindDismissedAway,
        wire::annotations::AnnotationKind::Note => Msg::TodayAnnotationsKindNote,
    }
}

fn generate_annotation_id() -> Option<wire::annotations::AnnotationId> {
    match quartz_protocol::Uuid::new_v4() {
        Ok(uuid) => Some(wire::annotations::AnnotationId(uuid)),
        Err(error) => {
            tracing::warn!(%error, "could not create identity");
            None
        }
    }
}
