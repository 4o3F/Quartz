//! Focus chain definitions, activity state, precedents, and operations.
//!
//! Request / response pairs following the unknown-field policy documented in [`super`]:
//!
//! - [`FocusTaskSpec`] / [`FocusTaskSpecView`].
//! - [`FocusMonitorCondition`] / [`FocusMonitorConditionView`].
//! - [`FocusMonitorSettings`] / [`FocusMonitorSettingsView`].
//! - [`FocusGroupRequirement`] / [`FocusGroupRequirementView`].
//! - [`FocusLevelRequirements`] / [`FocusLevelRequirementsView`].
//! - [`FocusHierarchy`] / [`FocusHierarchyView`].
//! - [`FocusChainDefinition`] / [`FocusChainDefinitionView`].
//! - [`FocusReservationStage`] / [`FocusReservationStageView`].
//! - [`FocusReservationDefinition`] / [`FocusReservationDefinitionView`].
//! - [`FocusDefinition`] / [`FocusDefinitionView`].
//! - [`FocusSuspectRef`] / [`FocusSuspectRefView`].

use super::common::{
    ChainGeneration, IncompleteHistoryChoice, PrecedentId, ProtocolObjectId, SelfregCondition,
    SelfregEventId, SelfregEvidence, SelfregEvidenceView, SelfregHistoryResponse,
    SelfregPreviewToken, SelfregReceipt, SelfregRequestUuid, SelfregRuleReferenceView,
    SelfregVersion,
};
use crate::{Op, client_request::CoreRequest, rules::RuleMatch};
use serde::{Deserialize, Serialize};
use snafu::Snafu;
use std::{
    fmt,
    num::{NonZeroU32, NonZeroU64},
};

/// Number of history days examined by a focus precedent preview.
pub const FOCUS_PREVIEW_DAYS: u32 = 30;

/// A self-regulation text value was empty or contained only whitespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("invalid selfreg text"))]
pub struct InvalidSelfregText;

/// Nonblank precedent text whose debug output redacts its contents.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PrecedentText(String);

impl TryFrom<String> for PrecedentText {
    type Error = InvalidSelfregText;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.trim().is_empty() {
            Err(InvalidSelfregText)
        } else {
            Ok(Self(value))
        }
    }
}

impl From<PrecedentText> for String {
    fn from(value: PrecedentText) -> Self {
        value.0
    }
}

impl PrecedentText {
    /// Borrows the validated precedent text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PrecedentText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PrecedentText([redacted])")
    }
}

pub use quartz_types::Observability as FocusObservability;

pub use quartz_types::StageSignal as FocusStageSignal;

/// Archive selection for listing focus chains or policies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusArchiveFilter {
    Active,
    Archived,
    All,
}

/// Scope in which an allowed distraction precedent applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrecedentScope {
    Title,
    Document,
    Website,
    Application,
    Category,
    TextOnly,
}

/// Requested fixed-duration or open-ended focus task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FocusTaskSpec {
    Fixed { duration_ms: NonZeroU64 },
    Open {},
}

/// Requested condition that makes a focus activity suspect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FocusMonitorCondition {
    Distraction {},
    Locked { after_ms: u64 },
    Away { after_ms: u64 },
}

/// Requested monitor version, grace period, and suspect conditions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusMonitorSettings {
    pub version: u32,
    pub grace_ms: NonZeroU64,
    pub conditions: Vec<FocusMonitorCondition>,
}

/// Requested completion requirement for a focus hierarchy group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FocusGroupRequirement {
    ReservationAfterUnits {
        positions: Vec<NonZeroU64>,
    },
    UnitTypeTarget {
        unit_type: String,
        count: NonZeroU64,
    },
}

/// Requested group requirements at one focus hierarchy level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusLevelRequirements {
    pub level: NonZeroU32,
    pub requirements: Vec<FocusGroupRequirement>,
}

/// Requested hierarchy arities and requirements for a focus chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusHierarchy {
    pub version: u32,
    pub arities: Vec<NonZeroU32>,
    pub requirements: Vec<FocusLevelRequirements>,
}

/// Requested focus chain configuration, including task, hierarchy, and monitoring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusChainDefinition {
    pub version: u32,
    pub id: ProtocolObjectId,
    pub name: String,
    pub marker: String,
    pub task: FocusTaskSpec,
    pub observability: FocusObservability,
    pub default_unit_type: Option<String>,
    pub hierarchy: Option<FocusHierarchy>,
    pub monitor: FocusMonitorSettings,
}

/// Requested signal and time window for a reservation stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusReservationStage {
    pub signal: FocusStageSignal,
    pub within_ms: Option<NonZeroU64>,
}

/// Requested sequence of reservation stages targeting a focus chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusReservationDefinition {
    pub version: u32,
    pub id: ProtocolObjectId,
    pub target_chain: ProtocolObjectId,
    pub stages: Vec<FocusReservationStage>,
    pub per_count_ms: Option<NonZeroU64>,
}

/// Requested definition of a focus chain or reservation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FocusDefinition {
    Chain {
        definition: FocusChainDefinition,
    },
    Reservation {
        definition: FocusReservationDefinition,
    },
}

/// Optional continuous and cumulative duration limits for a precedent rule.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrecedentCaps {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuous_ms: Option<NonZeroU64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cumulative_ms: Option<NonZeroU64>,
}

/// Requested machine rule generated for an allowed distraction precedent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrecedentMachineRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<PrecedentCaps>,
    pub id: String,
    pub label: String,
    pub priority: Option<i32>,
    pub mode: RuleMatch,
    pub when: Vec<SelfregCondition>,
}

/// Requested creation or reuse of an allowed distraction precedent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PrecedentChoice {
    New {
        id: PrecedentId,
        text: PrecedentText,
        machine_condition: Option<PrecedentMachineRule>,
    },
    Existing {
        id: PrecedentId,
    },
}

/// Requested reference to an active focus task or reservation stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FocusActivityRef {
    Task {
        object: ProtocolObjectId,
        generation: ChainGeneration,
        session_uuid: SelfregRequestUuid,
    },
    Reservation {
        object: ProtocolObjectId,
        generation: ChainGeneration,
        stage: u32,
    },
}

/// Requested reference to a suspect event in a focus chain generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusSuspectRef {
    pub object: ProtocolObjectId,
    pub generation: ChainGeneration,
    pub event_id: SelfregEventId,
}

/// Response representation of a fixed-duration or open-ended focus task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusTaskSpecView {
    Fixed { duration_ms: NonZeroU64 },
    Open,
}

/// Response representation of a focus monitor condition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusMonitorConditionView {
    Distraction,
    Locked { after_ms: u64 },
    Away { after_ms: u64 },
}

/// Response representation of focus monitor settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusMonitorSettingsView {
    pub version: u32,
    pub grace_ms: NonZeroU64,
    pub conditions: Vec<FocusMonitorConditionView>,
}

/// Response representation of a focus hierarchy group requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusGroupRequirementView {
    ReservationAfterUnits {
        positions: Vec<NonZeroU64>,
    },
    UnitTypeTarget {
        unit_type: String,
        count: NonZeroU64,
    },
}

/// Response representation of requirements at one focus hierarchy level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusLevelRequirementsView {
    pub level: NonZeroU32,
    pub requirements: Vec<FocusGroupRequirementView>,
}

/// Response representation of focus hierarchy arities and requirements.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusHierarchyView {
    pub version: u32,
    pub arities: Vec<NonZeroU32>,
    pub requirements: Vec<FocusLevelRequirementsView>,
}

/// Response representation of a focus chain configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusChainDefinitionView {
    pub version: u32,
    pub id: ProtocolObjectId,
    pub name: String,
    pub marker: String,
    pub task: FocusTaskSpecView,
    pub observability: FocusObservability,
    pub default_unit_type: Option<String>,
    pub hierarchy: Option<FocusHierarchyView>,
    pub monitor: FocusMonitorSettingsView,
}

/// Response representation of a focus reservation stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusReservationStageView {
    pub signal: FocusStageSignal,
    pub within_ms: Option<NonZeroU64>,
}

/// Response representation of a focus reservation configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusReservationDefinitionView {
    pub version: u32,
    pub id: ProtocolObjectId,
    pub target_chain: ProtocolObjectId,
    pub stages: Vec<FocusReservationStageView>,
    pub per_count_ms: Option<NonZeroU64>,
}

/// Response representation of a focus chain or reservation definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusDefinitionView {
    Chain {
        definition: FocusChainDefinitionView,
    },
    Reservation {
        definition: FocusReservationDefinitionView,
    },
}

/// Response reference to a suspect event in a focus chain generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusSuspectRefView {
    pub object: ProtocolObjectId,
    pub generation: ChainGeneration,
    pub event_id: SelfregEventId,
}

impl Default for FocusMonitorSettings {
    fn default() -> Self {
        Self {
            version: 1,
            grace_ms: NonZeroU64::new(15_000).expect("positive grace"),
            conditions: vec![
                FocusMonitorCondition::Distraction {},
                FocusMonitorCondition::Locked { after_ms: 300_000 },
                FocusMonitorCondition::Away { after_ms: 300_000 },
            ],
        }
    }
}

/// Current focus task session, timing, goal, and unit type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusTaskState {
    pub session_uuid: SelfregRequestUuid,
    pub started_at: i64,
    pub deadline: Option<i64>,
    pub goal: Option<String>,
    pub unit_type: Option<String>,
    pub task: FocusTaskSpecView,
}

/// Current focus reservation stage, count, and deadline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusReservationState {
    pub issued_by: SelfregRequestUuid,
    pub generation: ChainGeneration,
    pub stage: u32,
    pub deadline: Option<i64>,
    pub count: Option<NonZeroU32>,
}

/// Active focus task or reservation awaiting judgment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusActivity {
    Task { task: FocusTaskState },
    Reservation { reservation: FocusReservationState },
}

/// Current phase of a focus chain or reservation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusPhase {
    Ready,
    Running { task: FocusTaskState },
    Waiting { reservation: FocusReservationState },
    AwaitingJudgment { active: FocusActivity },
}

/// Pending focus judgment with its evidence and optional observation summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusPendingSuspect {
    pub target: FocusSuspectRefView,
    pub evidence: SelfregEvidenceView,
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<FocusEventSummary>,
}

/// Optional task timing and trigger details for a suspect focus event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusEventSummary {
    /// One-based minute at the observation start, relative to the active task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_elapsed_minute: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<FocusEventTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grace_ms: Option<u64>,
}

/// Observed domain, application, title, or external source that triggered suspicion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusEventTrigger {
    Domain { host: String },
    Application { name: String },
    Title { title: String },
    External { name: String },
}

/// Stored allowed distraction precedent and its reuse information.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusPrecedent {
    pub id: PrecedentId,
    pub text: String,
    pub machine_condition: Option<SelfregRuleReferenceView>,
    pub reuse_count: u64,
    pub generation: ChainGeneration,
}

/// Completed and required units for a focus group requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusRequirementProgress {
    pub requirement: FocusGroupRequirementView,
    pub completed: u64,
    pub required: u64,
}

/// Position and requirement progress at one focus hierarchy level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusLevelProgress {
    pub level: NonZeroU32,
    pub group: u64,
    pub position: u64,
    pub arity: NonZeroU32,
    pub requirements: Vec<FocusRequirementProgress>,
}

/// Focus definition and its current activity, judgments, precedents, and hierarchy progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusObjectState {
    #[serde(default)]
    pub requires_confirmation: bool,
    pub definition: FocusDefinitionView,
    pub generation: ChainGeneration,
    pub node_number: u64,
    pub phase: FocusPhase,
    pub archived: bool,
    pub pending: Vec<FocusPendingSuspect>,
    pub precedents: Vec<FocusPrecedent>,
    pub hierarchy: Vec<FocusLevelProgress>,
    pub history_complete: bool,
}

/// Page of focus chain states and the corresponding state version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusChainsResponse {
    pub chains: Vec<FocusObjectState>,
    pub next: Option<ProtocolObjectId>,
    pub version: SelfregVersion,
}

/// State of one focus object and the corresponding state version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusGetResponse {
    pub state: FocusObjectState,
    pub version: SelfregVersion,
}

/// Receipt and suspect reference created by a focus report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusReportResponse {
    pub receipt: SelfregReceipt,
    pub suspect: FocusSuspectRefView,
}

/// Evidence sample and matching duration from a precedent preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusPreviewSample {
    pub evidence: SelfregEvidenceView,
    pub duration_ms: u64,
}

/// Preview token and historical matches for allowing a focus distraction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusPreviewAllowResponse {
    pub token: SelfregPreviewToken,
    pub version: SelfregVersion,
    pub generation: ChainGeneration,
    pub text: String,
    pub scope: PrecedentScope,
    pub days: u32,
    pub matched_duration_ms: u64,
    #[serde(default)]
    pub capped_duration_ms: u64,
    pub matched_tasks: u64,
    #[serde(default)]
    pub matched_segments: u64,
    pub missing_facts: u64,
    pub applications: Vec<String>,
    pub domains: Vec<String>,
    #[serde(default)]
    pub application_summaries: Vec<PrecedentEntitySummary>,
    #[serde(default)]
    pub domain_summaries: Vec<PrecedentEntitySummary>,
    pub samples: Vec<FocusPreviewSample>,
    pub truncated: bool,
}

/// Matching duration and segment count for one application or domain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrecedentEntitySummary {
    pub name: String,
    pub duration_ms: u64,
    pub segments: u64,
    pub explicitly_mentioned: bool,
}

/// Lists focus chains with optional archive selection and pagination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusChainsRequest {
    pub archived: Option<FocusArchiveFilter>,
    pub after: Option<ProtocolObjectId>,
    pub limit: Option<NonZeroU32>,
}

impl CoreRequest for FocusChainsRequest {
    type Response = FocusChainsResponse;
    const OP: Op = Op::FocusChains;
}

/// Reads the state of one focus object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusGetRequest {
    pub object: ProtocolObjectId,
}

impl CoreRequest for FocusGetRequest {
    type Response = FocusGetResponse;
    const OP: Op = Op::FocusGet;
}

/// Reads a page of focus event history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusHistoryRequest {
    pub object: Option<ProtocolObjectId>,
    pub after: Option<SelfregEventId>,
    pub limit: Option<NonZeroU32>,
}

impl CoreRequest for FocusHistoryRequest {
    type Response = SelfregHistoryResponse;
    const OP: Op = Op::FocusHistory;
}

/// Saves a focus chain and its optional reservation together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusSaveChainRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub chain: FocusChainDefinition,
    pub booking: Option<FocusReservationDefinition>,
    pub archive_booking: Option<ProtocolObjectId>,
}

impl CoreRequest for FocusSaveChainRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusSaveChain;
}

/// Creates a focus chain or reservation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusCreateRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub definition: FocusDefinition,
}

impl CoreRequest for FocusCreateRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusCreate;
}

/// Updates a focus chain or reservation definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusUpdateRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub definition: FocusDefinition,
}

impl CoreRequest for FocusUpdateRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusUpdate;
}

/// Archives a focus object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusArchiveRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
}

impl CoreRequest for FocusArchiveRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusArchive;
}

/// Starts a focus task with an optional goal and unit type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusStartRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
    pub goal: Option<String>,
    pub unit_type: Option<String>,
    pub history_choice: Option<IncompleteHistoryChoice>,
}

impl CoreRequest for FocusStartRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusStart;
}

/// Starts a focus reservation at the requested stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusReserveRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
    pub count: Option<NonZeroU32>,
    pub stage: Option<u32>,
}

impl CoreRequest for FocusReserveRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusReserve;
}

/// Advances a reservation stage using an immediate signal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusImmediateRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
    pub generation: ChainGeneration,
    pub stage: u32,
}

impl CoreRequest for FocusImmediateRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusImmediate;
}

/// Completes the referenced focus activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusCompleteRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub target: FocusActivityRef,
}

impl CoreRequest for FocusCompleteRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusComplete;
}

/// Abandons the referenced focus activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusAbandonRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub target: FocusActivityRef,
    /// Preserves the action source when the tray opens the UI confirmation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tray_confirmation: bool,
}

impl CoreRequest for FocusAbandonRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusAbandon;
}

/// Reports a suspect focus activity with explanation and evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusReportRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub target: FocusActivityRef,
    pub explanation: Option<String>,
    pub evidence: Option<SelfregEvidence>,
}

impl CoreRequest for FocusReportRequest {
    type Response = FocusReportResponse;
    const OP: Op = Op::FocusReport;
}

/// Judges a suspect focus event as a failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusJudgeFailRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub suspect: FocusSuspectRef,
}

impl CoreRequest for FocusJudgeFailRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusJudgeFail;
}

/// Previews a precedent for allowing a suspect focus event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusPreviewAllowRequest {
    pub expected_version: SelfregVersion,
    pub suspect: FocusSuspectRef,
    pub precedent: PrecedentChoice,
    pub scope: PrecedentScope,
}

impl CoreRequest for FocusPreviewAllowRequest {
    type Response = FocusPreviewAllowResponse;
    const OP: Op = Op::FocusPreviewAllow;
}

/// Allows a suspect focus event using a new or existing precedent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusJudgeAllowRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub suspect: FocusSuspectRef,
    pub precedent: PrecedentChoice,
    pub scope: PrecedentScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_token: Option<SelfregPreviewToken>,
}

impl CoreRequest for FocusJudgeAllowRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusJudgeAllow;
}

/// Selects a pending judgment by numeric event, notification UUID, or list order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FocusEvidenceTarget {
    Suspect {
        suspect: FocusSuspectRef,
    },
    Pending {
        object: ProtocolObjectId,
        generation: ChainGeneration,
        event_uuid: SelfregRequestUuid,
    },
    PendingList {},
}

/// Reads the evidence and state needed for one pending judgment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusEvidenceRequest {
    pub target: FocusEvidenceTarget,
}
impl CoreRequest for FocusEvidenceRequest {
    type Response = FocusEvidenceResponse;
    const OP: Op = Op::FocusEvidence;
}

/// Origin displayed alongside adjudication evidence.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusEvidenceSource {
    User,
    Monitor,
    External { name: Option<String> },
}
impl std::fmt::Debug for FocusEvidenceSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::User => f.write_str("User"),
            Self::Monitor => f.write_str("Monitor"),
            Self::External { .. } => f.write_str("External([redacted])"),
        }
    }
}

/// Aggregated evidence and the available inputs for precedent scope selection.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusEvidence {
    pub title: Option<String>,
    pub document: Option<String>,
    pub application_identity: Option<String>,
    pub category: Option<crate::Uuid>,
    pub application: Option<String>,
    pub domain: Option<String>,
    pub duration_ms: u64,
    pub source: FocusEvidenceSource,
    pub deleted: bool,
    pub incomplete: bool,
}
impl std::fmt::Debug for FocusEvidence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FocusEvidence")
            .field("duration_ms", &self.duration_ms)
            .field("source", &self.source)
            .field("deleted", &self.deleted)
            .field("incomplete", &self.incomplete)
            .finish_non_exhaustive()
    }
}

/// State and evidence read for one pending judgment.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusEvidenceLoaded {
    pub state: FocusObjectState,
    pub version: SelfregVersion,
    pub pending: FocusPendingSuspect,
    pub evidence: FocusEvidence,
}
impl std::fmt::Debug for FocusEvidenceLoaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FocusEvidenceLoaded")
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// An absent item means the target has already been handled or is no longer pending.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusEvidenceResponse {
    pub loaded: Option<FocusEvidenceLoaded>,
}
