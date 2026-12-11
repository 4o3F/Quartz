//! Version and identity values shared by IPC bodies.

use serde::{Deserialize, Serialize};
use snafu::Snafu;

/// An IPC protocol version number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProtoVersion(pub u32);

/// Inclusive supported protocol versions, always ordered from minimum to maximum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ProtoRangeWire")]
pub struct ProtoRange {
    min: ProtoVersion,
    max: ProtoVersion,
}

#[derive(Deserialize)]
struct ProtoRangeWire {
    min: ProtoVersion,
    max: ProtoVersion,
}

impl TryFrom<ProtoRangeWire> for ProtoRange {
    type Error = ParseProtoRangeError;

    fn try_from(value: ProtoRangeWire) -> Result<Self, Self::Error> {
        Self::new(value.min, value.max)
    }
}

impl ProtoRange {
    /// Validates an inclusive protocol range.
    ///
    /// # Errors
    /// Rejects a minimum greater than the maximum.
    pub fn new(min: ProtoVersion, max: ProtoVersion) -> Result<Self, ParseProtoRangeError> {
        if min > max {
            return Err(ParseProtoRangeError { min, max });
        }
        Ok(Self { min, max })
    }

    /// Lowest supported version.
    #[must_use]
    pub const fn min(self) -> ProtoVersion {
        self.min
    }

    /// Highest supported version.
    #[must_use]
    pub const fn max(self) -> ProtoVersion {
        self.max
    }

    /// Selects the highest version common to the core and client ranges.
    ///
    /// # Errors
    /// Disjoint ranges return both inputs for diagnostic and response construction.
    pub fn negotiate(self, client: Self) -> Result<ProtoVersion, NegotiateProtoError> {
        let highest = self.max.min(client.max);
        if highest < self.min.max(client.min) {
            return Err(NegotiateProtoError {
                supported: self,
                client,
            });
        }
        Ok(highest)
    }
}

/// A protocol range has reversed endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("protocol minimum {min:?} exceeds maximum {max:?}"))]
pub struct ParseProtoRangeError {
    /// Supplied minimum.
    pub min: ProtoVersion,
    /// Supplied maximum.
    pub max: ProtoVersion,
}

/// The core and client have no common protocol version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("disjoint protocol ranges: core {supported:?}, client {client:?}"))]
pub struct NegotiateProtoError {
    /// Core's supported range, sent in `proto_mismatch`.
    pub supported: ProtoRange,
    /// Client's requested range.
    pub client: ProtoRange,
}

/// The client program's release version, independent of its protocol range.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClientVersion(pub String);

/// The core program's release version.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CoreVersion(pub String);

/// Core-start identity; the pipe server generates a new value on each start.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct InstanceId(pub String);

/// UI lifecycle state declared during the handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiState {
    /// The UI process is starting.
    Starting,
    /// Resources are being prepared before the window is shown.
    Prewarming,
    /// The window is visible.
    Visible,
}

/// UI-specific handshake payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiHello {
    /// Current UI lifecycle state.
    pub state: UiState,
}

/// Successful core handshake body from 04 §4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_privacy: Option<crate::settings::McpPrivacy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_allow_write: Option<bool>,
    /// Highest common negotiated protocol version.
    pub proto: ProtoVersion,
    /// Core program version.
    pub core_version: CoreVersion,
    /// Identity generated for this core start.
    pub instance_id: InstanceId,
}
