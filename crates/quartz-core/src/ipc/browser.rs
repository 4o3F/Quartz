pub use crate::core::app::browser_input::{BrowserCapturePort, BrowserStreamKey};

use crate::core::app::browser_input::AdmitBrowserError;
use quartz_protocol::{ErrorKind, ProtocolError};
use quartz_schema::status::{BrowserStream, BrowserStreamId};

impl AdmitBrowserError {
    pub(crate) fn into_protocol_error(self) -> ProtocolError {
        ProtocolError::new(match self {
            Self::Busy => ErrorKind::Busy,
            Self::Disconnected | Self::ReadClock { .. } => ErrorKind::Internal,
        })
    }
}

impl BrowserStreamKey {
    /// Projects this stream key to its wire representation for `core.status` and `state`.
    #[must_use]
    pub(crate) fn to_protocol_stream(&self) -> BrowserStream {
        BrowserStream {
            browser_stream: BrowserStreamId(self.profile_instance_id.to_string()),
            browser: self.browser,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_admission_errors_preserve_wire_fields() {
        for (error, expected) in [
            (AdmitBrowserError::Busy, serde_json::json!({"code": "busy"})),
            (
                AdmitBrowserError::Disconnected,
                serde_json::json!({"code": "internal"}),
            ),
            (
                AdmitBrowserError::ReadClock {
                    source: crate::core::sources::ReadClockError::Interrupt {
                        source: Box::new(std::io::Error::other("clock unavailable")),
                    },
                },
                serde_json::json!({"code": "internal"}),
            ),
        ] {
            assert_eq!(
                serde_json::to_value(error.into_protocol_error()).expect("browser error JSON"),
                expected
            );
        }
    }
}
