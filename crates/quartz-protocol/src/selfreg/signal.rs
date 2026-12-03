//! External signal source management and authenticated signal operations.
//!
//! Request / response pairs following the unknown-field policy documented in [`super`]:
//!
//! - [`ExternalObservation`] / [`ExternalObservationView`].
//! - [`ExternalSourceScope`] / [`ExternalSourceScopeView`].
//! - [`ExternalSourceRate`] / [`ExternalSourceRateView`].

use super::{
    common::{
        ChainGeneration, ExternalSourceGeneration, ExternalSourceId, ProtocolObjectId,
        SelfregLogicalDay, SelfregReceipt, SelfregRequestUuid, SelfregVersion,
    },
    focus::{FocusActivityRef, FocusReportResponse},
};
use crate::{Op, client_request::CoreRequest};
use serde::{Deserialize, Serialize};
use snafu::Snafu;
use std::{fmt, num::NonZeroU32};

/// Operation an external signal source may submit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalSignalKind {
    Start,
    Reserve,
    Immediate,
    Report,
    PolicyEvidence,
    Heartbeat,
}

/// Observation submitted by an external signal source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExternalObservation {
    None {},
    Present {},
    Absent {},
    Count { value: u32 },
    Duration { duration_ms: u64 },
}

/// Requested signal kinds and objects authorized for an external source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalSourceScope {
    pub kinds: Vec<ExternalSignalKind>,
    pub objects: Vec<ProtocolObjectId>,
}

/// Requested limit on external source requests within a time window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalSourceRate {
    pub max_requests: NonZeroU32,
    pub window_seconds: NonZeroU32,
}

/// Response representation of an external source observation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExternalObservationView {
    None,
    Present,
    Absent,
    Count { value: u32 },
    Duration { duration_ms: u64 },
}

/// Response representation of an external source's authorized signals and objects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalSourceScopeView {
    pub kinds: Vec<ExternalSignalKind>,
    pub objects: Vec<ProtocolObjectId>,
}

/// Response representation of an external source's request rate limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalSourceRateView {
    pub max_requests: NonZeroU32,
    pub window_seconds: NonZeroU32,
}

/// Registered external source with permissions, rate limit, generation, and activity timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalSource {
    pub id: ExternalSourceId,
    pub name: String,
    pub scopes: ExternalSourceScopeView,
    pub rate: ExternalSourceRateView,
    pub enabled: bool,
    pub generation: ExternalSourceGeneration,
    pub created_at: i64,
    pub rotated_at: Option<i64>,
    pub last_seen: Option<i64>,
}

/// Page of registered external sources and the corresponding state version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalSourcesListResponse {
    pub sources: Vec<ExternalSource>,
    pub next: Option<ExternalSourceId>,
    pub version: SelfregVersion,
}

/// Source secret returned once, with its contents redacted in debug output.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OneTimeSourceSecret(pub String);

impl fmt::Debug for OneTimeSourceSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OneTimeSourceSecret([redacted])")
    }
}

/// Source creation or rotation receipt with an optional one-time secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalSourcesSecretResponse {
    pub source: ExternalSource,
    pub receipt: SelfregReceipt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<OneTimeSourceSecret>,
}

/// Updated external source and its operation receipt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalSourcesUpdateResponse {
    pub source: ExternalSource,
    pub receipt: SelfregReceipt,
}

/// Lists registered external signal sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalSourcesListRequest {
    pub after: Option<ExternalSourceId>,
    pub limit: Option<NonZeroU32>,
}

impl CoreRequest for SignalSourcesListRequest {
    type Response = SignalSourcesListResponse;
    const OP: Op = Op::SignalSourcesList;
}

/// Creates an external source with permissions and a rate limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalSourcesCreateRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub name: String,
    pub scopes: ExternalSourceScope,
    pub rate: ExternalSourceRate,
}

impl CoreRequest for SignalSourcesCreateRequest {
    type Response = SignalSourcesSecretResponse;
    const OP: Op = Op::SignalSourcesCreate;
}

/// Updates an external source after checking its generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalSourcesUpdateRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub source_id: ExternalSourceId,
    pub expected_generation: ExternalSourceGeneration,
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub scopes: Option<ExternalSourceScope>,
    pub rate: Option<ExternalSourceRate>,
}

impl CoreRequest for SignalSourcesUpdateRequest {
    type Response = SignalSourcesUpdateResponse;
    const OP: Op = Op::SignalSourcesUpdate;
}

/// Rotates an external source secret after checking its generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalSourcesRotateRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub source_id: ExternalSourceId,
    pub expected_generation: ExternalSourceGeneration,
}

impl CoreRequest for SignalSourcesRotateRequest {
    type Response = SignalSourcesSecretResponse;
    const OP: Op = Op::SignalSourcesRotate;
}

/// Deletes an external source after checking its generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalSourcesDeleteRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub source_id: ExternalSourceId,
    pub expected_generation: ExternalSourceGeneration,
}

impl CoreRequest for SignalSourcesDeleteRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::SignalSourcesDelete;
}

/// An external signal signature did not contain 64 lowercase hexadecimal digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("invalid signal signature format"))]
pub struct InvalidSignalSignature;

/// Validated external signal signature whose debug output redacts its contents.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SignalSignature(String);

impl TryFrom<String> for SignalSignature {
    type Error = InvalidSignalSignature;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() == 64
            && value
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            Ok(Self(value))
        } else {
            Err(InvalidSignalSignature)
        }
    }
}

impl From<SignalSignature> for String {
    fn from(value: SignalSignature) -> Self {
        value.0
    }
}

impl SignalSignature {
    /// Borrows the validated wire value.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SignalSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignalSignature([redacted])")
    }
}

/// An external signal timestamp was not a canonical signed integer string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("invalid signal timestamp format"))]
pub struct InvalidSignalTimestamp;

/// Validated canonical Unix timestamp expressed as decimal seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SignalTimestamp(String);

impl TryFrom<String> for SignalTimestamp {
    type Error = InvalidSignalTimestamp;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.parse::<i64>().is_ok_and(|n| n.to_string() == value) {
            Ok(Self(value))
        } else {
            Err(InvalidSignalTimestamp)
        }
    }
}

impl From<SignalTimestamp> for String {
    fn from(value: SignalTimestamp) -> Self {
        value.0
    }
}

impl SignalTimestamp {
    /// Borrows the validated wire value.
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// Returns the validated timestamp as Unix seconds.
    pub fn unix_seconds(&self) -> i64 {
        self.0.parse().expect("validated timestamp")
    }
}

/// Signed external request envelope with body and signature redacted in debug output.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedSignal {
    pub source_id: ExternalSourceId,
    pub timestamp: SignalTimestamp,
    pub request_uuid: SelfregRequestUuid,
    pub body: String,
    pub signature: SignalSignature,
}

impl fmt::Debug for SignedSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedSignal")
            .field("source_id", &self.source_id)
            .field("request_uuid", &self.request_uuid)
            .finish_non_exhaustive()
    }
}

/// Submits a signed external signal to start a focus task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalStartRequest(pub SignedSignal);

impl CoreRequest for SignalStartRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::SignalStart;
}

/// Submits a signed external signal to reserve a focus activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalReserveRequest(pub SignedSignal);

impl CoreRequest for SignalReserveRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::SignalReserve;
}

/// Submits a signed external signal to advance a reservation stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalImmediateRequest(pub SignedSignal);

impl CoreRequest for SignalImmediateRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::SignalImmediate;
}

/// Submits a signed external report about a focus activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalReportRequest(pub SignedSignal);

impl CoreRequest for SignalReportRequest {
    type Response = FocusReportResponse;
    const OP: Op = Op::SignalReport;
}

/// Submits signed external evidence for a policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalPolicyEvidenceRequest(pub SignedSignal);

impl CoreRequest for SignalPolicyEvidenceRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::SignalPolicyEvidence;
}

/// Submits a signed external source heartbeat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalHeartbeatRequest(pub SignedSignal);

impl CoreRequest for SignalHeartbeatRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::SignalHeartbeat;
}

/// Satisfied or unsatisfied result suggested by an external source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalPolicySuggestion {
    Satisfied,
    Unsatisfied,
}

/// Authenticated external signal body for a permitted self-regulation operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExternalSignal {
    Start {
        source_id: ExternalSourceId,
        request_uuid: SelfregRequestUuid,
        expected_version: SelfregVersion,
        object: ProtocolObjectId,
        at: i64,
        evidence: ExternalObservation,
        goal: Option<String>,
        unit_type: Option<String>,
    },
    Reserve {
        source_id: ExternalSourceId,
        request_uuid: SelfregRequestUuid,
        expected_version: SelfregVersion,
        object: ProtocolObjectId,
        at: i64,
        evidence: ExternalObservation,
        count: Option<NonZeroU32>,
        stage: Option<u32>,
    },
    Immediate {
        source_id: ExternalSourceId,
        request_uuid: SelfregRequestUuid,
        expected_version: SelfregVersion,
        object: ProtocolObjectId,
        at: i64,
        evidence: ExternalObservation,
        generation: ChainGeneration,
        stage: u32,
    },
    Report {
        source_id: ExternalSourceId,
        request_uuid: SelfregRequestUuid,
        expected_version: SelfregVersion,
        object: ProtocolObjectId,
        at: i64,
        evidence: ExternalObservation,
        target: FocusActivityRef,
    },
    PolicyEvidence {
        source_id: ExternalSourceId,
        request_uuid: SelfregRequestUuid,
        expected_version: SelfregVersion,
        object: ProtocolObjectId,
        at: i64,
        evidence: ExternalObservation,
        logical_day: Option<SelfregLogicalDay>,
        anchor: Option<String>,
        suggestion: ExternalPolicySuggestion,
    },
    Heartbeat {
        source_id: ExternalSourceId,
        request_uuid: SelfregRequestUuid,
        expected_version: SelfregVersion,
        #[serde(default)]
        object: Option<()>,
        at: i64,
        evidence: ExternalObservation,
    },
}

impl ExternalSignal {
    /// Returns the operation kind used to authorize this signal.
    pub const fn signal_kind(&self) -> ExternalSignalKind {
        match self {
            Self::Start { .. } => ExternalSignalKind::Start,
            Self::Reserve { .. } => ExternalSignalKind::Reserve,
            Self::Immediate { .. } => ExternalSignalKind::Immediate,
            Self::Report { .. } => ExternalSignalKind::Report,
            Self::PolicyEvidence { .. } => ExternalSignalKind::PolicyEvidence,
            Self::Heartbeat { .. } => ExternalSignalKind::Heartbeat,
        }
    }
}
