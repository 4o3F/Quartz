//! Rule-set reads and atomic mutation contracts.

use crate::{Uuid, query::QueryVersions};
pub use quartz_types::{RuleField, RuleOperator};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

/// Maximum nodes returned in a single `rule_sets.tree` response.
pub const RULE_SETS_TREE_MAX_NODES: usize = 500;
/// Maximum entries returned in a single `rule_sets.get` response.
pub const RULE_SETS_GET_MAX_ENTRIES: usize = 2_000;

mod preview;
pub use preview::{
    PREVIEW_MAX_DAYS, PREVIEW_MAX_SAMPLES, PreviewCategoryRank, RulePreviewMutation,
    RulePreviewOutput, RulePreviewSample, RulePreviewSideTotals, RulePreviewStatistics,
    RulePreviewTotals, RulesPreviewRequest, RulesPreviewResponse, ValidatePreviewDatesError,
};

/// Rule families available to the editor and policy check selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleKind {
    Classification,
    Extraction,
    Privacy,
    PolicyCheck,
}
/// Contents authored in a set or the resolved root tree containing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleView {
    Own,
    Effective,
}
/// Reads all current nodes of one rule family.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSetsTreeRequest {
    pub kind: RuleKind,
}
/// Reads a current active rule set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSetsGetRequest {
    pub key: String,
    pub view: RuleView,
}
/// Saves complete quartz-rules/1 text; zero creates or restores a key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSetsEditRequest {
    pub key: String,
    pub base_version: u32,
    pub text: String,
}
impl std::fmt::Debug for RuleSetsEditRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuleSetsEditRequest")
            .field("key", &self.key)
            .field("base_version", &self.base_version)
            .field("text", &"[redacted]")
            .finish()
    }
}

/// Imports complete quartz-rules/1 text with the same wire body as [`RuleSetsEditRequest`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RulesTextImportRequest(pub RuleSetsEditRequest);
impl std::fmt::Debug for RulesTextImportRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RulesTextImportRequest")
            .field("key", &self.0.key)
            .field("base_version", &self.0.base_version)
            .field("text", &"[redacted]")
            .finish()
    }
}

/// Validates text against an observed installed revision without saving it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesTextValidateRequest {
    pub key: String,
    pub base_version: u32,
    pub text: String,
}
impl std::fmt::Debug for RulesTextValidateRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RulesTextValidateRequest")
            .field("key", &self.key)
            .field("base_version", &self.base_version)
            .field("text", &"[redacted]")
            .finish()
    }
}

/// Content diagnostics from a contextual dry run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulesTextValidateResponse {
    pub valid: bool,
    pub diagnostics: Vec<RuleDiagnostic>,
    pub truncated: bool,
}
/// Exports current active rule-set contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesTextExportRequest {
    pub key: String,
}
/// Complete deterministic quartz-rules/1 text bounded by [`MAX_RULE_TEXT_BYTES`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulesTextExportResponse {
    pub text: String,
    pub versions: QueryVersions,
}
/// Changes enablement of a user set and its effective subtree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSetsSetEnabledRequest {
    pub key: String,
    pub base_version: NonZeroU32,
    pub enabled: bool,
}

/// Deletes a childless user set while retaining its history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSetsDeleteRequest {
    pub key: String,
    pub base_version: NonZeroU32,
}

/// A committed revision, including the revision recording a deletion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutatedRuleSet {
    pub key: String,
    pub version: u32,
    pub deleted: bool,
}
/// Atomic mutation result with the same registry digest used by rule reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSetsWriteResponse {
    pub sets: Vec<MutatedRuleSet>,
    pub versions: QueryVersions,
}
/// Immutable portion of an existing rule-set identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleSetIdentityField {
    Kind,
    Parent,
}
/// Located content diagnostic; parameters contain only structured values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleDiagnostic {
    pub code: String,
    pub path: String,
    pub location: Option<RuleDiagnosticLocation>,
    pub params: std::collections::BTreeMap<String, String>,
}
/// One-based source coordinates without source text or local file paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleDiagnosticLocation {
    pub line: usize,
    pub column: usize,
}
/// Maximum UTF-8 bytes in one rule-set edit or import (04 §6.3.3).
pub const MAX_RULE_TEXT_BYTES: usize = 192 * 1024;
/// Maximum diagnostics in one validation response (04 §6.3.3).
pub const MAX_RULE_DIAGNOSTICS: usize = 100;

/// Authority of a rule set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleSetSource {
    Builtin,
    User,
}
/// Entry counts authored directly in this set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSetCounts {
    pub added: usize,
    pub overridden: usize,
    pub disabled: usize,
}
/// Stable editor warning codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleWarningCode {
    TargetDeleted,
    Conflict,
}
/// An overlay warning and its qualified ancestor target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSetWarning {
    pub code: RuleWarningCode,
    pub target: String,
}
/// One current tree node, in sibling-order and key preorder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSetNode {
    pub key: String,
    pub name: String,
    pub parent: Option<String>,
    pub version: u32,
    pub enabled: bool,
    pub sibling_order: i64,
    pub source: RuleSetSource,
    pub counts: RuleSetCounts,
    pub warnings: Vec<RuleSetWarning>,
}
/// Complete family tree response; privacy effective_version is the historical deletion scope hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSetsTreeResponse {
    pub kind: RuleKind,
    pub effective_version: String,
    pub nodes: Vec<RuleSetNode>,
    pub versions: QueryVersions,
    pub truncated: bool,
}
/// Source section of a canonical entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleEntryKind {
    Rule,
    Override,
    Disable,
}
/// Final participation of an authored entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleEntryState {
    Effective,
    Disabled,
    Overridden,
    TargetMissing,
}
/// A defining or replacing revision, ordered from definition to latest overlay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleProvenance {
    pub key: String,
    pub version: u32,
    pub id: String,
}
/// Format condition combination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleMatch {
    All,
    Any,
}
/// Format retention for application and title fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleAction {
    Keep,
    Drop,
}
/// Format retention for web fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleWebAction {
    Full,
    DomainOnly,
    None,
}
/// Canonical format condition; category values remain stored UUID text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleCondition {
    pub field: RuleField,
    pub op: RuleOperator,
    pub value: String,
    pub case_sensitive: bool,
    pub negate: bool,
}
/// Daily query specification attached to a policy-check rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PolicyPredicate {
    /// Upper bound on matched active milliseconds in a clock window.
    DurationLimit {
        start: String,
        end: String,
        max_duration_ms: u64,
    },
    /// Absence of matched activity after a named anchor.
    AnchorAbsence { anchor: String, within_minutes: u32 },
    /// Comparison of the first or last active clock time.
    ActiveTime {
        edge: ActiveEdge,
        comparison: TimeComparison,
        time: String,
    },
}
/// Edge of the day's active intervals used by a policy check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveEdge {
    First,
    Last,
}
/// Required ordering relative to a policy check's clock boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeComparison {
    Before,
    After,
}
/// Rule-format fields shared by definitions, overrides, and disable directives.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleEntryContent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub languages: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#match: Option<RuleMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Vec<RuleCondition>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<RuleApp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_title: Option<RuleAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<RuleWebAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicate: Option<PolicyPredicate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<crate::selfreg::PrecedentCaps>,
}
/// The format uses app for extraction predicates or privacy retention.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RuleApp {
    Conditions(Vec<RuleCondition>),
    Action(RuleAction),
}
/// Canonical entry with final state and definition/replacement chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSetEntry {
    pub entry_kind: RuleEntryKind,
    pub content: RuleEntryContent,
    pub provenance: Vec<RuleProvenance>,
    pub state: RuleEntryState,
}
/// Complete contents response bound to every registry and metadata input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSetsGetResponse {
    pub key: String,
    pub name: String,
    pub version: u32,
    pub parent_version: Option<u32>,
    pub entries: Vec<RuleSetEntry>,
    pub versions: QueryVersions,
    pub truncated: bool,
}

#[cfg(test)]
mod tests;
