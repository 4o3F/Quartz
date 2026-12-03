//! Persistent fact identities shared by queries and self-regulation evidence.

use serde::{Deserialize, Serialize};
use std::num::TryFromIntError;

/// A signed SQLite row identity, including negative query cursor sentinels.
///
/// Evidence JSON retains its unsigned integer format and rejects values above
/// [`i64::MAX`] during decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u64", into = "i64")]
pub struct FactId(pub i64);

impl FactId {
    /// Wraps a SQLite row identity or query cursor sentinel.
    #[must_use]
    pub fn new(value: i64) -> Self {
        Self(value)
    }

    /// Returns the SQLite row identity.
    #[must_use]
    pub fn get(self) -> i64 {
        self.0
    }
}

impl TryFrom<u64> for FactId {
    type Error = TryFromIntError;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        i64::try_from(value).map(Self)
    }
}

impl From<i64> for FactId {
    fn from(value: i64) -> Self {
        Self(value)
    }
}

impl From<FactId> for i64 {
    fn from(value: FactId) -> Self {
        value.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_ids_round_trip_with_sqlite_integer_width() {
        assert_eq!(std::mem::size_of::<FactId>(), 8);
        for value in [0, 1, i64::MAX] {
            let text = value.to_string();
            let id: FactId = serde_json::from_str(&text).expect("SQLite evidence ID");
            assert_eq!(id, FactId::new(value));
            assert_eq!(serde_json::to_string(&id).expect("encode ID"), text);
            assert_eq!(
                serde_json::to_value(id).expect("JSON value"),
                serde_json::json!(value)
            );
        }
        for text in [
            "-1",
            "9223372036854775808",
            "18446744073709551615",
            "18446744073709551616",
            "1.0",
        ] {
            assert!(serde_json::from_str::<FactId>(text).is_err(), "{text}");
        }
        assert!(FactId::try_from(u64::MAX).is_err());
    }

    #[test]
    fn signed_query_id_order_is_unchanged() {
        let ids = [
            FactId::from(i64::MIN),
            FactId::from(-1_i64),
            FactId::from(0_i64),
            FactId::from(i64::MAX),
        ];
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(ids[0].get(), i64::MIN);
    }
}
