//! Today saved-annotations side panel and general create/edit/delete annotation editor (M4-H13).
use crate::format::categories::CategoryFormat;
mod effects;
mod fields;
mod input_view;
use input_view::{annotation_input_content, render_readonly_endpoint};

use gpui_kit::{
    AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    assets::IconName,
    component::input::{InputEvent, InputState, Textarea, TextareaState},
    div,
    prelude::FluentBuilder as _,
    px,
};
use quartz_schema as wire;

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
    model::{
        AnnotationCategoryDisplay, AnnotationDraft, AnnotationEditorEffect, AnnotationEditorMode,
        AnnotationList, AnnotationWriteNotice, CategoryCatalog, DayTimeContext, DeleteConfirmState,
        EndpointBoundary, EndpointRole, FoldChoice, LoadState, MutationActivity, OutsideDayHint,
        PageVisibility, SavedAnnotationRow, ValidateAnnotationDraftError,
        ValidateAnnotationTimeError, annotation_editor::AnnotationsGeneration,
        categories::CategoryArchiveState, format_note_excerpt, resolve_annotation_category,
    },
    request::{LoadDataError, UtcRange},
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
struct AnnotationInputs {
    start: Option<Entity<InputState>>,
    end: Option<Entity<InputState>>,
    label: Option<Entity<InputState>>,
    note: Option<Entity<TextareaState>>,
}

/// Owns the saved-annotation model and the input entities synchronized with its draft.
#[derive(Debug)]
pub(super) struct AnnotationPanel {
    model: crate::model::AnnotationEditor,
    inputs: crate::app::shell::synced_input::SyncedInput<AnnotationInputs>,
}

/// Read-only page data used to render annotations beside the shared details panel.
pub(super) struct AnnotationView<'a> {
    pub(super) formatter: crate::format::Formatter,
    pub(super) day: &'a crate::model::Day,
    pub(super) categories: &'a Entity<crate::app::shell::pages::categories::CategoryStore>,
    pub(super) clock_utc: &'a dyn Fn(i64) -> String,
}

impl Default for AnnotationPanel {
    fn default() -> Self {
        Self {
            model: crate::model::AnnotationEditor::new(),
            inputs: Default::default(),
        }
    }
}

impl AnnotationPanel {
    pub(super) fn render_parts(
        &self,
        view: &AnnotationView<'_>,
        ui: &Widgets<'_>,
        cx: &Context<TodayScreen>,
    ) -> (Div, Div, Div) {
        match self.model.draft() {
            Some(draft) => (
                self.render_annotation_editor_header(view, ui, draft, cx),
                self.render_annotation_editor_body(view, ui, draft, cx),
                self.render_annotation_editor_footer(view, ui, draft, cx),
            ),
            None => (
                self.render_annotations_list_header(view, ui, cx),
                self.render_annotations_list_body(view, ui, cx),
                self.render_annotations_list_footer(view, ui, cx),
            ),
        }
    }

    pub(super) fn dismiss_draft(&mut self) -> bool {
        use crate::model::{AnnotationEditorMode, DeleteConfirmState};
        let Some(draft) = self.model.draft() else {
            return false;
        };
        if matches!(
            draft.mode,
            AnnotationEditorMode::Edit {
                delete_confirm: DeleteConfirmState::Confirming,
                ..
            }
        ) {
            self.model.cancel_delete();
        } else {
            self.model.close_draft();
        }
        true
    }

    pub(super) fn mark_inputs_dirty(&mut self) {
        self.inputs.mark_dirty();
    }
    pub(super) const fn day_context(&self) -> Option<&DayTimeContext> {
        self.model.day_context()
    }

    pub(super) fn list(&self) -> Option<&AnnotationList> {
        self.model.list()
    }

    pub(super) const fn draft(&self) -> Option<&AnnotationDraft> {
        self.model.draft()
    }

    pub(super) const fn mutating(&self) -> MutationActivity {
        self.model.mutating()
    }

    pub(super) fn set_day_context(
        &mut self,
        context: Option<DayTimeContext>,
        visibility: PageVisibility,
    ) -> AnnotationEditorEffect {
        self.model.set_day_context(context, visibility)
    }

    pub(super) fn refresh(&mut self) -> AnnotationEditorEffect {
        self.model.refresh()
    }

    pub(super) fn on_day_changed(
        &mut self,
        date: wire::topic::LocalDate,
        visibility: PageVisibility,
    ) -> AnnotationEditorEffect {
        self.model.on_day_changed(date, visibility)
    }

    pub(super) fn apply_loaded(
        &mut self,
        generation: AnnotationsGeneration,
        date: wire::topic::LocalDate,
        result: Result<wire::annotations::QueryAnnotationsResponse, LoadDataError>,
    ) {
        self.model.apply_loaded(generation, date, result)
    }

    pub(super) fn open_create(&mut self, range: UtcRange, category: Option<wire::Uuid>) {
        self.model.open_create(range, category);
        self.mark_inputs_dirty();
    }

    pub(super) fn quick_classify(
        &mut self,
        range: UtcRange,
        category: wire::Uuid,
        catalog: Option<&CategoryCatalog>,
        generate_id: fn() -> Option<wire::annotations::AnnotationId>,
    ) -> AnnotationEditorEffect {
        self.model
            .quick_classify(range, category, catalog, generate_id)
    }

    pub(super) fn open_create_default(&mut self) {
        self.model.open_create_default();
        self.mark_inputs_dirty();
    }

    pub(super) fn open_edit(
        &mut self,
        uuid: &wire::annotations::AnnotationId,
        catalog: Option<&CategoryCatalog>,
    ) {
        self.model.open_edit(uuid, catalog);
        self.mark_inputs_dirty();
    }

    pub(super) fn close_draft(&mut self) {
        self.model.close_draft()
    }

    pub(super) fn set_kind(&mut self, next_kind: wire::annotations::AnnotationKind) {
        self.model.set_kind(next_kind)
    }

    pub(super) fn set_end_input(&mut self, value: String) {
        self.model.set_end_input(value)
    }

    pub(super) fn set_label_input(&mut self, value: String) {
        self.model.set_label_input(value)
    }

    pub(super) fn submit(
        &mut self,
        generate_id: fn() -> Option<wire::annotations::AnnotationId>,
    ) -> AnnotationEditorEffect {
        self.model.submit(generate_id)
    }

    pub(super) fn confirm_delete(&mut self) -> AnnotationEditorEffect {
        self.model.confirm_delete()
    }

    pub(super) fn apply_write_finished(
        &mut self,
        date: wire::topic::LocalDate,
        result: Result<(), LoadDataError>,
        visibility: PageVisibility,
    ) -> AnnotationEditorEffect {
        self.model.apply_write_finished(date, result, visibility)
    }

    pub(super) fn load_if_needed(&mut self) -> AnnotationEditorEffect {
        self.model.load_if_needed()
    }

    pub(in crate::app::shell) fn sync_annotation_inputs_if_needed(
        &mut self,
        shell_formatter: crate::format::Formatter,
        window: &mut Window,
        cx: &mut Context<TodayScreen>,
    ) {
        if !self.inputs.take_dirty() {
            return;
        }
        let Some(draft) = self.model.draft() else {
            return;
        };
        let start = draft.start_input.clone();
        let end = draft.end_input.clone();
        let label = draft.label_input.clone();
        let note = draft.note_input.clone();

        let time_placeholder = shell_formatter.text(Msg::TodayAnnotationsEditorTimePlaceholder);
        let label_placeholder = shell_formatter.text(Msg::TodayAnnotationsEditorLabelPlaceholder);
        let note_placeholder = shell_formatter.text(Msg::TodayAnnotationsEditorNotePlaceholder);

        self.sync_annotation_start_input(&start, time_placeholder.clone(), window, cx);
        self.sync_annotation_end_input(&end, time_placeholder, window, cx);
        self.sync_annotation_label_input(&label, label_placeholder, window, cx);
        self.sync_annotation_note_input(&note, note_placeholder, window, cx);
    }

    fn sync_annotation_start_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<TodayScreen>,
    ) {
        if let Some(input) = self.inputs.state.start.clone() {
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
                this.state.panels.annotations.model.set_start_input(value);
                cx.notify();
            }
        })
        .detach();
        self.inputs.state.start = Some(input);
    }

    fn sync_annotation_end_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<TodayScreen>,
    ) {
        if let Some(input) = self.inputs.state.end.clone() {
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
                this.state.panels.annotations.set_end_input(value);
                cx.notify();
            }
        })
        .detach();
        self.inputs.state.end = Some(input);
    }

    fn sync_annotation_label_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<TodayScreen>,
    ) {
        if let Some(input) = self.inputs.state.label.clone() {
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
                this.state.panels.annotations.set_label_input(value);
                cx.notify();
            }
        })
        .detach();
        self.inputs.state.label = Some(input);
    }

    fn sync_annotation_note_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<TodayScreen>,
    ) {
        if let Some(editor) = self.inputs.state.note.clone() {
            editor.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx);
                if state.value() != initial {
                    state.set_value(initial.to_owned(), window, cx);
                }
            });
            return;
        }
        let editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 10)
                .placeholder(placeholder)
        });
        editor.update(cx, |state, cx| {
            state.set_value(initial.to_owned(), window, cx);
        });
        cx.subscribe(&editor, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value().to_string();
                this.state.panels.annotations.model.set_note_input(value);
                cx.notify();
            }
        })
        .detach();
        self.inputs.state.note = Some(editor);
    }

    fn render_annotations_list_header(
        &self,
        view: &AnnotationView<'_>,
        ui: &Widgets<'_>,
        cx: &Context<TodayScreen>,
    ) -> Div {
        let shell_formatter = view.formatter;

        let count = self.model.list().map_or(0, |list| list.items.len());
        let subtitle = shell_formatter.text_with(
            Msg::TodayAnnotationsSubtitle,
            &[
                Arg::Value.with(&shell_formatter.month_day(view.day.date())),
                Arg::Count.with(&count.to_string()),
            ],
        );
        ui.panel_head(
            crate::app::widgets::HeaderOptions {
                title: &shell_formatter.text(Msg::TodayAnnotationsTitle),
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
                shell_formatter.text(Msg::SelfregClose),
                ControlState::Rest,
            )
            .on_click(cx.listener(|this, _, window, cx| this.close_side_panel(window, cx))),
        )
    }

    fn render_annotations_list_footer(
        &self,
        view: &AnnotationView<'_>,
        ui: &Widgets<'_>,
        cx: &Context<TodayScreen>,
    ) -> Div {
        let shell_formatter = view.formatter;

        let label = ButtonContent::IconLabel(
            IconName::Plus,
            shell_formatter.text(Msg::TodayAnnotationsActionNew),
        );
        let button = if self.model.day_context().is_some() {
            ui.accent_button("annotations-new", Density::Standard, label)
                .on_click(cx.listener(|this, _, _, cx| this.open_create_annotation_default(cx)))
        } else {
            ui.disabled_button("annotations-new", Density::Standard, label)
        };
        div().flex().justify_end().child(button)
    }

    fn render_annotations_list_body(
        &self,
        view: &AnnotationView<'_>,
        ui: &Widgets<'_>,
        cx: &Context<TodayScreen>,
    ) -> Div {
        let shell_formatter = view.formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;

        match self.model.list_state() {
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
                        .child(shell_formatter.text(Msg::TodayAnnotationsStaleMessage)),
                )
                .child(
                    div().child(
                        ui.button(
                            "annotations-retry-stale",
                            Density::Compact,
                            ButtonContent::Label(shell_formatter.text(Msg::RetryDay)),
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
                        .child(shell_formatter.text(Msg::TodayAnnotationsLoadFailedTitle)),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(palette.text_secondary)
                        .child(shell_formatter.text(if error.is_busy() {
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
                            ButtonContent::Label(shell_formatter.text(Msg::RetryDay)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.retry_annotations_load(cx))),
                    ),
                ),
            Some(LoadState::Ready(list)) => self.render_annotations_ready_list(view, ui, list, cx),
        }
    }

    fn render_annotations_ready_list(
        &self,
        view: &AnnotationView<'_>,
        ui: &Widgets<'_>,
        list: &AnnotationList,
        cx: &Context<TodayScreen>,
    ) -> Div {
        let shell_formatter = view.formatter;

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
                        .child(shell_formatter.text_with(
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
                                .child(shell_formatter.text(Msg::TodayAnnotationsEmpty)),
                        )
                        .child(
                            div().child(
                                ui.button(
                                    "annotations-empty-new",
                                    Density::Compact,
                                    ButtonContent::IconLabel(
                                        IconName::Plus,
                                        shell_formatter.text(Msg::TodayAnnotationsActionNew),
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

        let catalog = view.categories.read(cx).model().categories();
        div()
            .flex()
            .flex_col()
            .mx(-space.m)
            .children(truncated_banner)
            .children(
                list.items.iter().enumerate().map(|(index, row)| {
                    self.render_annotation_row(view, ui, index, row, catalog, cx)
                }),
            )
    }

    fn render_annotation_row(
        &self,
        view: &AnnotationView<'_>,
        ui: &Widgets<'_>,
        index: usize,
        row: &SavedAnnotationRow,
        catalog: Option<&crate::model::CategoryCatalog>,
        cx: &Context<TodayScreen>,
    ) -> Stateful<Div> {
        let shell_formatter = view.formatter;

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
                    .child(ui.category_chip(color, shell_formatter.category_name(&name)))
                    .when(archive_state == CategoryArchiveState::Archived, |row| {
                        row.child(ui.chip(
                            ChipTone::Muted,
                            shell_formatter.text(Msg::RulesCategoriesBadgeArchived),
                        ))
                    }),
                AnnotationCategoryDisplay::Missing => div().child(ui.chip(
                    ChipTone::Caution,
                    shell_formatter.text(Msg::TodayAnnotationsCategoryMissing),
                )),
            }
        });
        let label = row.label.clone().or_else(|| {
            row.label_preset
                .map(|preset| shell_formatter.text(Msg::from(preset)))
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
                            .child(self.format_annotation_range(view, row, cx)),
                    )
                    .child(ui.chip(
                        ChipTone::Neutral,
                        shell_formatter.text(annotation_kind_msg(row.kind)),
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

    fn format_annotation_range(
        &self,
        view: &AnnotationView<'_>,
        row: &SavedAnnotationRow,
        _cx: &gpui_kit::App,
    ) -> String {
        if let Some(ctx) = self.model.day_context() {
            let start = ctx.format_endpoint_hm(row.range.start, EndpointRole::Start);
            let end = ctx.format_endpoint_hm(row.range.end, EndpointRole::End);
            return format!("{start} – {end}");
        }
        if matches!(view.day.source(), crate::model::DaySource::Live(_)) {
            return format!(
                "{} – {}",
                (view.clock_utc)(row.range.start),
                (view.clock_utc)(row.range.end)
            );
        }
        String::new()
    }

    fn render_annotation_editor_header(
        &self,
        view: &AnnotationView<'_>,
        ui: &Widgets<'_>,
        draft: &AnnotationDraft,
        cx: &Context<TodayScreen>,
    ) -> Div {
        let shell_formatter = view.formatter;

        let busy = self.model.mutating() == MutationActivity::Busy;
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
                this.state.panels.annotations.model.close_draft();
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
                title: &shell_formatter.text(title_msg),
                description: Some(&shell_formatter.month_day(view.day.date())),
                meta: None,
            },
            Some(back_button.into_any_element()),
            None,
            None,
            close_button,
        )
    }

    pub(in crate::app::shell) fn render_quick_annotation_notice(
        &self,
        view: &AnnotationView<'_>,
        ui: &Widgets<'_>,
        cx: &Context<TodayScreen>,
    ) -> Option<Div> {
        let notice = self.model.quick_notice()?;
        Some(
            self.render_annotation_write_notice(view, ui, notice, cx)
                .child(
                    ui.button(
                        "quick-annotation-notice-dismiss",
                        Density::Compact,
                        ButtonContent::Icon(IconName::Close),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.panels.annotations.model.clear_quick_notice();
                        cx.notify();
                    })),
                ),
        )
    }

    fn render_annotation_write_notice(
        &self,
        view: &AnnotationView<'_>,
        ui: &Widgets<'_>,
        notice: &AnnotationWriteNotice,
        _cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = view.formatter;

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
                            .child(shell_formatter.text(msg)),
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

pub(super) fn generate_annotation_id() -> Option<wire::annotations::AnnotationId> {
    match quartz_schema::Uuid::new_v4() {
        Ok(uuid) => Some(wire::annotations::AnnotationId(uuid)),
        Err(error) => {
            tracing::warn!(%error, "could not create identity");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_a_draft_requests_input_synchronization() {
        let mut panel = AnnotationPanel::default();
        assert!(!panel.inputs.take_dirty());
        panel.open_create(
            UtcRange {
                start: 0,
                end: 60_000,
            },
            None,
        );
        assert!(panel.inputs.take_dirty());
        assert!(panel.draft().is_some());
        panel.open_create_default();
        assert!(panel.inputs.take_dirty());
    }

    #[test]
    fn dismissing_a_draft_is_repeatable() {
        let mut panel = AnnotationPanel::default();
        assert!(!panel.dismiss_draft());
        panel.open_create(
            UtcRange {
                start: 0,
                end: 60_000,
            },
            None,
        );
        assert!(panel.dismiss_draft());
        assert!(panel.draft().is_none());
        assert!(!panel.dismiss_draft());
    }
}
