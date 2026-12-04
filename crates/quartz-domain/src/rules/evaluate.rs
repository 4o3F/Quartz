//! Compiled rule evaluation, organized by input, matching and output responsibilities.

mod classify;
mod compile;
mod explain;
mod extract;
mod fields;
mod matching;

pub use classify::{ClassificationMatch, PreparedClassifier};
pub use compile::CompileRulesError;
pub use explain::{
    ConditionOutcome, Evaluation, ExplanationId, ParseExplanationIdError, PrivacyLabelSnapshot,
    PrivacySources, RuleOutcome, RuleStatus, ShadowReason,
};
pub use extract::{ExtractedTitle, Extraction, ExtractionStatus, PreparedExtractor};
pub use fields::FieldSnapshot;

use crate::rules::EffectiveRules;
use matching::CompiledCondition;
use regex::Regex;

/// Independent phases available to offline rule profiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RuleStage {
    /// Foreground values converted to extraction input.
    NormalizeInput,
    /// Bounding the NFC title before regex matching.
    NormalizeTitle,
    /// Preparing a title for generic fallback.
    NormalizeFallback,
    /// Constructing classification values from extraction output.
    NormalizeClassify,
    /// Application predicates selecting extraction candidates.
    Select,
    /// Matching a title against an extraction regex.
    Regex,
    /// Splitting the generic application suffix.
    Fallback,
    /// Allocating extraction fields and provenance.
    Output,
    /// Evaluating classification conditions over extracted fields.
    Classify,
}
/// Supplies optional measurements without reading a clock in the rule engine.
pub trait RuleObserver {
    /// Measures an operation in one independent phase.
    fn measure<T>(&mut self, stage: RuleStage, operation: impl FnOnce() -> T) -> T;
}
struct Unobserved;
impl RuleObserver for Unobserved {
    fn measure<T>(&mut self, _stage: RuleStage, operation: impl FnOnce() -> T) -> T {
        operation()
    }
}

/// Compiled expressions and normalized values, reusable across observation snapshots.
#[derive(Debug, Clone)]
pub struct CompiledRules {
    effective: EffectiveRules,
    conditions: Vec<Vec<CompiledCondition>>,
    patterns: Vec<Option<Regex>>,
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<CompiledRules>();
};
