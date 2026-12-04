//! Persistent clock-segment identity shared by facts and query messages.

use serde::{Deserialize, Serialize};

/// Stable clock-segment database identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClockSegmentId(pub i64);
