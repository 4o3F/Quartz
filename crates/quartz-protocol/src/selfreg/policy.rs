//! Policy definitions, evaluation, review, and lifecycle operations.
//!
//! Request / response pairs following the unknown-field policy documented in [`super`]:
//!
//! - [`PolicyEvaluationMode`] / [`PolicyEvaluationModeView`].
//! - [`PolicyDefinition`] / [`PolicyDefinitionView`].

use super::{
    common::{
        IncompleteHistoryChoice, ProtocolObjectId, SelfregEventId, SelfregHistoryResponse,
        SelfregLogicalDay, SelfregLogicalDayView, SelfregPreviewToken, SelfregReceipt,
        SelfregRequestUuid, SelfregRuleReference, SelfregRuleReferenceView, SelfregVersion,
        UserConfirmation,
    },
    focus::FocusArchiveFilter,
};
use crate::{Op, client_request::CoreRequest, topic::LocalDate};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

/// Whether a policy is passive, semi-passive, or active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyKind {
    Passive,
    SemiPassive,
    Active,
}

/// Outcome of checking whether a policy was satisfied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyCheckResult {
    Satisfied,
    Unsatisfied,
    Unknown,
}

/// Requested manual or rule-based policy evaluation mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PolicyEvaluationMode {
    Manual {},
    Automatic { check: SelfregRuleReference },
    AutomaticSuggestion { check: SelfregRuleReference },
}

/// Requested policy configuration and evaluation mode.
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

/// Response representation of a policy evaluation mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PolicyEvaluationModeView {
    Manual,
    Automatic { check: SelfregRuleReferenceView },
    AutomaticSuggestion { check: SelfregRuleReferenceView },
}

/// Response representation of a policy configuration.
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

/// Policy definition and its current hierarchy, settlement, strength, and freeze state.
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

/// Recorded policy freeze interval and the generation in which it began.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyFrozenRange {
    pub generation: u64,
    pub from: String,
    pub until: String,
    pub reason: String,
    pub ended_early: bool,
}

impl PolicyState {
    /// Reports whether the date falls within any recorded freeze range, including its boundaries.
    pub fn frozen_on(&self, date: &str) -> bool {
        self.frozen_ranges
            .iter()
            .any(|range| range.from.as_str() <= date && date <= range.until.as_str())
    }
    /// Reports whether the date follows a freeze in the current generation and is not frozen.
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

/// Page of policy states and the corresponding state version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyLibraryResponse {
    pub policies: Vec<PolicyState>,
    pub next: Option<ProtocolObjectId>,
    pub version: SelfregVersion,
}

/// Policy state and its depth in the policy tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyTreeRow {
    pub policy: PolicyState,
    pub depth: u32,
}

/// Policy tree with today's lighting status and logical day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyTreeResponse {
    pub nodes: Vec<PolicyTreeRow>,
    pub lit_today: bool,
    pub logical_day: SelfregLogicalDayView,
    pub version: SelfregVersion,
}

/// Preview token and affected policies for an extinguish action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyPreviewExtinguishResponse {
    pub token: SelfregPreviewToken,
    pub policies: Vec<ProtocolObjectId>,
    pub version: SelfregVersion,
}

/// Fact range, duration, and active time supporting a policy check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyCheckEvidence {
    pub first_fact: Option<u64>,
    pub last_fact: Option<u64>,
    pub duration_ms: u64,
    pub active_time: Option<i64>,
}

/// Suggested policy check result with its evidence and unresolved information.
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

/// Page of policy check suggestions and the corresponding state version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyEvaluateResponse {
    pub suggestions: Vec<PolicySuggestion>,
    pub next: Option<ProtocolObjectId>,
    pub version: SelfregVersion,
}

/// Policy state, check result, and suggestions for daily review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyReviewEntry {
    #[serde(default)]
    pub strength_reset: bool,
    pub policy: PolicyState,
    pub result: PolicyCheckResult,
    pub suggestions: Vec<PolicySuggestion>,
}

/// Daily policy review entries with state version and history completeness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyReviewResponse {
    pub logical_day: SelfregLogicalDayView,
    pub policies: Vec<PolicyReviewEntry>,
    pub version: SelfregVersion,
    pub history_complete: bool,
}

/// Lists policies with optional archive selection and pagination.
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

/// Reads the policy tree for the current logical day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyTreeRequest {}

impl CoreRequest for PolicyTreeRequest {
    type Response = PolicyTreeResponse;
    const OP: Op = Op::PolicyTree;
}

/// Reads a page of policy event history.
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

/// Reads policy review entries for a logical day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyReviewRequest {
    pub logical_day: SelfregLogicalDay,
}

impl CoreRequest for PolicyReviewRequest {
    type Response = PolicyReviewResponse;
    const OP: Op = Op::PolicyReview;
}

/// Creates a policy definition.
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

/// Updates a policy definition.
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

/// Archives a policy.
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

/// Lights a policy with an optional parent and explanation.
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

/// Previews policies affected by extinguishing a policy.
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

/// Extinguishes a policy using a confirmed preview.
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

/// Evaluates policies for a logical day with optional pagination.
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

/// Whether a policy settlement covers a completed day or occurs early.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicySettlementTiming {
    #[default]
    CompletedDay,
    ManualEarly,
}

/// Action to take when a settled policy is unsatisfied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyUnmetAction {
    #[default]
    Keep,
    Extinguish,
}

/// Settles a policy result for a logical day.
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

/// Strengthens a policy.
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

/// Freezes a policy for a date range with a reason.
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

/// Ends a policy freeze early.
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

/// Response representation of a policy group's tolerance and member states.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyGroupView {
    pub tolerance: u64,
    pub members: Vec<PolicyState>,
}

/// Creates a policy group with members and a tolerance.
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

/// Relights a member of a policy group.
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
