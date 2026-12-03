//! Typed access to fields read by clients from stored event payloads.

use super::PolicyCheckResult;
use serde::{Deserialize, Serialize};

/// Recognized stored event tags, with a fallback for newer event kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelfregEventKind {
    ChainCreated,
    ChainUpdated,
    ChainArchived,
    ReservationCreated,
    ReservationUpdated,
    ReservationArchived,
    SessionStarted,
    SessionCompleted,
    SessionAbandoned,
    ReservationMade,
    ReservationAdvanced,
    ReservationFulfilled,
    ReservationExpired,
    ViolationSuspected,
    JudgedFail,
    JudgedAllow,
    ChainReset,
    PolicyCreated,
    PolicyUpdated,
    PolicyLit,
    PoliciesExtinguished,
    EvidenceRecorded,
    SettlementDeferred,
    PolicySettled,
    HistoryRedacted,
    PolicyStrengthened,
    PolicyFrozen,
    PolicyUnfrozen,
    PolicyStrengthReset,
    PolicyGroupCreated,
    PolicyGroupMemberFailed,
    PolicyGroupMemberRelit,
    /// An unrecognized or missing event tag.
    #[serde(other)]
    Unknown,
}

/// Versioned JSON payload carried by a recorded self-regulation event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregEventPayload {
    pub version: u32,
    pub data: crate::JsonValue,
}

impl SelfregEventPayload {
    /// Identifies the stored event, including the separate history-redaction envelope.
    #[must_use]
    pub fn kind(&self) -> SelfregEventKind {
        if self.data.get("protocol").and_then(crate::JsonValue::as_str) == Some("history_redacted")
        {
            return SelfregEventKind::HistoryRedacted;
        }
        self.data
            .pointer("/event/kind")
            .and_then(|kind| SelfregEventKind::deserialize(kind).ok())
            .unwrap_or(SelfregEventKind::Unknown)
    }

    /// Reads the policy result; pending, missing, and newer values remain unknown.
    #[must_use]
    pub fn policy_result(&self) -> PolicyCheckResult {
        self.data
            .pointer("/event/result")
            .and_then(|result| PolicyCheckResult::deserialize(result).ok())
            .unwrap_or(PolicyCheckResult::Unknown)
    }

    /// Reads request UUID text from stored event metadata used by review links.
    #[must_use]
    pub fn request_uuid(&self) -> Option<&str> {
        self.data
            .pointer("/event/metadata/request_uuid")
            .and_then(crate::JsonValue::as_str)
    }
}
