//! Annotation writes and saved editing values.

use crate::{BuiltinCategory, Uuid};
use serde::{Deserialize, Serialize};

/// Maximum length of an annotation label in Unicode scalar values.
///
/// Bounded on write so a single annotation stays well under the 1 MiB frame limit
/// even under worst-case JSON escaping.
pub const ANNOTATION_MAX_LABEL_SCALARS: usize = 256;

/// Maximum length of an annotation note in Unicode scalar values.
///
/// Bounded on write (~24 KiB worst-case escaped JSON) so full annotations always
/// fit in a single response without text chunking.
pub const ANNOTATION_MAX_NOTE_SCALARS: usize = 4_096;

/// Maximum saved annotation entities returned by a single `query.annotations` call.
pub const ANNOTATIONS_MAX_ENTITIES: usize = 2_000;

/// Client-supplied durable identity of an annotation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AnnotationId(pub Uuid);

/// Stored annotation behavior; notes retain overlapping ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    CategoryOverride,
    OfflineActivity,
    ActiveOverride,
    DismissedAway,
    Note,
}
impl AnnotationKind {
    /// Whether a write removes overlapping parts of older annotations of this kind.
    pub const fn clips(self) -> bool {
        !matches!(self, Self::Note)
    }
}

/// Built-in annotation label localized by the displaying client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationLabelPreset {
    Rest,
}

/// Category lookup accepted by annotation writes; responses use the durable UUID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnnotationCategory {
    Uuid { uuid: Uuid },
    Builtin { key: BuiltinCategory },
}

/// Final range and optional content; absent optional fields clear previous values on update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnotationValues {
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    #[serde(default)]
    pub category: Option<AnnotationCategory>,
    #[serde(default)]
    pub label_preset: Option<AnnotationLabelPreset>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}
/// One entity in an atomic create request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "AnnotationRequestWire<AnnotationKind>")]
pub struct CreateAnnotation {
    pub uuid: AnnotationId,
    pub kind: AnnotationKind,
    #[serde(flatten)]
    pub values: AnnotationValues,
}
/// One entity in an atomic final-value update request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "AnnotationRequestWire<Option<AnnotationKind>>")]
pub struct UpdateAnnotation {
    pub uuid: AnnotationId,
    /// Optional assertion of the stored kind; changing it is rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<AnnotationKind>,
    #[serde(flatten)]
    pub values: AnnotationValues,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnotationRequestWire<Kind> {
    uuid: AnnotationId,
    kind: Kind,
    start_utc_ms: i64,
    end_utc_ms: i64,
    category: Option<RequestAnnotationCategory>,
    label_preset: Option<AnnotationLabelPreset>,
    label: Option<String>,
    note: Option<String>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum RequestAnnotationCategory {
    Uuid { uuid: Uuid },
    Builtin { key: BuiltinCategory },
}
impl<Kind> AnnotationRequestWire<Kind> {
    fn take_values(&mut self) -> AnnotationValues {
        AnnotationValues {
            start_utc_ms: self.start_utc_ms,
            end_utc_ms: self.end_utc_ms,
            category: self.category.take().map(|category| match category {
                RequestAnnotationCategory::Uuid { uuid } => AnnotationCategory::Uuid { uuid },
                RequestAnnotationCategory::Builtin { key } => AnnotationCategory::Builtin { key },
            }),
            label_preset: self.label_preset.take(),
            label: self.label.take(),
            note: self.note.take(),
        }
    }
}
impl From<AnnotationRequestWire<AnnotationKind>> for CreateAnnotation {
    fn from(mut wire: AnnotationRequestWire<AnnotationKind>) -> Self {
        let values = wire.take_values();
        Self {
            uuid: wire.uuid,
            kind: wire.kind,
            values,
        }
    }
}
impl From<AnnotationRequestWire<Option<AnnotationKind>>> for UpdateAnnotation {
    fn from(mut wire: AnnotationRequestWire<Option<AnnotationKind>>) -> Self {
        let values = wire.take_values();
        Self {
            uuid: wire.uuid,
            kind: wire.kind,
            values,
        }
    }
}
/// Creates entities in one transaction, returning existing entities for UUID retries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnotationsCreateRequest {
    pub entities: Vec<CreateAnnotation>,
}
/// Sets all submitted entities to their final values in one transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnotationsUpdateRequest {
    pub entities: Vec<UpdateAnnotation>,
}
/// Deletes these identities in one transaction; missing identities succeed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnotationsDeleteRequest {
    pub uuids: Vec<AnnotationId>,
}
/// Stored entity returned after a successful write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Annotation {
    pub uuid: AnnotationId,
    pub kind: AnnotationKind,
    #[serde(flatten)]
    pub values: AnnotationValues,
    pub created_utc_ms: i64,
    pub updated_utc_ms: i64,
}
/// Entities in request order, excluding remainders created by clipping older rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnotationsResponse {
    pub entities: Vec<Annotation>,
}

/// Saved entities intersecting a positive UTC range of at most 366 days.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryAnnotationsRequest {
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
}

/// Stored endpoints and final editing values returned by `query.annotations`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedAnnotation {
    pub uuid: AnnotationId,
    pub kind: AnnotationKind,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    pub category: Option<AnnotationCategory>,
    #[serde(default)]
    pub label_preset: Option<AnnotationLabelPreset>,
    pub label: Option<String>,
    pub note: Option<String>,
    pub created_utc_ms: i64,
    pub updated_utc_ms: i64,
}

/// Saved annotations ordered by start UTC, end UTC, then UUID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryAnnotationsResponse {
    pub entities: Vec<SavedAnnotation>,
    pub versions: crate::query::QueryVersions,
    #[serde(default)]
    pub truncated: bool,
}
