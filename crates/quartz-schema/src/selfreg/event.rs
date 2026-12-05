//! Typed access to fields read by clients from stored event payloads.

use super::PolicyCheckResult;
use quartz_types::ProtocolEventKind;
use serde::{Deserialize, Serialize};

/// Versioned JSON payload carried by a recorded self-regulation event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregEventPayload {
    pub version: u32,
    pub data: serde_json::Value,
}

impl SelfregEventPayload {
    /// Identifies the stored event, including the separate history-redaction envelope.
    #[must_use]
    pub fn kind(&self) -> Option<ProtocolEventKind> {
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
            kind: ProtocolEventKind,
        }

        if !self.data.is_object() {
            return None;
        }
        if matches!(
            Header::deserialize(&self.data),
            Ok(Header {
                protocol: "history_redacted"
            })
        ) {
            return Some(ProtocolEventKind::HistoryRedacted);
        }
        if !self
            .data
            .pointer("/event")
            .is_some_and(serde_json::Value::is_object)
        {
            return None;
        }
        EventEnvelope::deserialize(&self.data)
            .ok()
            .map(|envelope| envelope.event.kind)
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
                Some(ProtocolEventKind::HistoryRedacted),
            ),
            (
                r#"{"protocol":"ctdp","event":{"kind":"chain_created"}}"#,
                Some(ProtocolEventKind::ChainCreated),
            ),
            (
                r#"{"protocol":"future","event":{"kind":"policy_settled"}}"#,
                Some(ProtocolEventKind::PolicySettled),
            ),
            (
                r#"{"protocol":42,"event":{"kind":"chain_reset"}}"#,
                Some(ProtocolEventKind::ChainReset),
            ),
            (
                r#"{"event":{"kind":"chain_updated"}}"#,
                Some(ProtocolEventKind::ChainUpdated),
            ),
            (r#"{"event":{"kind":"future"}}"#, None),
            (r#"{"event":{"kind":"unknown"}}"#, None),
            (r#"{"event":{}}"#, None),
            (r#"{"event":{"kind":42}}"#, None),
            (r#"{"event":null}"#, None),
            (r#"null"#, None),
            (r#"{"protocol":{"history_redacted":null}}"#, None),
            (r#"{"protocol":0}"#, None),
            (r#"["history_redacted"]"#, None),
            (r#"{"event":["chain_created"]}"#, None),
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
