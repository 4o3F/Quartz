//! Shared fields and comparison operators for the rule format.

use serde::{Deserialize, Serialize};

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
