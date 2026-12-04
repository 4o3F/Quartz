//! Leaf vocabulary shared by domain values and IPC messages.

use serde::{Deserialize, Serialize};

/// Source table section of a canonical entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleEntryKind {
    Rule,
    Override,
    Disable,
}

/// Daily activity edge used by a clock-time predicate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveEdge {
    /// First active time in the logical day.
    First,
    /// Last active time in the logical day.
    Last,
}

/// Ordering required by a clock-time predicate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeComparison {
    /// Activity occurs before the boundary.
    Before,
    /// Activity occurs after the boundary.
    After,
}

/// 国策证据仅表达建议。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicySuggestion {
    Satisfied,
    Unsatisfied,
}

/// 是否使用电脑事实进行自动监视。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Observability {
    OnComputer,
    OffComputer,
}

/// 当前预约阶段期待的下一个信号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageSignal {
    Immediate,
    StartTask,
}

/// 国策对应的行为类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyKind {
    Passive,
    SemiPassive,
    Active,
}

/// Participation of an authored entry after the shared resolver applies overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedEntryState {
    Effective,
    Disabled,
    Overridden,
    TargetMissing,
}

/// Action to take when a settled policy is unsatisfied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyUnmetAction {
    #[default]
    Keep,
    Extinguish,
}
