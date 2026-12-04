//! Typed core status and UI acknowledgements (04 §6.1).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{CoreVersion, InstanceId};

/// Empty request body for `core.status`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreStatusRequest {}

/// Opens the UI, optionally forwarding toast activation arguments.
#[derive(Default, Clone, PartialEq, Eq, Serialize)]
pub struct UiOpenRequest {
    /// Toast activation arguments, omitted for a plain UI open request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toast: Option<String>,
}

impl std::fmt::Debug for UiOpenRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UiOpenRequest")
            .field("has_toast", &self.toast.is_some())
            .finish()
    }
}

impl<'de> Deserialize<'de> for UiOpenRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let toast = match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::Object(mut fields) => match fields.remove("toast") {
                Some(serde_json::Value::String(toast)) if fields.is_empty() => Some(toast),
                Some(_) => return Err(serde::de::Error::custom("invalid ui.open body")),
                None => None,
            },
            serde_json::Value::Array(values) if values.is_empty() => None,
            _ => return Err(serde::de::Error::custom("invalid ui.open body")),
        };
        Ok(Self { toast })
    }
}

/// Empty request body for `ui.first_frame`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiFirstFrameRequest {}

/// UI notification that its last window has closed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiHiddenRequest {}

/// An acknowledgement that always serializes as `{"accepted":true}`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AcceptedBody;

impl Serialize for AcceptedBody {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire {
            accepted: bool,
        }
        Wire { accepted: true }.serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for AcceptedBody {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            accepted: bool,
        }
        if Wire::deserialize(deserializer)?.accepted {
            Ok(Self)
        } else {
            Err(serde::de::Error::custom("accepted must be true"))
        }
    }
}

/// Stable reason why foreground recording is currently stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(strum::IntoStaticStr, strum::VariantArray)]
#[strum(serialize_all = "snake_case")]
pub enum StopReason {
    /// The first capture state has not arrived.
    Starting,
    /// Persistence failed.
    PersistenceFailed,
    /// Session registration or querying is pending.
    SessionUnavailable,
    /// Capture coverage is untrusted.
    CaptureGap,
    /// The session is locked.
    Locked,
    /// The session is disconnected.
    Disconnected,
    /// The computer is suspended.
    Suspended,
    /// The user paused capture.
    Paused,
    /// No foreground window can be recorded.
    NoForeground,
    /// The capture run has ended.
    Ended,
}

/// Persistence availability, independent of foreground recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(strum::IntoStaticStr, strum::VariantArray)]
#[strum(serialize_all = "snake_case")]
pub enum DatabaseState {
    /// The database accepts writes.
    Ok,
    /// The database failed to persist writes.
    PersistenceFailed,
}

/// Identity of a connected browser stream (profile instance UUID).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BrowserStreamId(pub String);

/// Connected browser stream entry visible in `core.status` and `state` snapshots.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BrowserStream {
    /// Registered stream identity.
    pub browser_stream: BrowserStreamId,
    /// Browser family for this stream.
    pub browser: crate::browser::BrowserKind,
}

/// Immutable status published by the main thread, without a database read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreStatusResponse {
    /// Whether the core is recording foreground facts.
    pub recording: bool,
    /// Absent while recording; otherwise the current stable reason.
    pub stop_reason: Option<StopReason>,
    /// Current persistence state.
    pub database: DatabaseState,
    /// Connected browser streams, empty until M5.
    pub browser_streams: Vec<BrowserStream>,
    /// Identity generated for this core start.
    pub instance_id: InstanceId,
    /// Core program version.
    pub core_version: CoreVersion,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ui_open_preserves_empty_body_tolerance_and_toast_field_validation() {
        for body in [json!({}), json!([]), json!({"extra": {"nested": true}})] {
            assert_eq!(
                serde_json::from_value::<UiOpenRequest>(body).expect("empty UI open request"),
                UiOpenRequest::default()
            );
        }
        for body in [
            json!(null),
            json!(false),
            json!("toast"),
            json!(["toast"]),
            json!([null]),
            json!({"toast": null}),
            json!({"toast": false}),
            json!({"toast": 1}),
            json!({"toast": []}),
            json!({"toast": {}}),
            json!({"toast": "arguments", "extra": true}),
        ] {
            assert!(serde_json::from_value::<UiOpenRequest>(body).is_err());
        }
    }

    #[test]
    fn ui_open_debug_redacts_toast_arguments() {
        let request = UiOpenRequest {
            toast: Some("private-toast-arguments".into()),
        };
        assert_eq!(format!("{request:?}"), "UiOpenRequest { has_toast: true }");
    }

    #[test]
    fn status_display_names_match_wire_names() {
        use strum::VariantArray;
        for reason in StopReason::VARIANTS {
            let name: &'static str = (*reason).into();
            assert_eq!(serde_json::to_value(reason).expect("stop reason"), name);
        }
        for database in DatabaseState::VARIANTS {
            let name: &'static str = (*database).into();
            assert_eq!(
                serde_json::to_value(database).expect("database state"),
                name
            );
        }
    }

    #[test]
    fn accepted_is_always_true() {
        assert_eq!(
            serde_json::to_value(AcceptedBody).expect("valid protocol fixture"),
            json!({"accepted":true})
        );
        assert_eq!(
            serde_json::from_value::<AcceptedBody>(json!({"accepted":true}))
                .expect("valid protocol fixture"),
            AcceptedBody
        );
        assert!(serde_json::from_value::<AcceptedBody>(json!({"accepted":false})).is_err());
    }

    #[test]
    fn status_round_trip_and_empty_requests() {
        let wire = json!({"recording":false,"stop_reason":"session_unavailable","database":"ok","browser_streams":[],"instance_id":"test-instance","core_version":"0.0.0"});
        let status: CoreStatusResponse =
            serde_json::from_value(wire.clone()).expect("valid protocol fixture");
        assert_eq!(
            serde_json::to_value(status).expect("valid protocol fixture"),
            wire
        );
        assert_eq!(
            serde_json::to_value(CoreStatusRequest {}).expect("valid protocol fixture"),
            json!({})
        );
        assert!(serde_json::from_value::<CoreStatusRequest>(json!(null)).is_err());
        assert!(serde_json::from_value::<CoreStatusResponse>(json!({"recording":false,"stop_reason":"arbitrary text","database":"ok","browser_streams":[],"instance_id":"x","core_version":"v"})).is_err());
    }
}
