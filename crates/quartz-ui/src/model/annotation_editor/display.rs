//! Saved annotation rows, category labels and write notices.

use std::fmt;

use quartz_protocol::ErrorKind;
use quartz_schema as wire;

use super::ANNOTATION_NOTE_EXCERPT_SCALARS;
use crate::{
    model::{
        CategoryColor, CategoryName,
        categories::{CategoryArchiveState, CategoryCatalog, CategoryOrigin},
    },
    request::{LoadDataError, LoadDataErrorCode, UtcRange},
};

/// Mapped write-error notice shown inline in the annotation editor and for quick-classify writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AnnotationWriteNotice {
    BadRequest { code: LoadDataErrorCode },
    InvalidRange { code: LoadDataErrorCode },
    Stale { code: LoadDataErrorCode },
    Busy { code: LoadDataErrorCode },
    Generic { code: LoadDataErrorCode },
    CategoryUnavailable { code: LoadDataErrorCode },
    NotFound { code: LoadDataErrorCode },
}

impl AnnotationWriteNotice {
    /// Maps a core/link error into a typed localized notice class.
    #[must_use]
    pub(crate) fn from_error(error: &LoadDataError) -> Self {
        let code = error.code();
        if matches!(error, LoadDataError::Stale | LoadDataError::StaleExhausted) {
            return Self::Stale { code };
        }
        match &code {
            LoadDataErrorCode::Protocol(
                ErrorKind::StaleDocumentRef | ErrorKind::RuleSetStale { .. },
            ) => Self::Stale { code },
            LoadDataErrorCode::Protocol(ErrorKind::Busy) => Self::Busy { code },
            LoadDataErrorCode::Protocol(ErrorKind::InvalidRange) => Self::InvalidRange { code },
            LoadDataErrorCode::Protocol(ErrorKind::AnnotationNotFound) => Self::NotFound { code },
            LoadDataErrorCode::Protocol(ErrorKind::BadRequest) => Self::BadRequest { code },
            LoadDataErrorCode::Protocol(_) | LoadDataErrorCode::Local(_) => Self::Generic { code },
        }
    }

    /// Returns the stable machine-readable error code for diagnostic display.
    #[must_use]
    pub(crate) fn code(&self) -> &LoadDataErrorCode {
        match self {
            Self::BadRequest { code }
            | Self::InvalidRange { code }
            | Self::Stale { code }
            | Self::Busy { code }
            | Self::Generic { code }
            | Self::CategoryUnavailable { code }
            | Self::NotFound { code } => code,
        }
    }
}

/// Resolved presentation of an annotation's category against [`CategoryCatalog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AnnotationCategoryDisplay {
    Known {
        name: CategoryName,
        color: CategoryColor,
        archive_state: CategoryArchiveState,
    },
    Missing,
}

/// Resolves an annotation's [`wire::annotations::AnnotationCategory`] using the shared [`CategoryCatalog`].
#[must_use]
pub(crate) fn resolve_annotation_category(
    category: &wire::annotations::AnnotationCategory,
    catalog: Option<&CategoryCatalog>,
) -> AnnotationCategoryDisplay {
    match category {
        wire::annotations::AnnotationCategory::Uuid { uuid } => {
            match catalog.and_then(|cat| cat.find(uuid)) {
                Some(item) => AnnotationCategoryDisplay::Known {
                    name: item.display_name.clone(),
                    color: item.color,
                    archive_state: item.archive_state,
                },
                None => AnnotationCategoryDisplay::Missing,
            }
        }
        wire::annotations::AnnotationCategory::Builtin { key } => {
            let builtin = *key;
            if let Some(item) = catalog.and_then(|cat| {
                cat.items()
                    .iter()
                    .find(|item| item.origin == CategoryOrigin::Builtin(builtin))
            }) {
                AnnotationCategoryDisplay::Known {
                    name: item.display_name.clone(),
                    color: item.color,
                    archive_state: item.archive_state,
                }
            } else {
                AnnotationCategoryDisplay::Known {
                    name: CategoryName::Builtin(builtin),
                    color: builtin.color(),
                    archive_state: CategoryArchiveState::Active,
                }
            }
        }
    }
}

/// Collapses whitespace/newlines and truncates a note to [`ANNOTATION_NOTE_EXCERPT_SCALARS`]
/// Unicode scalar values for list row previews.
#[must_use]
pub(crate) fn format_note_excerpt(note: &str) -> Option<String> {
    let mut normalized = String::new();
    for word in note.split_whitespace() {
        if !normalized.is_empty() {
            normalized.push(' ');
        }
        normalized.push_str(word);
    }
    if normalized.is_empty() {
        return None;
    }
    if normalized.chars().count() <= ANNOTATION_NOTE_EXCERPT_SCALARS {
        return Some(normalized);
    }
    let mut excerpt: String = normalized
        .chars()
        .take(ANNOTATION_NOTE_EXCERPT_SCALARS)
        .collect();
    excerpt.push('…');
    Some(excerpt)
}

/// One saved annotation row shown in the Today annotations list.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SavedAnnotationRow {
    pub(crate) uuid: wire::annotations::AnnotationId,
    pub(crate) kind: wire::annotations::AnnotationKind,
    pub(crate) range: UtcRange,
    pub(crate) category: Option<wire::annotations::AnnotationCategory>,
    pub(crate) label_preset: Option<wire::annotations::AnnotationLabelPreset>,
    pub(crate) label: Option<String>,
    pub(crate) note: Option<String>,
}

impl fmt::Debug for SavedAnnotationRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedAnnotationRow")
            .field("uuid", &self.uuid)
            .field("kind", &self.kind)
            .field("range", &self.range)
            .field("category", &self.category)
            .field("label_preset", &self.label_preset)
            .field("has_label", &self.label.is_some())
            .field("has_note", &self.note.is_some())
            .finish()
    }
}

impl From<wire::annotations::SavedAnnotation> for SavedAnnotationRow {
    fn from(value: wire::annotations::SavedAnnotation) -> Self {
        let label = value.label.filter(|text| !text.trim().is_empty());
        let note = value.note.filter(|text| !text.trim().is_empty());
        Self {
            uuid: value.uuid,
            kind: value.kind,
            range: UtcRange {
                start: value.start_utc_ms,
                end: value.end_utc_ms,
            },
            category: value.category,
            label_preset: value.label_preset,
            label,
            note,
        }
    }
}

/// Loaded annotations for one logical day, sorted by start UTC, end UTC, then UUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AnnotationList {
    pub(crate) date: wire::topic::LocalDate,
    pub(crate) items: Vec<SavedAnnotationRow>,
    pub(crate) truncated: bool,
}
