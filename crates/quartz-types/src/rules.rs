//! Shared fields and comparison operators for the rule format.

use num_enum::{IntoPrimitive, TryFromPrimitive};
use serde::{Deserialize, Serialize};
use strum::{IntoStaticStr, VariantArray};

/// Published rule-file format identifier.
pub const RULE_FORMAT_VERSION: &str = "quartz-rules/1";
/// Key namespace reserved for bundled rule sets.
pub const BUILTIN_RULE_SET_KEY_PREFIX: &str = "builtin.";

/// Checks the nonempty lowercase ASCII rule-set key vocabulary.
#[must_use]
pub fn is_valid_rule_set_key(key: &str) -> bool {
    !key.is_empty()
        && key.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b".-_".contains(&byte)
        })
}

macro_rules! text_enum {
    ($(#[$meta:meta])* pub enum $name:ident { $($(#[$variant_meta:meta])* $variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum $name { $($(#[$variant_meta])* #[serde(rename = $text)] $variant),+ }
        impl $name {
            /// Every value in the rule format's fixed vocabulary.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            /// Parses a value from the rule format's fixed vocabulary.
            pub fn parse(value: &str) -> Option<Self> { match value { $($text => Some(Self::$variant),)+ _ => None } }
            /// Returns the spelling used in rule files.
            pub const fn as_str(self) -> &'static str { match self { $(Self::$variant => $text),+ } }
        }
    };
}
text_enum! {
    /// Fields available in an observation snapshot.
    pub enum RuleField {
        /// Executable file name, such as `code.exe`.
        ExeName => "app.exe_name",
        /// Stable application identity, such as an executable path or AUMID.
        IdentityKey => "app.identity_key",
        /// Application display name supplied by the operating system or user.
        DisplayName => "app.display_name",
        /// Operating system window class name.
        WindowClass => "window.class",
        /// Observed window title before application-specific extraction.
        RawTitle => "title.raw",
        /// Title produced by extraction or the generic suffix fallback.
        NormalizedTitle => "title.normalized",
        /// Document name obtained from extraction.
        Document => "doc.document",
        /// Project name obtained from extraction.
        Project => "doc.project",
        /// Profile suffix obtained from extraction.
        Profile => "doc.profile",
        /// Validated IDNA ASCII domain of the associated web page.
        Domain => "web.domain",
        /// Structural kind of the associated browser page: website, local_file, or internal.
        WebKind => "web.kind",
        /// Title of the associated browser tab.
        TabTitle => "web.tab_title",
        /// User-assigned browser profile label.
        BrowserProfile => "browser.profile_label",
        /// Category reference of an already classified activity.
        Category => "category",
        /// Category tendency: focus, neutral, or distraction.
        Tendency => "category.tendency",
        /// Observed activity state, such as active, idle, or locked.
        Activity => "activity",
    }
}
text_enum! {
    /// Comparison operation, validated for its field.
    pub enum RuleOperator {
        /// Matches the entire normalized value.
        Equals => "equals",
        /// Matches a contiguous substring of the normalized value.
        Contains => "contains",
        /// Matches a prefix of the normalized value.
        StartsWith => "starts_with",
        /// Matches a suffix of the normalized value.
        EndsWith => "ends_with",
        /// Matches NFC input with Rust regex syntax and flags supplied by the pattern.
        Regex => "regex",
        /// Matches a domain or its subdomains at a complete label boundary.
        DomainSuffix => "domain_suffix",
    }
}
text_enum! {
    /// Structural kind of an associated browser page for `web.kind` rules.
    pub enum WebPageKind {
        /// A real HTTP/HTTPS website with a validated hostname.
        Website => "website",
        /// A local `file://` page reported as `(local-file)`.
        LocalFile => "local_file",
        /// A browser internal page reported as `(internal)`.
        Internal => "internal",
    }
}

/// Extraction outcome, independent of display language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionStatus {
    Extracted,
    Fallback,
    Empty,
    Unknown,
}

/// Rule family, including machine precedents.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum RuleKind {
    Classification = 1,
    Extraction = 2,
    Privacy = 3,
    Precedent = 4,
    PolicyCheck = 5,
}
impl RuleKind {
    /// Every supported rule family.
    pub const ALL: &'static [Self] = &[
        Self::Classification,
        Self::Extraction,
        Self::Privacy,
        Self::Precedent,
        Self::PolicyCheck,
    ];
    /// Parses the stable rule format spelling.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "classification" => Some(Self::Classification),
            "extraction" => Some(Self::Extraction),
            "privacy" => Some(Self::Privacy),
            "precedent" => Some(Self::Precedent),
            "policy_check" => Some(Self::PolicyCheck),
            _ => None,
        }
    }
    /// Returns the stable rule format spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Classification => "classification",
            Self::Extraction => "extraction",
            Self::Privacy => "privacy",
            Self::Precedent => "precedent",
            Self::PolicyCheck => "policy_check",
        }
    }
}

/// Authority of a stored rule set.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum RuleSetSource {
    Builtin = 1,
    User = 2,
}

text_enum! {
    /// How a rule combines its conditions.
    pub enum MatchMode {
        /// Requires every condition to match.
        All => "all",
        /// Requires at least one condition to match.
        Any => "any",
    }
}
text_enum! {
    /// Application and title retention, ordered from least to most restrictive.
    pub enum Action {
        /// Retains the field unless another rule requires removal.
        Keep => "keep",
        /// Removes the field before persistence and publication.
        Drop => "drop",
    }
}
text_enum! {
    /// Web retention, ordered from least to most restrictive.
    pub enum WebAction {
        /// Retains both domain and tab title.
        Full => "full",
        /// Retains the domain and removes tab and associated window titles.
        DomainOnly => "domain_only",
        /// Removes all web information.
        None => "none",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_set_key_vocabulary_is_stable() {
        for key in [
            "user.study-sites",
            "user.my_rules-1",
            "builtin.privacy",
            "a",
            "0",
            ".",
            "-",
            "_",
            "user.",
        ] {
            assert!(is_valid_rule_set_key(key), "{key:?}");
        }
        for key in [
            "",
            "User.rules",
            "user.bad!",
            "user.two words",
            "user/child",
            "user:child",
            "user.中文",
            " user.a",
            "user.a\n",
            "user.é",
            "user.\0",
        ] {
            assert!(!is_valid_rule_set_key(key), "{key:?}");
        }
        for byte in u8::MIN..=u8::MAX {
            let key = format!("user.{}", char::from(byte));
            let accepted = matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_');
            assert_eq!(is_valid_rule_set_key(&key), accepted, "byte {byte}");
        }
    }
}
