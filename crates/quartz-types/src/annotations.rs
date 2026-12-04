//! Shared annotation behaviors and built-in labels.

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
