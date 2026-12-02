use crate::{
    InstanceId, Op, ParseUuidError, RuleField, RuleOperator, Uuid, client_request::CoreRequest,
    rules::RuleMatch, topic::LocalDate,
};
use serde::{Deserialize, Serialize};
use snafu::Snafu;
use std::{
    fmt,
    num::{NonZeroU32, NonZeroU64},
    str::FromStr,
};

macro_rules! uuid_id {
    ($($name:ident),+ $(,)?) => {$ (
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub Uuid);
        impl FromStr for $name { type Err=ParseUuidError; fn from_str(value:&str)->Result<Self,Self::Err>{value.parse().map(Self)} }
        impl fmt::Display for $name { fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result { self.0.fmt(f) } }
    )+};
}
uuid_id!(
    ProtocolObjectId,
    ExternalSourceId,
    SelfregRequestUuid,
    PrecedentId
);
macro_rules! counter {
    ($($name:ident),+ $(,)?) => {$ (
        #[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)] pub struct $name(pub u64);
    )+};
}
counter!(
    SelfregVersion,
    SelfregEventId,
    ChainGeneration,
    ExternalSourceGeneration
);
pub const SELFREG_CREATE_VERSION: SelfregVersion = SelfregVersion(0);
pub const FOCUS_PREVIEW_DAYS: u32 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("invalid selfreg text"))]
pub struct InvalidSelfregText;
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
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for PrecedentText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PrecedentText([redacted])")
    }
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SelfregPreviewToken(pub String);
impl fmt::Debug for SelfregPreviewToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SelfregPreviewToken([redacted])")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusObservability {
    OnComputer,
    OffComputer,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusStageSignal {
    Immediate,
    StartTask,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusArchiveFilter {
    Active,
    Archived,
    All,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncompleteHistoryChoice {
    KeepUnknown,
    StartNewGeneration,
}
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyKind {
    Passive,
    SemiPassive,
    Active,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyCheckResult {
    Satisfied,
    Unsatisfied,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserConfirmation {
    Confirmed,
}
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelfregFactKind {
    Foreground,
    Availability,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FocusTaskSpec {
    Fixed { duration_ms: NonZeroU64 },
    Open {},
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FocusMonitorCondition {
    Distraction {},
    Locked { after_ms: u64 },
    Away { after_ms: u64 },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusMonitorSettings {
    pub version: u32,
    pub grace_ms: NonZeroU64,
    pub conditions: Vec<FocusMonitorCondition>,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusLevelRequirements {
    pub level: NonZeroU32,
    pub requirements: Vec<FocusGroupRequirement>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusHierarchy {
    pub version: u32,
    pub arities: Vec<NonZeroU32>,
    pub requirements: Vec<FocusLevelRequirements>,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusReservationStage {
    pub signal: FocusStageSignal,
    pub within_ms: Option<NonZeroU64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusReservationDefinition {
    pub version: u32,
    pub id: ProtocolObjectId,
    pub target_chain: ProtocolObjectId,
    pub stages: Vec<FocusReservationStage>,
    pub per_count_ms: Option<NonZeroU64>,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfregRuleReference {
    pub full_name: String,
    pub version: NonZeroU32,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PolicyEvaluationMode {
    Manual {},
    Automatic { check: SelfregRuleReference },
    AutomaticSuggestion { check: SelfregRuleReference },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyDefinition {
    pub version: u32,
    pub id: ProtocolObjectId,
    pub name: String,
    pub description: String,
    pub kind: PolicyKind,
    pub evaluation: PolicyEvaluationMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strengthenable: Option<String>,
}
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrecedentCaps {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuous_ms: Option<NonZeroU64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cumulative_ms: Option<NonZeroU64>,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusSuspectRef {
    pub object: ProtocolObjectId,
    pub generation: ChainGeneration,
    pub event_id: SelfregEventId,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfregLogicalDay {
    pub date: LocalDate,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExternalObservation {
    None {},
    Present {},
    Absent {},
    Count { value: u32 },
    Duration { duration_ms: u64 },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SelfregEvidence {
    None {},
    Facts {
        fact_kind: SelfregFactKind,
        first: u64,
        last: u64,
    },
    External {
        source_id: ExternalSourceId,
        observation: ExternalObservation,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalSourceScope {
    pub kinds: Vec<ExternalSignalKind>,
    pub objects: Vec<ProtocolObjectId>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalSourceRate {
    pub max_requests: NonZeroU32,
    pub window_seconds: NonZeroU32,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusTaskSpecView {
    Fixed { duration_ms: NonZeroU64 },
    Open,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusMonitorConditionView {
    Distraction,
    Locked { after_ms: u64 },
    Away { after_ms: u64 },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusMonitorSettingsView {
    pub version: u32,
    pub grace_ms: NonZeroU64,
    pub conditions: Vec<FocusMonitorConditionView>,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusLevelRequirementsView {
    pub level: NonZeroU32,
    pub requirements: Vec<FocusGroupRequirementView>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusHierarchyView {
    pub version: u32,
    pub arities: Vec<NonZeroU32>,
    pub requirements: Vec<FocusLevelRequirementsView>,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusReservationStageView {
    pub signal: FocusStageSignal,
    pub within_ms: Option<NonZeroU64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusReservationDefinitionView {
    pub version: u32,
    pub id: ProtocolObjectId,
    pub target_chain: ProtocolObjectId,
    pub stages: Vec<FocusReservationStageView>,
    pub per_count_ms: Option<NonZeroU64>,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct SelfregRuleReferenceView {
    pub full_name: String,
    pub version: NonZeroU32,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PolicyEvaluationModeView {
    Manual,
    Automatic { check: SelfregRuleReferenceView },
    AutomaticSuggestion { check: SelfregRuleReferenceView },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PolicyDefinitionView {
    pub version: u32,
    pub id: ProtocolObjectId,
    pub name: String,
    pub description: String,
    pub kind: PolicyKind,
    pub evaluation: PolicyEvaluationModeView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strengthenable: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct SelfregConditionView {
    pub field: RuleField,
    pub op: RuleOperator,
    pub value: String,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub negate: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PrecedentMachineRuleView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<PrecedentCaps>,
    pub id: String,
    pub label: String,
    pub priority: Option<i32>,
    pub mode: RuleMatch,
    pub when: Vec<SelfregConditionView>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PrecedentChoiceView {
    New {
        id: PrecedentId,
        text: PrecedentText,
        machine_condition: Option<PrecedentMachineRuleView>,
    },
    Existing {
        id: PrecedentId,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusActivityRefView {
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusSuspectRefView {
    pub object: ProtocolObjectId,
    pub generation: ChainGeneration,
    pub event_id: SelfregEventId,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct SelfregLogicalDayView {
    pub date: LocalDate,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExternalObservationView {
    None,
    Present,
    Absent,
    Count { value: u32 },
    Duration { duration_ms: u64 },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SelfregEvidenceView {
    None,
    Deleted,
    Facts {
        fact_kind: SelfregFactKind,
        first: u64,
        last: u64,
    },
    External {
        source_id: ExternalSourceId,
        observation: ExternalObservationView,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct ExternalSourceScopeView {
    pub kinds: Vec<ExternalSignalKind>,
    pub objects: Vec<ProtocolObjectId>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct ExternalSourceRateView {
    pub max_requests: NonZeroU32,
    pub window_seconds: NonZeroU32,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct SelfregReceipt {
    pub request_uuid: SelfregRequestUuid,
    pub event_ids: Vec<SelfregEventId>,
    pub state_version: SelfregVersion,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct SelfregHistoryResponse {
    pub events: Vec<SelfregEventRecord>,
    pub next: Option<SelfregEventId>,
    pub version: SelfregVersion,
    pub history_complete: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusTaskState {
    pub session_uuid: SelfregRequestUuid,
    pub started_at: i64,
    pub deadline: Option<i64>,
    pub goal: Option<String>,
    pub unit_type: Option<String>,
    pub task: FocusTaskSpecView,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusReservationState {
    pub issued_by: SelfregRequestUuid,
    pub generation: ChainGeneration,
    pub stage: u32,
    pub deadline: Option<i64>,
    pub count: Option<NonZeroU32>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusActivity {
    Task { task: FocusTaskState },
    Reservation { reservation: FocusReservationState },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusPhase {
    Ready,
    Running { task: FocusTaskState },
    Waiting { reservation: FocusReservationState },
    AwaitingJudgment { active: FocusActivity },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusPendingSuspect {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<FocusEventSummary>,
    pub target: FocusSuspectRefView,
    pub evidence: SelfregEvidenceView,
    pub at: i64,
}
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusEventTrigger {
    Domain { host: String },
    Application { name: String },
    Title { title: String },
    External { name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusPrecedent {
    pub id: PrecedentId,
    pub text: String,
    pub machine_condition: Option<SelfregRuleReferenceView>,
    pub reuse_count: u64,
    pub generation: ChainGeneration,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusRequirementProgress {
    pub requirement: FocusGroupRequirementView,
    pub completed: u64,
    pub required: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusLevelProgress {
    pub level: NonZeroU32,
    pub group: u64,
    pub position: u64,
    pub arity: NonZeroU32,
    pub requirements: Vec<FocusRequirementProgress>,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusChainsResponse {
    pub chains: Vec<FocusObjectState>,
    pub next: Option<ProtocolObjectId>,
    pub version: SelfregVersion,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusGetResponse {
    pub state: FocusObjectState,
    pub version: SelfregVersion,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusReportResponse {
    pub receipt: SelfregReceipt,
    pub suspect: FocusSuspectRefView,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct FocusPreviewSample {
    pub evidence: SelfregEvidenceView,
    pub duration_ms: u64,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrecedentEntitySummary {
    pub name: String,
    pub duration_ms: u64,
    pub segments: u64,
    pub explicitly_mentioned: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PolicyState {
    pub definition: PolicyDefinitionView,
    pub configuration_version: u64,
    pub generation: u64,
    pub parent: Option<ProtocolObjectId>,
    pub lit: bool,
    pub archived: bool,
    pub internalized_days: u64,
    #[serde(default)]
    pub strength: u64,
    #[serde(default)]
    pub last_strengthened: Option<String>,
    #[serde(default)]
    pub frozen_ranges: Vec<PolicyFrozenRange>,
    #[serde(default)]
    pub latest_satisfied: bool,
    #[serde(default)]
    pub group: Option<PolicyGroupView>,
    #[serde(default)]
    pub member_of: Option<ProtocolObjectId>,
    #[serde(default)]
    pub failed: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyFrozenRange {
    pub generation: u64,
    pub from: String,
    pub until: String,
    pub reason: String,
    pub ended_early: bool,
}
impl PolicyState {
    pub fn frozen_on(&self, date: &str) -> bool {
        self.frozen_ranges
            .iter()
            .any(|range| range.from.as_str() <= date && date <= range.until.as_str())
    }
    pub fn thaw_on(&self, date: &str) -> bool {
        self.frozen_ranges.iter().any(|range| {
            range.generation == self.generation
                && range
                    .until
                    .parse::<jiff::civil::Date>()
                    .ok()
                    .and_then(|until| until.tomorrow().ok())
                    .is_some_and(|next| next.to_string() == date)
        }) && !self.frozen_on(date)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PolicyLibraryResponse {
    pub policies: Vec<PolicyState>,
    pub next: Option<ProtocolObjectId>,
    pub version: SelfregVersion,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PolicyTreeRow {
    pub policy: PolicyState,
    pub depth: u32,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PolicyTreeResponse {
    pub nodes: Vec<PolicyTreeRow>,
    pub lit_today: bool,
    pub logical_day: SelfregLogicalDayView,
    pub version: SelfregVersion,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PolicyPreviewExtinguishResponse {
    pub token: SelfregPreviewToken,
    pub policies: Vec<ProtocolObjectId>,
    pub version: SelfregVersion,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PolicyCheckEvidence {
    pub first_fact: Option<u64>,
    pub last_fact: Option<u64>,
    pub duration_ms: u64,
    pub active_time: Option<i64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PolicySuggestion {
    pub policy: ProtocolObjectId,
    pub configuration_version: u64,
    pub check: Option<SelfregRuleReferenceView>,
    pub logical_day: SelfregLogicalDayView,
    pub result: PolicyCheckResult,
    pub evidence: PolicyCheckEvidence,
    pub unknown: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PolicyEvaluateResponse {
    pub suggestions: Vec<PolicySuggestion>,
    pub next: Option<ProtocolObjectId>,
    pub version: SelfregVersion,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PolicyReviewEntry {
    #[serde(default)]
    pub strength_reset: bool,
    pub policy: PolicyState,
    pub result: PolicyCheckResult,
    pub suggestions: Vec<PolicySuggestion>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct PolicyReviewResponse {
    pub logical_day: SelfregLogicalDayView,
    pub policies: Vec<PolicyReviewEntry>,
    pub version: SelfregVersion,
    pub history_complete: bool,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct SignalSourcesListResponse {
    pub sources: Vec<ExternalSource>,
    pub next: Option<ExternalSourceId>,
    pub version: SelfregVersion,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OneTimeSourceSecret(pub String);
impl fmt::Debug for OneTimeSourceSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OneTimeSourceSecret([redacted])")
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct SignalSourcesSecretResponse {
    pub source: ExternalSource,
    pub receipt: SelfregReceipt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<OneTimeSourceSecret>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct SignalSourcesUpdateResponse {
    pub source: ExternalSource,
    pub receipt: SelfregReceipt,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct SelfregFocusSummary {
    pub object: ProtocolObjectId,
    pub generation: ChainGeneration,
    pub node_number: u64,
    pub deadline: Option<i64>,
    pub pending_count: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub struct SelfregPolicySummary {
    pub object: ProtocolObjectId,
    pub internalized_days: u64,
    pub result: PolicyCheckResult,
}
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastFeedback {
    Handled,
    Expired,
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusGetRequest {
    pub object: ProtocolObjectId,
}
impl CoreRequest for FocusGetRequest {
    type Response = FocusGetResponse;
    const OP: Op = Op::FocusGet;
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusAbandonRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub target: FocusActivityRef,
}
impl CoreRequest for FocusAbandonRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::FocusAbandon;
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyLibraryRequest {
    pub archived: Option<FocusArchiveFilter>,
    pub after: Option<ProtocolObjectId>,
    pub limit: Option<NonZeroU32>,
}
impl CoreRequest for PolicyLibraryRequest {
    type Response = PolicyLibraryResponse;
    const OP: Op = Op::PolicyLibrary;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyTreeRequest {}
impl CoreRequest for PolicyTreeRequest {
    type Response = PolicyTreeResponse;
    const OP: Op = Op::PolicyTree;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyHistoryRequest {
    pub object: Option<ProtocolObjectId>,
    pub after: Option<SelfregEventId>,
    pub limit: Option<NonZeroU32>,
}
impl CoreRequest for PolicyHistoryRequest {
    type Response = SelfregHistoryResponse;
    const OP: Op = Op::PolicyHistory;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyReviewRequest {
    pub logical_day: SelfregLogicalDay,
}
impl CoreRequest for PolicyReviewRequest {
    type Response = PolicyReviewResponse;
    const OP: Op = Op::PolicyReview;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyCreateRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub definition: PolicyDefinition,
}
impl CoreRequest for PolicyCreateRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::PolicyCreate;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyUpdateRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub definition: PolicyDefinition,
}
impl CoreRequest for PolicyUpdateRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::PolicyUpdate;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyArchiveRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
}
impl CoreRequest for PolicyArchiveRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::PolicyArchive;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyLightRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
    pub parent: Option<ProtocolObjectId>,
    pub explanation: Option<String>,
}
impl CoreRequest for PolicyLightRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::PolicyLight;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyPreviewExtinguishRequest {
    pub object: ProtocolObjectId,
    pub expected_version: SelfregVersion,
}
impl CoreRequest for PolicyPreviewExtinguishRequest {
    type Response = PolicyPreviewExtinguishResponse;
    const OP: Op = Op::PolicyPreviewExtinguish;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyExtinguishRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
    pub preview_token: SelfregPreviewToken,
    pub confirmation: UserConfirmation,
}
impl CoreRequest for PolicyExtinguishRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::PolicyExtinguish;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyEvaluateRequest {
    pub logical_day: SelfregLogicalDay,
    pub after: Option<ProtocolObjectId>,
    pub limit: Option<NonZeroU32>,
}
impl CoreRequest for PolicyEvaluateRequest {
    type Response = PolicyEvaluateResponse;
    const OP: Op = Op::PolicyEvaluate;
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicySettlementTiming {
    #[default]
    CompletedDay,
    ManualEarly,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyUnmetAction {
    #[default]
    Keep,
    Extinguish,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicySettleRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
    pub logical_day: SelfregLogicalDay,
    pub result: PolicyCheckResult,
    pub confirmation: UserConfirmation,
    pub history_choice: Option<IncompleteHistoryChoice>,
    #[serde(default)]
    pub timing: PolicySettlementTiming,
    #[serde(default)]
    pub unmet_action: PolicyUnmetAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_token: Option<SelfregPreviewToken>,
}
impl CoreRequest for PolicySettleRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::PolicySettle;
}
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("invalid signal signature format"))]
pub struct InvalidSignalSignature;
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
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for SignalSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignalSignature([redacted])")
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("invalid signal timestamp format"))]
pub struct InvalidSignalTimestamp;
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
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn unix_seconds(&self) -> i64 {
        self.0.parse().expect("validated timestamp")
    }
}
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalStartRequest(pub SignedSignal);
impl CoreRequest for SignalStartRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::SignalStart;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalReserveRequest(pub SignedSignal);
impl CoreRequest for SignalReserveRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::SignalReserve;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalImmediateRequest(pub SignedSignal);
impl CoreRequest for SignalImmediateRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::SignalImmediate;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalReportRequest(pub SignedSignal);
impl CoreRequest for SignalReportRequest {
    type Response = FocusReportResponse;
    const OP: Op = Op::SignalReport;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalPolicyEvidenceRequest(pub SignedSignal);
impl CoreRequest for SignalPolicyEvidenceRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::SignalPolicyEvidence;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignalHeartbeatRequest(pub SignedSignal);
impl CoreRequest for SignalHeartbeatRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::SignalHeartbeat;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalPolicySuggestion {
    Satisfied,
    Unsatisfied,
}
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
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregEventPayload {
    pub version: u32,
    pub data: crate::JsonValue,
}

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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregEvidenceSegment {
    pub fact_id: u64,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    pub application_identity: Option<String>,
    pub domain: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyStrengthenRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
}
impl CoreRequest for PolicyStrengthenRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::PolicyStrengthen;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyFreezeRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
    pub from: LocalDate,
    pub until: LocalDate,
    pub reason: String,
}
impl CoreRequest for PolicyFreezeRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::PolicyFreeze;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyUnfreezeRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
}
impl CoreRequest for PolicyUnfreezeRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::PolicyUnfreeze;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyGroupView {
    pub tolerance: u64,
    pub members: Vec<PolicyState>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyGroupCreateRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
    pub name: String,
    pub members: Vec<ProtocolObjectId>,
    pub tolerance: u64,
    pub parent: Option<ProtocolObjectId>,
}
impl CoreRequest for PolicyGroupCreateRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::PolicyGroupCreate;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyGroupRelightMemberRequest {
    pub request_uuid: SelfregRequestUuid,
    pub expected_version: SelfregVersion,
    pub object: ProtocolObjectId,
    pub member: ProtocolObjectId,
}
impl CoreRequest for PolicyGroupRelightMemberRequest {
    type Response = SelfregReceipt;
    const OP: Op = Op::PolicyGroupRelightMember;
}
