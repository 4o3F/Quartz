//! Validated canonical UUID identity.

use crate::BuiltinCategory;
use serde::{Deserialize, Serialize};
use snafu::Snafu;
use std::{fmt, str::FromStr};

/// Canonical UUID text in the 8-4-4-4-12 hexadecimal form.
///
/// Parsing accepts either hex case and stores lowercase for stable identity comparisons.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Uuid(String);

/// A UUID is not canonical hexadecimal text separated as 8-4-4-4-12.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("expected a UUID in 8-4-4-4-12 hexadecimal form"))]
pub struct ParseUuidError;

/// The canonical UUID representation contains 32 hex digits and four hyphens.
const UUID_TEXT_LEN: usize = 36;
/// Hyphens separate the canonical UUID's five hexadecimal groups.
const UUID_HYPHENS: [usize; 4] = [8, 13, 18, 23];

impl Uuid {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Uuid {
    type Err = ParseUuidError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.len() != UUID_TEXT_LEN
            || !value.bytes().enumerate().all(|(index, byte)| {
                if UUID_HYPHENS.contains(&index) {
                    byte == b'-'
                } else {
                    byte.is_ascii_hexdigit()
                }
            })
        {
            return Err(ParseUuidError);
        }
        Ok(Self(value.to_ascii_lowercase()))
    }
}

impl TryFrom<String> for Uuid {
    type Error = ParseUuidError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<Uuid> for String {
    fn from(value: Uuid) -> Self {
        value.0
    }
}

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl BuiltinCategory {
    /// Returns the stable UUID assigned to a newly inserted builtin category.
    #[must_use]
    pub fn uuid(self) -> Uuid {
        let value = match self {
            BuiltinCategory::Development => "71f5a800-423a-4000-8000-000000000001",
            BuiltinCategory::Learning => "71f5a800-423a-4000-8000-000000000002",
            BuiltinCategory::Communication => "71f5a800-423a-4000-8000-000000000003",
            BuiltinCategory::Entertainment => "71f5a800-423a-4000-8000-000000000004",
            BuiltinCategory::System => "71f5a800-423a-4000-8000-000000000005",
        };
        Uuid(value.into())
    }
}
