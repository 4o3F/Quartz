//! Persistent window-instance identity shared by facts and query messages.

use serde::{Deserialize, Serialize};

/// Persistent window-instance identity, independent of capture's per-run window sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WindowInstanceId(pub i64);
