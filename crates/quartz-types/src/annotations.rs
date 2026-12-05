//! Shared annotation behaviors and built-in labels.

use crate::{BuiltinCategory, Uuid};
use num_enum::{IntoPrimitive, TryFromPrimitive};
use serde::{Deserialize, Serialize};
use strum::{IntoStaticStr, VariantArray};

/// annotation kind.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum AnnotationKind {
    /// Override the computed category.
    CategoryOverride = 1,
    /// Add activity where no effective foreground activity exists.
    OfflineActivity = 2,
    /// Restore allowed activity masked by idle detection.
    ActiveOverride = 3,
    /// Record dismissal of an away period without changing duration.
    DismissedAway = 4,
    Note = 5,
}
impl AnnotationKind {
    /// Whether a write removes overlapping parts of older annotations of this kind.
    pub const fn clips(self) -> bool {
        !matches!(self, Self::Note)
    }
}

/// annotation label preset.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum AnnotationLabelPreset {
    Rest = 1,
}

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

/// Client-supplied durable identity of an annotation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AnnotationId(pub crate::Uuid);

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotation_identity_keeps_canonical_json_bytes() {
        let id: AnnotationId = serde_json::from_str(r#""ABCDEF00-0000-4000-8000-000000000001""#)
            .expect("annotation identity");
        assert_eq!(
            serde_json::to_string(&id).expect("encode identity"),
            r#""abcdef00-0000-4000-8000-000000000001""#
        );
        assert!(serde_json::from_str::<AnnotationId>(r#""invalid""#).is_err());
    }
}
