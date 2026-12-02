use super::{ContentHash, SourceLocation};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    /// Supported rule family.
    pub enum RuleKind {
        /// Selects the category of the first matching rule.
        Classification => "classification",
        /// Extracts document, project, profile, and modification information from a title.
        Extraction => "extraction",
        /// Combines all matching rules using the strictest retention for each field.
        Privacy => "privacy",
        /// Matches a machine precedent belonging to one chain generation.
        Precedent => "precedent",
        /// Describes a daily policy predicate and its activity conditions.
        PolicyCheck => "policy_check",
    }
}
text_enum! {
    /// Fields available in an observation snapshot.
    pub enum Field {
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
impl Field {
    pub(super) const fn is_app(self) -> bool {
        matches!(self, Self::ExeName | Self::IdentityKey | Self::DisplayName)
    }
    pub(super) const fn allows(self, kind: RuleKind) -> bool {
        match kind {
            RuleKind::Precedent => {
                self.allows(RuleKind::Classification)
                    || matches!(self, Self::Domain | Self::Category)
            }
            RuleKind::PolicyCheck => {
                self.allows(RuleKind::Classification)
                    || matches!(self, Self::Category | Self::Tendency | Self::Activity)
            }
            RuleKind::Extraction => self.is_app(),
            RuleKind::Classification => {
                self.is_app()
                    || matches!(
                        self,
                        Self::WindowClass
                            | Self::RawTitle
                            | Self::NormalizedTitle
                            | Self::Document
                            | Self::Project
                            | Self::Profile
                            | Self::Domain
                    )
            }
            RuleKind::Privacy => {
                self.is_app()
                    || matches!(
                        self,
                        Self::WindowClass
                            | Self::RawTitle
                            | Self::Domain
                            | Self::TabTitle
                            | Self::BrowserProfile
                    )
            }
        }
    }
}
text_enum! {
    /// Comparison operation, validated for its field.
    pub enum Operator {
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
impl Operator {
    pub(super) fn normalize_domain_value(
        &self,
        value: &str,
    ) -> Result<String, crate::domain_name::NormalizeDomainError> {
        use crate::domain_name::{DomainFragment, DomainName};
        match self {
            Self::Equals | Self::DomainSuffix => {
                DomainName::parse(value).map(|domain| domain.as_ascii().to_owned())
            }
            Self::Contains | Self::StartsWith | Self::EndsWith => {
                DomainFragment::parse(value).map(|fragment| fragment.as_ascii().to_owned())
            }
            Self::Regex => Ok(value.to_owned()),
        }
    }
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

/// Whether literal comparisons use NFC or compatibility and case folding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaseSensitivity {
    /// Compares NFC text while preserving case and compatibility distinctions.
    Sensitive,
    /// Compares compatibility-normalized text using Unicode full case folding.
    Folded,
}
/// Distinguishes embedded data from user imports without trusting their key prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleOrigin {
    /// Trusted data embedded in the executable, permitted to use builtin-only keys.
    Builtin,
    /// User-supplied data subject to reserved-key and metadata restrictions.
    User,
}
/// Stable category UUID resolved from a name or builtin key at import time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryReference {
    /// Durable category identifier stored instead of a display name.
    pub uuid: crate::categories::CategoryUuid,
}
/// One validated field comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    /// Observation field to read.
    pub field: Field,
    /// Comparison operation applied before optional negation.
    pub op: Operator,
    /// Validated comparison value; domain literals use IDNA ASCII and category references use UUIDs.
    pub value: String,
    /// Normalization and case-folding policy for literal text comparisons; regex uses its own flags.
    pub case: CaseSensitivity,
    /// Whether to invert the comparison, including treating an absent field as a match.
    pub negate: bool,
}
/// Privacy retention applied independently per field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyAction {
    /// Retention of application identity; dropping it also drops titles and web information.
    pub app: Action,
    /// Retention of the observed foreground window title.
    pub window_title: Action,
    /// Retention of web domain and tab title information.
    pub web: WebAction,
}
impl Default for PrivacyAction {
    fn default() -> Self {
        Self {
            app: Action::Keep,
            window_title: Action::Keep,
            web: WebAction::Full,
        }
    }
}
impl PrivacyAction {
    /// Applies dependencies of privacy conditions and returns the normalized field actions.
    pub fn for_conditions(mut self, conditions: &[Condition]) -> Self {
        if self.window_title == Action::Drop
            && conditions.iter().any(|condition| {
                matches!(
                    condition.field,
                    Field::Domain | Field::TabTitle | Field::BrowserProfile
                )
            })
        {
            self.web = self.web.max(WebAction::DomainOnly);
        }
        Self::default().merge(self)
    }

    /// Takes the most restrictive retention for each field.
    pub fn merge(self, other: Self) -> Self {
        let mut merged = Self {
            app: self.app.max(other.app),
            window_title: self.window_title.max(other.window_title),
            web: self.web.max(other.web),
        };
        if merged.app == Action::Drop {
            merged.window_title = Action::Drop;
            merged.web = WebAction::None;
        }
        if merged.web == WebAction::DomainOnly {
            merged.window_title = Action::Drop;
        }
        merged
    }
}
/// Metadata permitted only in embedded rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuiltinMetadata {
    /// Stable identifier of the builtin detector that owns this entry, when specified.
    pub detector: Option<String>,
    /// Application interface languages covered by the pattern; `*` denotes all languages.
    pub languages: Vec<String>,
    /// Whether samples have verified this entry; absent when verification metadata was omitted.
    pub verified: Option<bool>,
    /// Translation key for the builtin rule label, replacing a user-provided label.
    pub label_key: Option<String>,
}
/// Family-specific rule data; unsupported families cannot enter an effective list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleBody {
    /// Machine conditions attached to a textual precedent stored in protocol events.
    Precedent {
        /// Per-session limits on time matching this machine precedent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caps: Option<super::PrecedentCaps>,
        /// How the conditions are combined.
        mode: MatchMode,
        /// Conditions shared with classification rules.
        when: Vec<Condition>,
    },
    /// Conditions selecting activities consumed by a later policy query.
    PolicyCheck {
        /// Daily query specification; evaluation belongs to the query pipeline.
        predicate: PolicyPredicate,
        /// How activity conditions are combined.
        mode: MatchMode,
        /// Activity conditions supplied to the policy query.
        when: Vec<Condition>,
    },
    /// Conditions selecting a durable category reference.
    Classification {
        /// Category assigned when this rule is the first match.
        category: CategoryReference,
        /// How the conditions are combined.
        mode: MatchMode,
        /// Conditions restricted to fields available before classification.
        when: Vec<Condition>,
    },
    /// Application predicates and a title regex with named output groups.
    Extraction {
        /// Application-field conditions, all of which must match.
        app: Vec<Condition>,
        /// Regex over the raw NFC title with document, project, profile, or dirty groups.
        pattern: String,
    },
    /// Conditions contributing retention actions to the merged privacy result.
    Privacy {
        /// Per-field retention requested by this rule.
        action: PrivacyAction,
        /// How the conditions are combined.
        mode: MatchMode,
        /// Conditions restricted to fields available before persistence.
        when: Vec<Condition>,
    },
}
impl RuleBody {
    pub(super) const fn kind(&self) -> RuleKind {
        match self {
            Self::Precedent { .. } => RuleKind::Precedent,
            Self::PolicyCheck { .. } => RuleKind::PolicyCheck,
            Self::Classification { .. } => RuleKind::Classification,
            Self::Extraction { .. } => RuleKind::Extraction,
            Self::Privacy { .. } => RuleKind::Privacy,
        }
    }
}
/// Complete rule contents, including an inherited identifier for overrides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// Identifier unique within the defining set; overrides inherit the target identifier.
    pub id: String,
    /// User-provided description; builtin entries may provide a translation key instead.
    pub label: Option<String>,
    /// Ranking from 0 to 1000 for classification and extraction, with larger values first.
    pub priority: u16,
    /// Metadata accepted only when parsing with builtin import authority.
    pub builtin: Option<BuiltinMetadata>,
    /// Validated conditions and outputs specific to this rule family.
    pub body: RuleBody,
}
/// A complete replacement of an ancestor's rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Override {
    /// Ancestor rule name in `<set-key>/<rule-id>` form.
    pub target: String,
    /// Complete replacement contents, including the inherited target identifier.
    pub rule: Rule,
}
/// A request to remove an ancestor's rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disable {
    /// Ancestor rule name in `<set-key>/<rule-id>` form.
    pub target: String,
    /// Optional user explanation for disabling the target.
    pub reason: Option<String>,
}
/// Canonical version contents; JSON field order and entry array order are stable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Content {
    /// New definitions in their rule-array order.
    pub rule: Vec<Rule>,
    /// Complete ancestor replacements in their override-array order.
    pub r#override: Vec<Override>,
    /// Ancestor removals in their disable-array order.
    pub disable: Vec<Disable>,
    /// Source order across all three arrays, retained in canonical content and rule ordering.
    pub order: Vec<EntryPosition>,
}
/// Entry identity preserving source order across the three TOML table arrays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryPosition {
    /// Identifies a new definition in the rule array.
    Rule(
        /// Zero-based index into [`Content::rule`].
        usize,
    ),
    /// Identifies a replacement in the override array.
    Override(
        /// Zero-based index into the override array in [`Content`].
        usize,
    ),
    /// Identifies a removal in the disable array.
    Disable(
        /// Zero-based index into [`Content::disable`].
        usize,
    ),
}
/// Source table section of a canonical entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleEntryKind {
    Rule,
    Override,
    Disable,
}
impl EntryPosition {
    /// Returns the rule-format section for this source entry.
    pub fn kind(self) -> RuleEntryKind {
        match self {
            Self::Rule(_) => RuleEntryKind::Rule,
            Self::Override(_) => RuleEntryKind::Override,
            Self::Disable(_) => RuleEntryKind::Disable,
        }
    }
}
impl Content {
    /// Returns compact deterministic JSON with category UUID references.
    pub fn canonical_json(&self) -> String {
        serde_json::to_string(self).expect("rule content contains only JSON-safe values")
    }
    /// SHA-256 of the exact canonical JSON bytes.
    pub fn content_hash(&self) -> ContentHash {
        ContentHash::of(&self.canonical_json())
    }
}
/// Rule-set identity and tree metadata from the file header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetHeader {
    /// Globally unique stable key; the `builtin.` prefix is reserved.
    pub key: String,
    /// Rule family shared with every parent and descendant.
    pub kind: RuleKind,
    /// Display name supplied by the rule author.
    pub name: String,
    /// Optional parent key defining the ancestor chain.
    pub parent: Option<String>,
    /// Optional description of the set as a whole.
    pub description: Option<String>,
    /// Immutable owner of a machine precedent set; absent for every other family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precedent: Option<PrecedentBinding>,
}
/// A validated source file with locations retained for tree diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSet {
    /// Validated identity and tree metadata from the set table.
    pub header: SetHeader,
    /// Validated definitions, replacements, removals, and source order.
    pub content: Content,
    /// Source spans indexed by logical paths; the empty path identifies the whole file and `#key` suffixes identify key tokens.
    pub locations: BTreeMap<String, SourceLocation>,
}
impl RuleSet {
    pub(super) fn diagnostic(
        &self,
        code: super::DiagnosticCode,
        path: &str,
        message: impl Into<String>,
    ) -> super::Diagnostic {
        super::Diagnostic {
            code,
            set_key: self.header.key.clone(),
            path: path.into(),
            location: self
                .locations
                .get(path)
                .or_else(|| self.locations.get(""))
                .expect("parsed rule set has a source location")
                .clone(),
            message: message.into(),
        }
    }
}

/// Maximum text length shared by rule values and expression inputs (UTF-16 units).
pub(super) const MAX_TEXT_UTF16: usize = 4096;
/// Per-expression NFA and DFA memory limits specified by data model section 5.5.
pub(super) const REGEX_SIZE_LIMIT: usize = 1024 * 1024;

/// Validated database chain identity and nonnegative generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawPrecedentBinding", into = "RawPrecedentBinding")]
pub struct PrecedentBinding {
    chain_id: i64,
    chain_generation: i64,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPrecedentBinding {
    chain_id: i64,
    chain_generation: i64,
}
impl PrecedentBinding {
    /// Creates a positive chain identity with a nonnegative persisted generation.
    ///
    /// # Errors
    /// Returns an invalid-binding error for zero or negative identifiers or negative generations.
    pub fn new(chain_id: i64, chain_generation: i64) -> Result<Self, ProtocolRuleError> {
        if chain_id <= 0 || chain_generation < 0 {
            return Err(ProtocolRuleError::InvalidBinding);
        }
        Ok(Self {
            chain_id,
            chain_generation,
        })
    }
    /// Returns the immutable chain row identity.
    pub fn chain_id(self) -> i64 {
        self.chain_id
    }
    /// Returns the generation to which these precedents belong.
    pub fn chain_generation(self) -> i64 {
        self.chain_generation
    }
}
impl TryFrom<RawPrecedentBinding> for PrecedentBinding {
    type Error = ProtocolRuleError;
    fn try_from(value: RawPrecedentBinding) -> Result<Self, Self::Error> {
        Self::new(value.chain_id, value.chain_generation)
    }
}
impl From<PrecedentBinding> for RawPrecedentBinding {
    fn from(value: PrecedentBinding) -> Self {
        Self {
            chain_id: value.chain_id,
            chain_generation: value.chain_generation,
        }
    }
}

/// Bounded daily predicates represented without running a historical query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PolicyPredicate {
    /// Upper bound on matched active milliseconds in a possibly overnight clock window.
    DurationLimit {
        /// Inclusive HH:MM local window start.
        start: String,
        /// Exclusive HH:MM local window end.
        end: String,
        /// Maximum matched active milliseconds.
        max_duration_ms: u64,
    },
    /// Absence of matched activity after a named anchor.
    AnchorAbsence {
        /// Stable anchor name supplied by the protocol or an accepted external signal.
        anchor: String,
        /// Positive window length in minutes.
        within_minutes: u32,
    },
    /// Comparison of the first or last active clock time.
    ActiveTime {
        /// Which edge of the day's active intervals to inspect.
        edge: ActiveEdge,
        /// Required ordering relative to the clock time.
        comparison: TimeComparison,
        /// HH:MM local clock boundary.
        time: String,
    },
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
impl PolicyPredicate {
    /// Checks the fixed clock and duration bounds of a daily predicate.
    ///
    /// # Errors
    /// Returns an invalid-predicate error for malformed times, empty anchors or excessive windows.
    pub fn validate(&self) -> Result<(), ProtocolRuleError> {
        fn clock(value: &str) -> Option<u32> {
            let bytes = value.as_bytes();
            if bytes.len() != 5
                || bytes[2] != b':'
                || !bytes[..2].iter().chain(&bytes[3..]).all(u8::is_ascii_digit)
            {
                return None;
            }
            let hours = value[..2].parse::<u32>().ok()?;
            let minutes = value[3..].parse::<u32>().ok()?;
            (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
        }
        let valid = match self {
            Self::DurationLimit {
                start,
                end,
                max_duration_ms,
            } => match (clock(start), clock(end)) {
                (Some(start), Some(end)) => start != end && i64::try_from(*max_duration_ms).is_ok(),
                _ => false,
            },
            Self::AnchorAbsence {
                anchor,
                within_minutes,
            } => {
                !anchor.trim().is_empty()
                    && anchor.encode_utf16().count() <= MAX_TEXT_UTF16
                    && *within_minutes > 0
            }
            Self::ActiveTime { time, .. } => clock(time).is_some(),
        };
        if valid {
            Ok(())
        } else {
            Err(ProtocolRuleError::InvalidPredicate)
        }
    }
}
/// Fixed validation failures for immutable precedents and deferred policy predicates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, snafu::Snafu)]
#[snafu(module)]
pub enum ProtocolRuleError {
    /// The binding is missing, malformed or attached to another rule family.
    #[snafu(display("invalid precedent chain binding"))]
    InvalidBinding,
    /// A command would edit existing precedent data or use a generic editor.
    #[snafu(display("precedent rules accept only dedicated append operations"))]
    AppendOnly,
    /// A policy predicate contains an unsupported or out-of-range value.
    #[snafu(display("invalid policy predicate"))]
    InvalidPredicate,
}
impl ProtocolRuleError {
    /// Returns the stable rule-format diagnostic code.
    pub fn code(self) -> super::DiagnosticCode {
        match self {
            Self::InvalidBinding => super::DiagnosticCode::Ref,
            Self::AppendOnly => super::DiagnosticCode::Conflict,
            Self::InvalidPredicate => super::DiagnosticCode::Value,
        }
    }
}
impl RuleSet {
    /// Validates immutable precedent identity and an append-only successor revision.
    ///
    /// # Errors
    /// Rejects overlays, parent inheritance, duplicate identities, changed headers or changed existing entries.
    pub fn validate_precedent_append(
        &self,
        previous: Option<&Self>,
    ) -> Result<(), ProtocolRuleError> {
        if self.header.kind != RuleKind::Precedent || self.header.precedent.is_none() {
            return Err(ProtocolRuleError::InvalidBinding);
        }
        if self.header.parent.is_some()
            || !self.content.r#override.is_empty()
            || !self.content.disable.is_empty()
            || self.content.order
                != (0..self.content.rule.len())
                    .map(EntryPosition::Rule)
                    .collect::<Vec<_>>()
            || self
                .content
                .rule
                .iter()
                .any(|rule| !matches!(rule.body, RuleBody::Precedent { .. }))
            || self
                .content
                .rule
                .iter()
                .map(|rule| &rule.id)
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != self.content.rule.len()
        {
            return Err(ProtocolRuleError::AppendOnly);
        }
        if let Some(old) = previous
            && (old.header != self.header
                || self.content.rule.len() <= old.content.rule.len()
                || !self.content.rule.starts_with(&old.content.rule)
                || !self.content.order.starts_with(&old.content.order))
        {
            return Err(ProtocolRuleError::AppendOnly);
        }
        Ok(())
    }
}
