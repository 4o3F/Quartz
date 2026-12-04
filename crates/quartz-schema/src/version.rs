//! Persisted rule-set version used in structured IPC errors.

use serde::{Deserialize, Serialize};

/// A persisted rule-set version used for optimistic concurrency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RuleSetVersion(pub u32);
