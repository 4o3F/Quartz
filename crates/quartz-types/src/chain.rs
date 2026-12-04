//! Persistent identities for self-regulation focus chains and their reservations.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Integer identity of a persisted focus chain or reservation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ChainId(pub i64);

impl fmt::Display for ChainId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}
