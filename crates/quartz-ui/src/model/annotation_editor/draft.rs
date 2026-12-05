//! Annotation draft inputs, validation and create/update request construction.

use std::fmt;

use quartz_schema as wire;
use snafu::Snafu;

use super::{
    AnnotationEditorEffect, AnnotationWriteNotice, DayTimeContext, EndpointBoundary, EndpointRole,
    FoldChoice, ValidateAnnotationTimeError,
};
use crate::request::{LoadDataErrorCode, LocalFailureCode, UtcRange};

/// Client-side validation failure for an annotation editor self.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
pub(crate) enum ValidateAnnotationDraftError {
    #[snafu(display("annotation time range is invalid"))]
    Time { source: ValidateAnnotationTimeError },
    #[snafu(display("annotation label exceeds the maximum length in Unicode scalars"))]
    LabelTooLong,
    #[snafu(display("annotation note exceeds the maximum length in Unicode scalars"))]
    NoteTooLong,
    #[snafu(display("category override annotation requires an active category"))]
    CategoryRequired,
    #[snafu(display("note annotation requires a label or note"))]
    NoteContentRequired,
    #[snafu(display("logical day time context is unavailable"))]
    MissingDayContext,
}
/// Inline confirmation state for deleting an annotation in edit mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DeleteConfirmState {
    #[default]
    Idle,
    Confirming,
}

/// Whether the editor is creating a new annotation or editing an existing one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AnnotationEditorMode {
    Create {
        /// Client-generated ID assigned once per editor session so retries are idempotent.
        session_id: Option<wire::annotations::AnnotationId>,
        kind: wire::annotations::AnnotationKind,
    },
    Edit {
        uuid: wire::annotations::AnnotationId,
        kind: wire::annotations::AnnotationKind,
        range: UtcRange,
        label_preset: Option<wire::annotations::AnnotationLabelPreset>,
        delete_confirm: DeleteConfirmState,
    },
}

impl AnnotationEditorMode {
    /// Returns the annotation kind for this editor session.
    #[must_use]
    pub(crate) const fn kind(&self) -> wire::annotations::AnnotationKind {
        match self {
            Self::Create { kind, .. } | Self::Edit { kind, .. } => *kind,
        }
    }
}

/// Active create or edit form state inside the Today annotations panel.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AnnotationDraft {
    pub(crate) mode: AnnotationEditorMode,
    pub(crate) start_boundary: EndpointBoundary,
    pub(crate) end_boundary: EndpointBoundary,
    pub(crate) start_input: String,
    pub(crate) end_input: String,
    pub(crate) start_fold: FoldChoice,
    pub(crate) end_fold: FoldChoice,
    pub(crate) category: Option<wire::Uuid>,
    pub(crate) label_input: String,
    pub(crate) note_input: String,
    pub(crate) validation_error: Option<ValidateAnnotationDraftError>,
    pub(crate) mutation_error: Option<AnnotationWriteNotice>,
}

impl fmt::Debug for AnnotationDraft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AnnotationDraft")
            .field("mode", &self.mode)
            .field("start_boundary", &self.start_boundary)
            .field("end_boundary", &self.end_boundary)
            .field("start_input", &self.start_input)
            .field("end_input", &self.end_input)
            .field("start_fold", &self.start_fold)
            .field("end_fold", &self.end_fold)
            .field("category", &self.category)
            .field("label_scalars", &self.label_input.chars().count())
            .field("note_scalars", &self.note_input.chars().count())
            .field("validation_error", &self.validation_error)
            .field("mutation_error", &self.mutation_error)
            .finish()
    }
}

impl AnnotationDraft {
    /// Changes the annotation kind while in create mode (kind is fixed after creation).
    pub(super) fn set_kind(&mut self, next_kind: wire::annotations::AnnotationKind) {
        if let AnnotationEditorMode::Create { kind, .. } = &mut self.mode {
            *kind = next_kind;
            self.validation_error = None;
            self.mutation_error = None;
        }
    }

    /// Updates the start time `HH:MM` input string when the start endpoint is editable in-day.
    pub(super) fn set_start_input(&mut self, value: String) {
        if self.start_boundary == EndpointBoundary::InDay && self.start_input != value {
            self.start_input = value;
            self.validation_error = None;
            self.mutation_error = None;
        }
    }

    /// Updates the end time `HH:MM` input string when the end endpoint is editable in-day.
    pub(super) fn set_end_input(&mut self, value: String) {
        if self.end_boundary == EndpointBoundary::InDay && self.end_input != value {
            self.end_input = value;
            self.validation_error = None;
            self.mutation_error = None;
        }
    }

    /// Selects the DST fold disambiguation choice for the start or end endpoint.
    pub(super) fn set_fold_choice(&mut self, role: EndpointRole, choice: FoldChoice) {
        match role {
            EndpointRole::Start if self.start_boundary == EndpointBoundary::InDay => {
                self.start_fold = choice;
            }
            EndpointRole::End if self.end_boundary == EndpointBoundary::InDay => {
                self.end_fold = choice;
            }
            EndpointRole::Start | EndpointRole::End => return,
        }
        self.validation_error = None;
        self.mutation_error = None;
    }

    /// Selects an active category UUID or clears the category (`None`).
    pub(super) fn set_category(&mut self, category: Option<wire::Uuid>) {
        self.category = category;
        self.validation_error = None;
        self.mutation_error = None;
    }

    /// Updates the label input string.
    pub(super) fn set_label_input(&mut self, value: String) {
        if self.label_input != value {
            self.label_input = value;
            self.validation_error = None;
            self.mutation_error = None;
        }
    }

    /// Updates the multi-line note input string.
    pub(super) fn set_note_input(&mut self, value: String) {
        if self.note_input != value {
            self.note_input = value;
            self.validation_error = None;
            self.mutation_error = None;
        }
    }
    pub(super) fn submit(
        &mut self,
        ctx: &DayTimeContext,
        generate_id: impl FnOnce() -> Option<wire::annotations::AnnotationId>,
    ) -> AnnotationEditorEffect {
        let range = match resolve_draft_range(ctx, self) {
            Ok(range) => range,
            Err(source) => {
                self.validation_error = Some(ValidateAnnotationDraftError::Time { source });
                return AnnotationEditorEffect::None;
            }
        };

        if self.label_input.chars().count() > wire::annotations::ANNOTATION_MAX_LABEL_SCALARS {
            self.validation_error = Some(ValidateAnnotationDraftError::LabelTooLong);
            return AnnotationEditorEffect::None;
        }
        if self.note_input.chars().count() > wire::annotations::ANNOTATION_MAX_NOTE_SCALARS {
            self.validation_error = Some(ValidateAnnotationDraftError::NoteTooLong);
            return AnnotationEditorEffect::None;
        }

        let kind = self.mode.kind();
        let trimmed_label = self.label_input.trim();
        let label = (!trimmed_label.is_empty()).then(|| trimmed_label.to_owned());
        let note = (!self.note_input.trim().is_empty()).then(|| self.note_input.clone());
        let preserved_preset = match &self.mode {
            AnnotationEditorMode::Edit {
                label_preset: Some(preset),
                ..
            } if kind == wire::annotations::AnnotationKind::Note && label.is_none() => {
                Some(*preset)
            }
            _ => None,
        };

        let (category, final_label, final_note, label_preset) = match kind {
            wire::annotations::AnnotationKind::CategoryOverride => {
                let Some(uuid) = self.category.clone() else {
                    self.validation_error = Some(ValidateAnnotationDraftError::CategoryRequired);
                    return AnnotationEditorEffect::None;
                };
                (
                    Some(wire::annotations::AnnotationCategory::Uuid { uuid }),
                    label,
                    note,
                    None,
                )
            }
            wire::annotations::AnnotationKind::Note => {
                if preserved_preset.is_none() && label.is_none() && note.is_none() {
                    self.validation_error = Some(ValidateAnnotationDraftError::NoteContentRequired);
                    return AnnotationEditorEffect::None;
                }
                (
                    self.category
                        .clone()
                        .map(|uuid| wire::annotations::AnnotationCategory::Uuid { uuid }),
                    label,
                    note,
                    preserved_preset,
                )
            }
            wire::annotations::AnnotationKind::OfflineActivity
            | wire::annotations::AnnotationKind::ActiveOverride => (
                self.category
                    .clone()
                    .map(|uuid| wire::annotations::AnnotationCategory::Uuid { uuid }),
                label,
                note,
                None,
            ),
            wire::annotations::AnnotationKind::DismissedAway => (None, None, None, None),
        };

        let values = wire::annotations::AnnotationValues {
            start_utc_ms: range.start,
            end_utc_ms: range.end,
            category,
            label_preset,
            label: final_label,
            note: final_note,
        };

        self.validation_error = None;
        self.mutation_error = None;

        match &mut self.mode {
            AnnotationEditorMode::Create { session_id, kind } => {
                let uuid = match session_id {
                    Some(existing) => existing.clone(),
                    None => match generate_id() {
                        Some(generated) => {
                            *session_id = Some(generated.clone());
                            generated
                        }
                        None => {
                            self.mutation_error = Some(AnnotationWriteNotice::Generic {
                                code: LoadDataErrorCode::Local(LocalFailureCode::InvalidResponse),
                            });
                            return AnnotationEditorEffect::None;
                        }
                    },
                };
                AnnotationEditorEffect::Create {
                    request: wire::annotations::AnnotationsCreateRequest {
                        entities: vec![wire::annotations::CreateAnnotation {
                            uuid,
                            kind: *kind,
                            values,
                        }],
                    },
                    date: ctx.date,
                }
            }
            AnnotationEditorMode::Edit {
                uuid,
                kind,
                delete_confirm,
                ..
            } => {
                *delete_confirm = DeleteConfirmState::Idle;
                let uuid = uuid.clone();
                let kind = *kind;
                AnnotationEditorEffect::Update {
                    request: wire::annotations::AnnotationsUpdateRequest {
                        entities: vec![wire::annotations::UpdateAnnotation {
                            uuid,
                            kind: Some(kind),
                            values,
                        }],
                    },
                    date: ctx.date,
                }
            }
        }
    }
}

fn resolve_draft_range(
    ctx: &DayTimeContext,
    draft: &AnnotationDraft,
) -> Result<UtcRange, ValidateAnnotationTimeError> {
    let original_range = match &draft.mode {
        AnnotationEditorMode::Edit { range, .. } => Some(*range),
        AnnotationEditorMode::Create { .. } => None,
    };
    let start = match draft.start_boundary {
        EndpointBoundary::InDay => {
            ctx.parse_endpoint(&draft.start_input, EndpointRole::Start, draft.start_fold)?
        }
        EndpointBoundary::OutsideDay => {
            original_range
                .ok_or(ValidateAnnotationTimeError::OutsideDay)?
                .start
        }
    };
    let end = match draft.end_boundary {
        EndpointBoundary::InDay => {
            ctx.parse_endpoint(&draft.end_input, EndpointRole::End, draft.end_fold)?
        }
        EndpointBoundary::OutsideDay => {
            original_range
                .ok_or(ValidateAnnotationTimeError::OutsideDay)?
                .end
        }
    };
    if end <= start {
        return Err(ValidateAnnotationTimeError::EndNotAfterStart);
    }
    Ok(UtcRange { start, end })
}
