//! Shared self-regulation identifiers, evidence, receipts, history, and snapshots.
//!
//! Request / response pairs following the unknown-field policy documented in [`super`]:
//!
//! - [`SelfregRuleReference`] / [`SelfregRuleReferenceView`].
//! - [`SelfregLogicalDay`] / [`SelfregLogicalDayView`].
//! - [`SelfregEvidence`] / [`SelfregEvidenceView`].

use super::{
    event::SelfregEventPayload,
    policy::PolicyCheckResult,
    signal::{ExternalObservation, ExternalObservationView},
};
use crate::{InstanceId, ParseUuidError, RuleField, RuleOperator, Uuid, topic::LocalDate};
use serde::{Deserialize, Serialize};
use std::{fmt, num::NonZeroU32, str::FromStr};

macro_rules! uuid_id {
    ($($(#[$meta:meta])* $name:ident),+ $(,)?) => {$ (
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub Uuid);
        impl FromStr for $name { type Err=ParseUuidError; fn from_str(value:&str)->Result<Self,Self::Err>{value.parse().map(Self)} }
        impl fmt::Display for $name { fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result { self.0.fmt(f) } }
    )+};
}
uuid_id!(
    /// Identifier of a focus object or policy.
    ProtocolObjectId,
    /// Identifier of a registered external signal source.
    ExternalSourceId,
    /// Unique identifier used to deduplicate a self-regulation request.
    SelfregRequestUuid,
    /// Identifier of an allowed distraction precedent.
    PrecedentId
);
macro_rules! counter {
    ($($(#[$meta:meta])* $name:ident),+ $(,)?) => {$ (
        $(#[$meta])*
        #[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)] pub struct $name(pub u64);
    )+};
}
counter!(
    /// Monotonic version of self-regulation state.
    SelfregVersion,
    /// Monotonic identifier of a recorded self-regulation event.
    SelfregEventId,
    /// Generation of a focus chain after history restarts.
    ChainGeneration,
    /// Generation used to detect stale external source changes.
    ExternalSourceGeneration
);

/// Expected version used when creating a self-regulation object.
pub const SELFREG_CREATE_VERSION: SelfregVersion = SelfregVersion(0);

/// Opaque preview token whose debug output redacts its contents.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SelfregPreviewToken(pub String);

impl fmt::Debug for SelfregPreviewToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SelfregPreviewToken([redacted])")
    }
}

/// How to proceed when an object's earlier history is incomplete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncompleteHistoryChoice {
    KeepUnknown,
    StartNewGeneration,
}

/// Explicit user confirmation required by a self-regulation request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserConfirmation {
    Confirmed,
}

/// Kind of captured fact referenced as self-regulation evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelfregFactKind {
    Foreground,
    Availability,
}

/// Requested reference to a named, versioned self-regulation rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfregRuleReference {
    pub full_name: String,
    pub version: NonZeroU32,
}

/// Requested field comparison used by a precedent's machine rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfregCondition {
    pub field: RuleField,
    pub op: RuleOperator,
    pub value: String,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub negate: bool,
}

/// Requested logical date and its UTC time boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfregLogicalDay {
    pub date: LocalDate,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
}

/// Requested fact range or external observation supporting a self-regulation action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SelfregEvidence {
    None {},
    Facts {
        fact_kind: SelfregFactKind,
        first: quartz_types::FactId,
        last: quartz_types::FactId,
    },
    External {
        source_id: ExternalSourceId,
        observation: ExternalObservation,
    },
}

/// Response reference to a named, versioned self-regulation rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregRuleReferenceView {
    pub full_name: String,
    pub version: NonZeroU32,
}

/// Response representation of a logical date and its UTC boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregLogicalDayView {
    pub date: LocalDate,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
}

/// Response evidence, including a marker for evidence that was deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SelfregEvidenceView {
    None,
    Deleted,
    Facts {
        fact_kind: SelfregFactKind,
        first: quartz_types::FactId,
        last: quartz_types::FactId,
    },
    External {
        source_id: ExternalSourceId,
        observation: ExternalObservationView,
    },
}

/// Accepted request identifier, resulting events, and state version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregReceipt {
    pub request_uuid: SelfregRequestUuid,
    pub event_ids: Vec<SelfregEventId>,
    pub state_version: SelfregVersion,
}

/// Recorded self-regulation event with its context, source, evidence, and payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregEventRecord {
    pub payload: SelfregEventPayload,
    pub id: SelfregEventId,
    pub object: ProtocolObjectId,
    pub kind: String,
    pub at: i64,
    pub logical_day: SelfregLogicalDayView,
    pub configuration_version: u64,
    pub generation: ChainGeneration,
    pub source: SelfregSignalSource,
    pub evidence: SelfregEvidenceView,
}

/// Origin of a recorded self-regulation action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SelfregSignalSource {
    User,
    Hotkey,
    Tray,
    Cli,
    Monitor,
    External { source_id: Option<ExternalSourceId> },
}

/// Page of self-regulation events with a cursor and history completeness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregHistoryResponse {
    pub events: Vec<SelfregEventRecord>,
    pub next: Option<SelfregEventId>,
    pub version: SelfregVersion,
    pub history_complete: bool,
}

/// Focus object generation, position, deadline, and pending judgment count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregFocusSummary {
    pub object: ProtocolObjectId,
    pub generation: ChainGeneration,
    pub node_number: u64,
    pub deadline: Option<i64>,
    pub pending_count: u64,
}

/// Policy identifier, internalized days, and current check result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregPolicySummary {
    pub object: ProtocolObjectId,
    pub internalized_days: u64,
    pub result: PolicyCheckResult,
}

/// Self-regulation state pushed to clients, including focus and policy summaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregSnapshot {
    #[serde(default)]
    pub toast_feedback: Option<ToastFeedback>,
    #[serde(default)]
    pub hotkey_status: Vec<crate::settings::HotkeyRegistration>,
    pub instance_id: InstanceId,
    pub version: SelfregVersion,
    pub enabled: bool,
    pub focus: Vec<SelfregFocusSummary>,
    pub policies: Vec<SelfregPolicySummary>,
    pub pending_count: u64,
    pub logical_day: SelfregLogicalDayView,
}

/// Feedback for a handled or expired self-regulation notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastFeedback {
    Handled,
    Expired,
}

/// Requested destination and optional selection for opening self-regulation review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SelfregOpenReview {
    Pending {
        #[serde(default)]
        preselect_allow: bool,
        object: ProtocolObjectId,
        generation: ChainGeneration,
        event_uuid: SelfregRequestUuid,
        version: SelfregVersion,
    },
    PendingList,
    Handled,
    /// Opens the chain abandonment confirmation without submitting a write.
    Abandon {
        object: ProtocolObjectId,
        generation: ChainGeneration,
        version: SelfregVersion,
    },
}

/// Fact interval and application or domain identity used as review evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregEvidenceSegment {
    pub fact_id: quartz_types::FactId,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    pub application_identity: Option<String>,
    pub domain: Option<String>,
}
