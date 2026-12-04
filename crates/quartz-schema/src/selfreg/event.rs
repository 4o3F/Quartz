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
    pub data: serde_json::Value,
}

impl SelfregEventPayload {
    /// Identifies the stored event, including the separate history-redaction envelope.
    #[must_use]
    pub fn kind(&self) -> SelfregEventKind {
        #[derive(Deserialize)]
        struct Header<'a> {
            protocol: &'a str,
        }
        #[derive(Deserialize)]
        struct EventEnvelope {
            event: EventTag,
        }
        #[derive(Deserialize)]
        struct EventTag {
            kind: SelfregEventKind,
        }

        if !self.data.is_object() {
            return SelfregEventKind::Unknown;
        }
        if matches!(
            Header::deserialize(&self.data),
            Ok(Header {
                protocol: "history_redacted"
            })
        ) {
            return SelfregEventKind::HistoryRedacted;
        }
        if !self
            .data
            .pointer("/event")
            .is_some_and(serde_json::Value::is_object)
        {
            return SelfregEventKind::Unknown;
        }
        EventEnvelope::deserialize(&self.data)
            .map(|envelope| envelope.event.kind)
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selfreg_event_tags_preserve_tolerant_payloads_and_bytes() {
        let cases = [
            (
                r#"{"protocol":"history_redacted","event":null}"#,
                SelfregEventKind::HistoryRedacted,
            ),
            (
                r#"{"protocol":"ctdp","event":{"kind":"chain_created"}}"#,
                SelfregEventKind::ChainCreated,
            ),
            (
                r#"{"protocol":"future","event":{"kind":"policy_settled"}}"#,
                SelfregEventKind::PolicySettled,
            ),
            (
                r#"{"protocol":42,"event":{"kind":"chain_reset"}}"#,
                SelfregEventKind::ChainReset,
            ),
            (
                r#"{"event":{"kind":"chain_updated"}}"#,
                SelfregEventKind::ChainUpdated,
            ),
            (r#"{"event":{"kind":"future"}}"#, SelfregEventKind::Unknown),
            (r#"{"event":{"kind":42}}"#, SelfregEventKind::Unknown),
            (r#"{"event":null}"#, SelfregEventKind::Unknown),
            (r#"null"#, SelfregEventKind::Unknown),
            (
                r#"{"protocol":{"history_redacted":null}}"#,
                SelfregEventKind::Unknown,
            ),
            (r#"{"protocol":0}"#, SelfregEventKind::Unknown),
            (r#"["history_redacted"]"#, SelfregEventKind::Unknown),
            (r#"{"event":["chain_created"]}"#, SelfregEventKind::Unknown),
        ];
        for (json, expected) in cases {
            let payload = SelfregEventPayload {
                version: 1,
                data: serde_json::from_str(json).expect("payload"),
            };
            let before = serde_json::to_vec(&payload).expect("serialize payload");
            assert_eq!(payload.kind(), expected, "{json}");
            assert_eq!(
                serde_json::to_vec(&payload).expect("serialize after inspection"),
                before
            );
        }
    }
}
