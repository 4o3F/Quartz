//! Stored capture records carried by `query.facts`, without local-time presentation.

use serde::{Deserialize, Serialize};

/// Database primary key within one fact kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FactRowId(pub i64);
/// Stored identity of the device that produced a capture run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CaptureDeviceId(pub String);
/// Database identity of a capture run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CaptureRunId(pub i64);
/// Stored foreground session identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FactSessionKey(pub i64);
/// Database identity of a captured window instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WindowInstanceId(pub i64);
/// Revision-qualified privacy rule identity retained on a fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StoredPrivacyRuleId(pub String);
pub use quartz_types::AvailabilityReason as FactAvailabilityReason;

pub use quartz_types::GapReason as FactGapReason;

pub use quartz_types::NoForegroundReason as FactNoForegroundReason;

pub use quartz_types::CaptureLevel as FactCaptureLevel;

pub use quartz_types::TitleStatus as FactTitleStatus;

pub use quartz_types::IdleException as FactIdleException;

pub use quartz_types::TimedPolicyKind as FactTimedPolicyKind;

pub use quartz_types::PrivacyMode as FactPrivacyMode;

/// Stored closure reason shared by capture row kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::IntoStaticStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum FactEndReason {
    Shutdown,
    UserExit,
    CrashRecovered,
    Update,
    TimeChange,
    Resume,
    Drift,
    RunEnd,
    Switch,
    Title,
    NoForeground,
    Locked,
    Suspended,
    Paused,
    Disconnected,
    ClockJump,
    MidnightSplit,
    PolicyChanged,
    CaptureGap,
    Resumed,
}
impl FactEndReason {
    /// Stable dump label.
    pub fn label(self) -> &'static str {
        self.into()
    }
}
/// Row kind and its stored fields. Titles are present only when stored for that row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FactFields {
    Run {
        device_id: CaptureDeviceId,
        win_session_id: i64,
        app_version: String,
    },
    ClockSegment,
    Foreground {
        #[serde(flatten)]
        interval: FactInterval,
    },
    NoForeground {
        #[serde(flatten)]
        interval: FactInterval,
    },
    Availability {
        reason: FactAvailabilityReason,
        exception: Option<FactIdleException>,
        last_input_utc_ms: Option<i64>,
        detected_utc_ms: Option<i64>,
        threshold_ms: Option<i64>,
        policy_version: i64,
    },
    CaptureGap {
        reason: FactGapReason,
    },
    TimedPolicy {
        policy_kind: FactTimedPolicyKind,
        privacy_mode: Option<FactPrivacyMode>,
        application_id: Option<crate::query::ApplicationId>,
    },
}
pub use quartz_types::FactKind;

/// Plain ordering key of the last returned fact for `query.facts` continuation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactsCursor {
    pub start_utc_ms: i64,
    pub kind: FactKind,
    pub id: FactRowId,
}
impl FactFields {
    /// Stable row kind used for chronological tie ordering.
    pub const fn kind(&self) -> FactKind {
        match self {
            Self::Run { .. } => FactKind::Run,
            Self::ClockSegment => FactKind::ClockSegment,
            Self::Foreground { .. } => FactKind::Foreground,
            Self::NoForeground { .. } => FactKind::NoForeground,
            Self::Availability { .. } => FactKind::Availability,
            Self::CaptureGap { .. } => FactKind::CaptureGap,
            Self::TimedPolicy { .. } => FactKind::TimedPolicy,
        }
    }
    /// Stable row label used for chronological tie ordering and text output.
    pub const fn label(&self) -> &'static str {
        self.kind().label()
    }
}
/// Stored foreground fields, including nullable dictionary values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactInterval {
    pub no_foreground_reason: Option<FactNoForegroundReason>,
    pub capture_level: FactCaptureLevel,
    pub title_status: FactTitleStatus,
    pub sequence: i64,
    pub session_key: FactSessionKey,
    pub app_id: Option<crate::query::ApplicationId>,
    pub window_instance_id: Option<WindowInstanceId>,
    pub privacy_rule_id: Option<StoredPrivacyRuleId>,
    pub privacy_label_key: Option<String>,
    pub privacy_label: Option<String>,
    pub app_display_name: Option<String>,
    pub exe: Option<String>,
    pub exe_name: Option<String>,
    pub hwnd: Option<i64>,
    pub window_generation: Option<i64>,
    pub pid: Option<i64>,
    pub window_class: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}
/// Raw fact with full stored endpoints; exactly one UTC endpoint is present.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactRecord {
    #[serde(flatten)]
    pub fields: FactFields,
    pub id: FactRowId,
    pub run_id: Option<CaptureRunId>,
    pub segment_id: Option<crate::query::ClockSegmentId>,
    pub start_utc_ms: i64,
    pub end_utc_ms: Option<i64>,
    pub confirmed_utc_ms: Option<i64>,
    pub start_mono_ms: Option<i64>,
    pub end_mono_ms: Option<i64>,
    pub confirmed_mono_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    pub end_reason: Option<FactEndReason>,
}
impl FactRecord {
    /// Authoritative stored endpoint for a closed or confirmed open row.
    pub fn endpoint(&self) -> Option<i64> {
        self.end_utc_ms.or(self.confirmed_utc_ms)
    }
    /// Ordering key of this record for `query.facts` continuation.
    pub fn cursor(&self) -> FactsCursor {
        FactsCursor {
            start_utc_ms: self.start_utc_ms,
            kind: self.fields.kind(),
            id: self.id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fact_kind_order_matches_lexicographic_label_order() {
        let kinds = [
            FactKind::Availability,
            FactKind::CaptureGap,
            FactKind::ClockSegment,
            FactKind::Foreground,
            FactKind::NoForeground,
            FactKind::Run,
            FactKind::TimedPolicy,
        ];
        for pair in kinds.windows(2) {
            assert!(pair[0] < pair[1]);
            assert!(pair[0].label() < pair[1].label());
        }
    }
}
