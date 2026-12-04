//! Capture record kinds and their stable dump labels.

use serde::{Deserialize, Serialize};

/// Stable row kind label matching `FactFields::label`, ordered lexicographically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactKind {
    Availability,
    CaptureGap,
    ClockSegment,
    Foreground,
    NoForeground,
    Run,
    TimedPolicy,
}
impl FactKind {
    /// Stable dump label matching `FactFields::label` and chronological tie ordering.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Availability => "availability",
            Self::CaptureGap => "capture_gap",
            Self::ClockSegment => "clock_segment",
            Self::Foreground => "foreground",
            Self::NoForeground => "no_foreground",
            Self::Run => "run",
            Self::TimedPolicy => "timed_policy",
        }
    }
}
impl std::fmt::Display for FactKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}
