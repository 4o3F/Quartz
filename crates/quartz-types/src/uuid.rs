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

/// The operating system could not supply random bytes for an identity.
#[derive(Debug, Snafu)]
#[snafu(display("could not generate UUID randomness"))]
pub struct GenerateUuidError {
    source: getrandom::Error,
}

impl Uuid {
    /// Generates a canonical version 4 UUID using operating-system randomness.
    ///
    /// # Errors
    /// Returns an error if the operating system random source fails.
    pub fn new_v4() -> Result<Self, GenerateUuidError> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(|source| GenerateUuidError { source })?;
        Ok(Self::from_random_bytes(bytes))
    }

    /// Builds a version 4 UUID from 16 bytes supplied by a random source.
    #[must_use]
    pub fn from_random_bytes(mut bytes: [u8; 16]) -> Self {
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let value = u128::from_be_bytes(bytes);
        Self(format!(
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            value >> 96,
            (value >> 80) & 0xffff,
            (value >> 64) & 0xffff,
            (value >> 48) & 0xffff,
            value & 0xffffffffffff
        ))
    }

    /// Parses text that must already use lowercase canonical spelling.
    ///
    /// # Errors
    /// Returns an error for malformed or noncanonical UUID text.
    pub fn parse_canonical(value: &str) -> Result<Self, ParseUuidError> {
        let uuid: Self = value.parse()?;
        if uuid.as_str() != value {
            return Err(ParseUuidError);
        }
        Ok(uuid)
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing_preserves_permissive_and_canonical_boundaries() {
        let lower = "a286737e-3855-43cb-98ee-c366344372d0";
        let upper = lower.to_ascii_uppercase();
        assert_eq!(upper.parse::<Uuid>().expect("UUID").as_str(), lower);
        assert_eq!(
            Uuid::parse_canonical(lower).expect("canonical").as_str(),
            lower
        );
        assert!(Uuid::parse_canonical(&upper).is_err());
        for invalid in [
            "",
            "a286737e385543cb98eec366344372d0",
            "g286737e-3855-43cb-98ee-c366344372d0",
            "a286737e_3855-43cb-98ee-c366344372d0",
        ] {
            assert!(invalid.parse::<Uuid>().is_err(), "{invalid}");
        }
    }

    #[test]
    fn v4_generation_sets_version_and_variant_without_changing_other_bits() {
        assert_eq!(
            Uuid::from_random_bytes([0; 16]).as_str(),
            "00000000-0000-4000-8000-000000000000"
        );
        assert_eq!(
            Uuid::from_random_bytes([255; 16]).as_str(),
            "ffffffff-ffff-4fff-bfff-ffffffffffff"
        );
        let first = Uuid::new_v4().expect("system randomness");
        let second = Uuid::new_v4().expect("system randomness");
        assert_ne!(first, second);
        assert_eq!(&first.as_str()[14..15], "4");
        assert!(matches!(
            first.as_str().as_bytes()[19],
            b'8' | b'9' | b'a' | b'b'
        ));
        assert_eq!(
            Uuid::parse_canonical(first.as_str()).expect("canonical"),
            first
        );
    }
}
