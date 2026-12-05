//! Today saved-annotations list and general annotation editor state machine (M4-H13).
//!
//! Kept free of GPUI dependencies so time validation, DST conversions, Unicode scalar limits,
//! idempotent create retries, inline delete confirmation, and late-response dropping are unit
//! tested on every platform.

use std::fmt;

use quartz_protocol::ErrorKind;
use quartz_schema as wire;

use crate::{
    model::{
        PageVisibility,
        categories::{CategoryArchiveState, CategoryCatalog, CategoryOrigin},
        rules::{LoadState, MutationActivity},
    },
    request::{LoadDataError, LoadDataErrorCode, LocalFailureCode, UtcRange},
};

/// Maximum Unicode scalar values shown for a note excerpt in the annotations list.
pub(crate) const ANNOTATION_NOTE_EXCERPT_SCALARS: usize = 120;

mod display;
mod draft;
mod local_time;

pub(crate) use display::*;
pub(crate) use draft::*;
pub(crate) use local_time::*;

crate::model::generation::define_generation! {
    /// Monotonic generation counter for dropping late `query.annotations` responses.
    pub(crate) struct AnnotationsGeneration;
}
/// Active tab of the Today right-hand side panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TodayPanelTab {
    #[default]
    Details,
    Annotations,
}

/// Side-effect returned by [`AnnotationEditor`] state transitions for `AppShell` to execute.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum AnnotationEditorEffect {
    None,
    Query {
        date: wire::topic::LocalDate,
        range: UtcRange,
        generation: AnnotationsGeneration,
    },
    Create {
        request: wire::annotations::AnnotationsCreateRequest,
        date: wire::topic::LocalDate,
    },
    Update {
        request: wire::annotations::AnnotationsUpdateRequest,
        date: wire::topic::LocalDate,
    },
    Delete {
        request: wire::annotations::AnnotationsDeleteRequest,
        date: wire::topic::LocalDate,
    },
}

impl fmt::Debug for AnnotationEditorEffect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => formatter.write_str("None"),
            Self::Query {
                date,
                range,
                generation,
            } => formatter
                .debug_struct("Query")
                .field("date", date)
                .field("range", range)
                .field("generation", generation)
                .finish(),
            Self::Create { request, date } => formatter
                .debug_struct("Create")
                .field("date", date)
                .field("count", &request.entities.len())
                .finish(),
            Self::Update { request, date } => formatter
                .debug_struct("Update")
                .field("date", date)
                .field("count", &request.entities.len())
                .finish(),
            Self::Delete { request, date } => formatter
                .debug_struct("Delete")
                .field("date", date)
                .field("count", &request.uuids.len())
                .finish(),
        }
    }
}

/// Retains the client-generated annotation UUID for one quick-classify attempt so retries for the
/// same segment range and category remain idempotent.
#[derive(Debug, Clone, PartialEq, Eq)]
struct QuickClassifySession {
    range: UtcRange,
    category: wire::Uuid,
    id: wire::annotations::AnnotationId,
}

/// View model for the Today saved-annotations list and create/edit/delete editor.
#[derive(Debug)]
pub(crate) struct AnnotationEditor {
    day_context: Option<DayTimeContext>,
    generation: AnnotationsGeneration,
    list_state: Option<LoadState<AnnotationList>>,
    draft: Option<AnnotationDraft>,
    mutating: MutationActivity,
    quick_notice: Option<AnnotationWriteNotice>,
    quick_session: Option<QuickClassifySession>,
}

impl AnnotationEditor {
    /// Creates an initially closed annotations model with no day loaded.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            day_context: None,
            generation: AnnotationsGeneration::default(),
            list_state: None,
            draft: None,
            mutating: MutationActivity::Idle,
            quick_notice: None,
            quick_session: None,
        }
    }

    /// Current logical-day time context, when a live day is loaded.
    #[must_use]
    pub(crate) const fn day_context(&self) -> Option<&DayTimeContext> {
        self.day_context.as_ref()
    }

    /// Current annotations list load state.
    #[must_use]
    pub(crate) const fn list_state(&self) -> Option<&LoadState<AnnotationList>> {
        self.list_state.as_ref()
    }

    /// Loaded annotations list when ready.
    #[must_use]
    pub(crate) fn list(&self) -> Option<&AnnotationList> {
        match &self.list_state {
            Some(LoadState::Ready(list)) => Some(list),
            _ => None,
        }
    }

    /// Active create/edit form draft, if open.
    #[must_use]
    pub(crate) const fn draft(&self) -> Option<&AnnotationDraft> {
        self.draft.as_ref()
    }

    /// Whether a create, update, or delete request is currently in flight.
    #[must_use]
    pub(crate) const fn mutating(&self) -> MutationActivity {
        self.mutating
    }

    /// Write failure notice from a direct quick-classify action (H15) when no editor draft is open.
    #[must_use]
    pub(crate) fn quick_notice(&self) -> Option<&AnnotationWriteNotice> {
        self.quick_notice.as_ref()
    }

    /// Dismisses the current quick-classify write failure notice.
    pub(crate) fn clear_quick_notice(&mut self) {
        self.quick_notice = None;
    }

    /// Updates the shown logical day context (on day load or date switch). Changing dates
    /// invalidates in-flight annotation queries and closes any open draft for the old day.
    #[must_use]
    pub(crate) fn set_day_context(
        &mut self,
        context: Option<DayTimeContext>,
        visibility: PageVisibility,
    ) -> AnnotationEditorEffect {
        let Some(next) = context else {
            self.generation = self.generation.next();
            self.day_context = None;
            self.list_state = None;
            self.draft = None;
            self.mutating = MutationActivity::Idle;
            self.quick_notice = None;
            self.quick_session = None;
            return AnnotationEditorEffect::None;
        };
        let date_changed = self
            .day_context
            .as_ref()
            .is_none_or(|current| current.date != next.date);
        let bounds_changed = self
            .day_context
            .as_ref()
            .is_none_or(|current| current.bounds != next.bounds);
        self.day_context = Some(next);
        if date_changed {
            self.generation = self.generation.next();
            self.draft = None;
            self.mutating = MutationActivity::Idle;
            self.list_state = None;
            self.quick_notice = None;
            self.quick_session = None;
        }
        if visibility == PageVisibility::Visible
            && (date_changed
                || bounds_changed
                || matches!(
                    self.list_state,
                    None | Some(LoadState::Stale | LoadState::Failed(_))
                ))
        {
            return self.query_current_day();
        }
        AnnotationEditorEffect::None
    }

    /// Forces a fresh `query.annotations` load for the currently shown logical day.
    #[must_use]
    pub(crate) fn refresh(&mut self) -> AnnotationEditorEffect {
        self.query_current_day()
    }

    /// Handles a `day` topic notification from the core link. Refreshes when `date` matches the
    /// shown day and annotations are visible; otherwise marks the cached list stale.
    #[must_use]
    pub(crate) fn on_day_changed(
        &mut self,
        date: wire::topic::LocalDate,
        visibility: PageVisibility,
    ) -> AnnotationEditorEffect {
        let Some(ctx) = &self.day_context else {
            return AnnotationEditorEffect::None;
        };
        if ctx.date != date {
            return AnnotationEditorEffect::None;
        }
        if visibility == PageVisibility::Visible {
            self.query_current_day()
        } else {
            if self.list_state.is_some() {
                self.list_state = Some(LoadState::Stale);
            }
            AnnotationEditorEffect::None
        }
    }

    /// Applies the response of a `query.annotations` call, ignoring late responses for older
    /// generations or earlier days.
    pub(crate) fn apply_loaded(
        &mut self,
        generation: AnnotationsGeneration,
        date: wire::topic::LocalDate,
        result: Result<wire::annotations::QueryAnnotationsResponse, LoadDataError>,
    ) {
        if !self.generation.accepts(generation) {
            return;
        }
        if self.day_context.as_ref().is_none_or(|ctx| ctx.date != date) {
            return;
        }
        self.list_state = Some(match result {
            Ok(response) => {
                let mut items: Vec<SavedAnnotationRow> = response
                    .entities
                    .into_iter()
                    .map(SavedAnnotationRow::from)
                    .collect();
                items.sort_by(|left, right| {
                    left.range
                        .start
                        .cmp(&right.range.start)
                        .then_with(|| left.range.end.cmp(&right.range.end))
                        .then_with(|| left.uuid.cmp(&right.uuid))
                });
                LoadState::Ready(AnnotationList {
                    date,
                    items,
                    truncated: response.truncated,
                })
            }
            Err(LoadDataError::Stale) => LoadState::Stale,
            Err(error) => LoadState::Failed(error),
        });
    }

    /// Opens the annotation editor in create mode for `range` and an optional preselected typed
    /// category UUID.
    ///
    /// Exposed at the model level so timeline selection (H14) and quick classification (H15) can
    /// seed the editor directly.
    pub(crate) fn open_create(&mut self, range: UtcRange, category: Option<wire::Uuid>) {
        if self.mutating == MutationActivity::Busy {
            return;
        }
        self.quick_notice = None;
        let kind = if category.is_some() {
            wire::annotations::AnnotationKind::CategoryOverride
        } else {
            wire::annotations::AnnotationKind::Note
        };
        let (start_input, end_input, start_fold, end_fold) = match &self.day_context {
            Some(ctx) => (
                ctx.format_endpoint_hm(range.start, EndpointRole::Start),
                ctx.format_endpoint_hm(range.end, EndpointRole::End),
                ctx.detect_fold_choice(range.start),
                ctx.detect_fold_choice(range.end),
            ),
            None => (
                format_utc_hm(range.start),
                format_utc_hm(range.end),
                FoldChoice::Earlier,
                FoldChoice::Earlier,
            ),
        };
        self.draft = Some(AnnotationDraft {
            mode: AnnotationEditorMode::Create {
                session_id: None,
                kind,
            },
            start_boundary: EndpointBoundary::InDay,
            end_boundary: EndpointBoundary::InDay,
            start_input,
            end_input,
            start_fold,
            end_fold,
            category,
            label_input: String::new(),
            note_input: String::new(),
            validation_error: None,
            mutation_error: None,
        });
    }

    /// Directly creates a [`wire::annotations::AnnotationKind::CategoryOverride`] annotation for an exact UTC
    /// `range` and active `category` from the loaded [`CategoryCatalog`] (H15).
    ///
    /// Reuses the same client-generated [`wire::annotations::AnnotationId`] if the exact `(range, category)`
    /// attempt is retried after a failure. Never silently drops a missing or archived category.
    #[must_use]
    pub(crate) fn quick_classify(
        &mut self,
        range: UtcRange,
        category: wire::Uuid,
        catalog: Option<&CategoryCatalog>,
        generate_id: impl FnOnce() -> Option<wire::annotations::AnnotationId>,
    ) -> AnnotationEditorEffect {
        if self.mutating == MutationActivity::Busy {
            return AnnotationEditorEffect::None;
        }
        let Some(ctx) = self.day_context.clone() else {
            self.quick_notice = Some(AnnotationWriteNotice::BadRequest {
                code: LoadDataErrorCode::Local(LocalFailureCode::InvalidResponse),
            });
            return AnnotationEditorEffect::None;
        };
        if range.end <= range.start || range.start < ctx.bounds.start || range.end > ctx.bounds.end
        {
            self.quick_notice = Some(AnnotationWriteNotice::InvalidRange {
                code: LoadDataErrorCode::Protocol(ErrorKind::InvalidRange),
            });
            return AnnotationEditorEffect::None;
        }
        let is_active = catalog
            .and_then(|items| items.find(&category))
            .is_some_and(|item| item.archive_state == CategoryArchiveState::Active);
        if !is_active {
            self.quick_notice = Some(AnnotationWriteNotice::CategoryUnavailable {
                code: LoadDataErrorCode::Local(LocalFailureCode::InvalidResponse),
            });
            return AnnotationEditorEffect::None;
        }
        let uuid = match &self.quick_session {
            Some(session) if session.range == range && session.category == category => {
                session.id.clone()
            }
            _ => match generate_id() {
                Some(generated) => {
                    self.quick_session = Some(QuickClassifySession {
                        range,
                        category: category.clone(),
                        id: generated.clone(),
                    });
                    generated
                }
                None => {
                    self.quick_notice = Some(AnnotationWriteNotice::Generic {
                        code: LoadDataErrorCode::Local(LocalFailureCode::InvalidResponse),
                    });
                    return AnnotationEditorEffect::None;
                }
            },
        };
        self.quick_notice = None;
        self.mutating = MutationActivity::Busy;
        AnnotationEditorEffect::Create {
            request: wire::annotations::AnnotationsCreateRequest {
                entities: vec![wire::annotations::CreateAnnotation {
                    uuid,
                    kind: wire::annotations::AnnotationKind::CategoryOverride,
                    values: wire::annotations::AnnotationValues {
                        start_utc_ms: range.start,
                        end_utc_ms: range.end,
                        category: Some(wire::annotations::AnnotationCategory::Uuid {
                            uuid: category,
                        }),
                        label_preset: None,
                        label: None,
                        note: None,
                    },
                }],
            },
            date: ctx.date,
        }
    }

    /// Opens create mode with a default range inside the shown logical day (used by the list's
    /// "New annotation" button).
    #[cfg(windows)]
    pub(crate) fn open_create_default(&mut self) {
        let Some(ctx) = &self.day_context else {
            return;
        };
        let range = ctx.default_create_range();
        self.open_create(range, None);
    }

    /// Opens the annotation editor in edit mode for an existing saved annotation from the list.
    pub(crate) fn open_edit(
        &mut self,
        uuid: &wire::annotations::AnnotationId,
        catalog: Option<&CategoryCatalog>,
    ) {
        if self.mutating == MutationActivity::Busy {
            return;
        }
        let Some(row) = self
            .list()
            .and_then(|list| list.items.iter().find(|item| &item.uuid == uuid))
            .cloned()
        else {
            return;
        };
        let (start_boundary, end_boundary, start_input, end_input, start_fold, end_fold) =
            match &self.day_context {
                Some(ctx) => (
                    ctx.classify_endpoint(row.range.start, EndpointRole::Start),
                    ctx.classify_endpoint(row.range.end, EndpointRole::End),
                    ctx.format_endpoint_hm(row.range.start, EndpointRole::Start),
                    ctx.format_endpoint_hm(row.range.end, EndpointRole::End),
                    ctx.detect_fold_choice(row.range.start),
                    ctx.detect_fold_choice(row.range.end),
                ),
                None => (
                    EndpointBoundary::InDay,
                    EndpointBoundary::InDay,
                    format_utc_hm(row.range.start),
                    format_utc_hm(row.range.end),
                    FoldChoice::Earlier,
                    FoldChoice::Earlier,
                ),
            };
        let category = row.category.as_ref().and_then(|cat| match cat {
            wire::annotations::AnnotationCategory::Uuid { uuid } => Some(uuid.clone()),
            wire::annotations::AnnotationCategory::Builtin { key } => {
                let builtin = *key;
                catalog.and_then(|items| {
                    items
                        .items()
                        .iter()
                        .find(|item| item.origin == CategoryOrigin::Builtin(builtin))
                        .map(|item| item.uuid.clone())
                })
            }
        });
        self.draft = Some(AnnotationDraft {
            mode: AnnotationEditorMode::Edit {
                uuid: row.uuid,
                kind: row.kind,
                range: row.range,
                label_preset: row.label_preset,
                delete_confirm: DeleteConfirmState::Idle,
            },
            start_boundary,
            end_boundary,
            start_input,
            end_input,
            start_fold,
            end_fold,
            category,
            label_input: row.label.unwrap_or_default(),
            note_input: row.note.unwrap_or_default(),
            validation_error: None,
            mutation_error: None,
        });
    }

    /// Closes the active create/edit draft and returns to the annotations list.
    pub(crate) fn close_draft(&mut self) {
        if self.mutating == MutationActivity::Busy {
            return;
        }
        self.draft = None;
    }

    /// Changes the annotation kind while in create mode (kind is fixed after creation).
    pub(crate) fn set_kind(&mut self, next_kind: wire::annotations::AnnotationKind) {
        if self.mutating == MutationActivity::Busy {
            return;
        }
        if let Some(draft) = &mut self.draft {
            draft.set_kind(next_kind);
        }
    }

    /// Updates the start time `HH:MM` input string when the start endpoint is editable in-day.
    pub(crate) fn set_start_input(&mut self, value: String) {
        if let Some(draft) = &mut self.draft {
            draft.set_start_input(value);
        }
    }

    /// Updates the end time `HH:MM` input string when the end endpoint is editable in-day.
    pub(crate) fn set_end_input(&mut self, value: String) {
        if let Some(draft) = &mut self.draft {
            draft.set_end_input(value);
        }
    }

    /// Selects the DST fold disambiguation choice for the start or end endpoint.
    pub(crate) fn set_fold_choice(&mut self, role: EndpointRole, choice: FoldChoice) {
        if let Some(draft) = &mut self.draft {
            draft.set_fold_choice(role, choice);
        }
    }

    /// Selects an active category UUID or clears the category (`None`).
    pub(crate) fn set_category(&mut self, category: Option<wire::Uuid>) {
        if let Some(draft) = &mut self.draft {
            draft.set_category(category);
        }
    }

    /// Updates the label input string.
    pub(crate) fn set_label_input(&mut self, value: String) {
        if let Some(draft) = &mut self.draft {
            draft.set_label_input(value);
        }
    }

    /// Updates the multi-line note input string.
    pub(crate) fn set_note_input(&mut self, value: String) {
        if let Some(draft) = &mut self.draft {
            draft.set_note_input(value);
        }
    }

    /// Validates the active draft and produces an `annotations.create` or `annotations.update`
    /// effect. In create mode, `generate_id` is invoked at most once per editor session so retries
    /// reuse the same [`wire::annotations::AnnotationId`].
    #[must_use]
    pub(crate) fn submit(
        &mut self,
        generate_id: impl FnOnce() -> Option<wire::annotations::AnnotationId>,
    ) -> AnnotationEditorEffect {
        if self.mutating == MutationActivity::Busy {
            return AnnotationEditorEffect::None;
        }
        let Some(ctx) = self.day_context.clone() else {
            if let Some(draft) = &mut self.draft {
                draft.validation_error = Some(ValidateAnnotationDraftError::MissingDayContext);
            }
            return AnnotationEditorEffect::None;
        };
        let Some(draft) = &mut self.draft else {
            return AnnotationEditorEffect::None;
        };
        let effect = draft.submit(&ctx, generate_id);
        if matches!(
            effect,
            AnnotationEditorEffect::Create { .. } | AnnotationEditorEffect::Update { .. }
        ) {
            self.mutating = MutationActivity::Busy;
        }
        effect
    }

    /// Arms inline delete confirmation while editing an existing annotation. Does not delete.
    pub(crate) fn request_delete(&mut self) {
        if self.mutating == MutationActivity::Busy {
            return;
        }
        if let Some(draft) = &mut self.draft
            && let AnnotationEditorMode::Edit { delete_confirm, .. } = &mut draft.mode
        {
            *delete_confirm = DeleteConfirmState::Confirming;
        }
    }

    /// Cancels inline delete confirmation without closing the editor.
    pub(crate) fn cancel_delete(&mut self) {
        if let Some(draft) = &mut self.draft
            && let AnnotationEditorMode::Edit { delete_confirm, .. } = &mut draft.mode
        {
            *delete_confirm = DeleteConfirmState::Idle;
        }
    }

    /// Emits `annotations.delete` only when inline confirmation is armed in edit mode.
    #[must_use]
    pub(crate) fn confirm_delete(&mut self) -> AnnotationEditorEffect {
        if self.mutating == MutationActivity::Busy {
            return AnnotationEditorEffect::None;
        }
        let Some(date) = self.day_context.as_ref().map(|ctx| ctx.date) else {
            return AnnotationEditorEffect::None;
        };
        let Some(draft) = &mut self.draft else {
            return AnnotationEditorEffect::None;
        };
        let AnnotationEditorMode::Edit {
            uuid,
            delete_confirm,
            ..
        } = &draft.mode
        else {
            return AnnotationEditorEffect::None;
        };
        if *delete_confirm != DeleteConfirmState::Confirming {
            return AnnotationEditorEffect::None;
        }
        let uuid = uuid.clone();
        draft.mutation_error = None;
        self.mutating = MutationActivity::Busy;
        AnnotationEditorEffect::Delete {
            request: wire::annotations::AnnotationsDeleteRequest { uuids: vec![uuid] },
            date,
        }
    }

    /// Finishes an in-flight create, update, or delete write. On success, closes the draft and
    /// refreshes the shown day's annotations; on error, preserves inputs and session ID for retry.
    #[must_use]
    pub(crate) fn apply_write_finished(
        &mut self,
        date: wire::topic::LocalDate,
        result: Result<(), LoadDataError>,
        visibility: PageVisibility,
    ) -> AnnotationEditorEffect {
        self.mutating = MutationActivity::Idle;
        match result {
            Ok(()) => {
                self.draft = None;
                self.quick_notice = None;
                self.quick_session = None;
                self.refresh_after_write(date, visibility)
            }
            Err(error) => {
                let notice = AnnotationWriteNotice::from_error(&error);
                if matches!(notice, AnnotationWriteNotice::NotFound { .. }) {
                    self.draft = None;
                    self.quick_notice = Some(notice);
                    return self.refresh_after_write(date, visibility);
                }
                if let Some(draft) = &mut self.draft {
                    if let AnnotationEditorMode::Edit { delete_confirm, .. } = &mut draft.mode {
                        *delete_confirm = DeleteConfirmState::Idle;
                    }
                    draft.mutation_error = Some(notice);
                } else {
                    self.quick_notice = Some(notice);
                }
                AnnotationEditorEffect::None
            }
        }
    }

    fn refresh_after_write(
        &mut self,
        date: wire::topic::LocalDate,
        visibility: PageVisibility,
    ) -> AnnotationEditorEffect {
        if self
            .day_context
            .as_ref()
            .is_some_and(|ctx| ctx.date == date)
        {
            if visibility == PageVisibility::Visible {
                self.query_current_day()
            } else {
                if self.list_state.is_some() {
                    self.list_state = Some(LoadState::Stale);
                }
                AnnotationEditorEffect::None
            }
        } else {
            AnnotationEditorEffect::None
        }
    }

    pub(crate) fn load_if_needed(&mut self) -> AnnotationEditorEffect {
        let needs_load = match (&self.day_context, &self.list_state) {
            (None, _) => false,
            (Some(_), None | Some(LoadState::Stale | LoadState::Failed(_))) => true,
            (Some(ctx), Some(LoadState::Ready(list))) => list.date != ctx.date,
            (Some(_), Some(LoadState::Loading)) => false,
        };
        if needs_load {
            self.query_current_day()
        } else {
            AnnotationEditorEffect::None
        }
    }

    fn query_current_day(&mut self) -> AnnotationEditorEffect {
        let Some(ctx) = &self.day_context else {
            return AnnotationEditorEffect::None;
        };
        self.generation = self.generation.next();
        self.list_state = Some(LoadState::Loading);
        AnnotationEditorEffect::Query {
            date: ctx.date,
            range: ctx.bounds,
            generation: self.generation,
        }
    }
}

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
