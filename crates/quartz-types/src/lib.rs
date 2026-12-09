//! Shared leaf vocabulary, fact identities, validated palette values, and UUID identity.

mod annotations;
mod application;
mod browser;
mod capture;

mod category;
mod chain;
mod clock_segment;
mod fact;
mod fact_kind;
mod protocol_event_kind;
mod rules;
mod settings;
mod uuid;
mod vocabulary;
mod window_instance;
pub use annotations::{
    ANNOTATION_MAX_LABEL_SCALARS, ANNOTATION_MAX_NOTE_SCALARS, AnnotationCategory, AnnotationId,
    AnnotationKind, AnnotationLabelPreset, AnnotationValues,
};
pub use application::ApplicationId;
pub use browser::{
    BrowserAudible, BrowserFocus, BrowserKind, BrowserWindowState, CHROMIUM_EXTENSION_ID,
    FIREFOX_EXTENSION_ID, extension_id_for_browser,
};
pub use capture::{
    AvailabilityEndReason, AvailabilityReason, CaptureLevel, ClockEndReason, GapReason,
    IdleException, IntervalEndReason, NoForegroundReason, PrivacyMode, RunEndReason,
    TimedPolicyKind, TitleStatus, WindowsSessionId,
};
pub use category::{CategoryId, CategoryUuid};
pub use chain::ChainId;
pub use clock_segment::ClockSegmentId;
pub use fact::FactId;
pub use fact_kind::FactKind;
pub use protocol_event_kind::ProtocolEventKind;
pub use rules::{
    Action, BUILTIN_RULE_SET_KEY_PREFIX, ExtractionStatus, MatchMode, RULE_FORMAT_VERSION,
    RuleField, RuleKind, RuleOperator, RuleSetSource, WebAction, WebPageKind,
    is_valid_rule_set_key,
};
pub use settings::{
    FirstDayOfWeekSetting, HotkeyBinding, HourCycle, HourCycleSetting, McpPrivacy,
    ParseLanguageError, TitleRetention, UiLanguage, UiLanguageSetting, Weekday,
};
pub use uuid::{GenerateUuidError, ParseUuidError, Uuid};
pub use vocabulary::{
    ActiveEdge, Observability, PolicyKind, PolicySuggestion, PolicyUnmetAction, ResolvedEntryState,
    RuleEntryKind, StageSignal, TimeComparison,
};
pub use window_instance::WindowInstanceId;

use num_enum::{IntoPrimitive, TryFromPrimitive};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use strum::{IntoStaticStr, VariantArray};

/// Number of category palette slots specified by design system section 3.3.
pub const PALETTE_SLOT_COUNT: u8 = 14;

/// A validated slot in the design system's category palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct PaletteSlot(u8);
impl TryFrom<u8> for PaletteSlot {
    type Error = ParseCategoryColorError;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if !(1..=PALETTE_SLOT_COUNT).contains(&value) {
            return Err(ParseCategoryColorError);
        }
        Ok(Self(value))
    }
}
impl PaletteSlot {
    /// Every slot in palette order, which is also the order new categories take them in.
    pub const ALL: [Self; PALETTE_SLOT_COUNT as usize] = [
        Self(1),
        Self(2),
        Self(3),
        Self(4),
        Self(5),
        Self(6),
        Self(7),
        Self(8),
        Self(9),
        Self(10),
        Self(11),
        Self(12),
        Self(13),
        Self(14),
    ];

    const TOKEN_KEYS: [&'static str; PALETTE_SLOT_COUNT as usize] = [
        "cat.1", "cat.2", "cat.3", "cat.4", "cat.5", "cat.6", "cat.7", "cat.8", "cat.9", "cat.10",
        "cat.11", "cat.12", "cat.13", "cat.14",
    ];

    /// The slot with the 1-based number of the 11 section 3.3 table.
    ///
    /// # Panics
    /// Panics when `number` is not between 1 and 14. Meant for the constant tables that cite
    /// the design document, where the check runs at compile time.
    #[must_use]
    pub const fn numbered(number: u8) -> Self {
        assert!(
            number >= 1 && number <= PALETTE_SLOT_COUNT,
            "palette slots are numbered 1 to 14"
        );
        Self(number)
    }

    /// Returns the validated palette index.
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The theme token and persisted key, such as `cat.8`.
    #[must_use]
    pub fn token_key(self) -> &'static str {
        Self::TOKEN_KEYS
            .get(self.index())
            .copied()
            .expect("every slot has a token key")
    }

    /// The first slot no color in `used` takes, in palette order (11 section 3.3); `None` when
    /// all 14 are taken.
    #[must_use]
    pub fn first_unused(used: &[CategoryColor]) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|slot| !used.contains(&CategoryColor::Palette(*slot)))
    }

    fn index(self) -> usize {
        usize::from(self.0 - 1)
    }
}

impl From<PaletteSlot> for u8 {
    fn from(value: PaletteSlot) -> Self {
        value.get()
    }
}

/// A category uses neutral gray or one of the fourteen palette slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum CategoryColor {
    Neutral,
    Palette(PaletteSlot),
}
impl CategoryColor {
    /// All selectable category colors: the 14 palette slots followed by neutral.
    pub const ALL: [Self; PALETTE_SLOT_COUNT as usize + 1] = [
        Self::Palette(PaletteSlot::numbered(1)),
        Self::Palette(PaletteSlot::numbered(2)),
        Self::Palette(PaletteSlot::numbered(3)),
        Self::Palette(PaletteSlot::numbered(4)),
        Self::Palette(PaletteSlot::numbered(5)),
        Self::Palette(PaletteSlot::numbered(6)),
        Self::Palette(PaletteSlot::numbered(7)),
        Self::Palette(PaletteSlot::numbered(8)),
        Self::Palette(PaletteSlot::numbered(9)),
        Self::Palette(PaletteSlot::numbered(10)),
        Self::Palette(PaletteSlot::numbered(11)),
        Self::Palette(PaletteSlot::numbered(12)),
        Self::Palette(PaletteSlot::numbered(13)),
        Self::Palette(PaletteSlot::numbered(14)),
        Self::Neutral,
    ];

    /// The persisted wire token key (`cat.1` through `cat.14`, or `neutral`).
    #[must_use]
    pub fn token_key(self) -> &'static str {
        match self {
            Self::Palette(slot) => slot.token_key(),
            Self::Neutral => "neutral",
        }
    }
}

/// The color is outside the fixed category palette or has a noncanonical spelling.
#[derive(Debug, snafu::Snafu)]
#[snafu(display("category color must be neutral or cat.1 through cat.14"))]
pub struct ParseCategoryColorError;
impl FromStr for CategoryColor {
    type Err = ParseCategoryColorError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value == "neutral" {
            return Ok(Self::Neutral);
        }
        let slot = value.strip_prefix("cat.").ok_or(ParseCategoryColorError)?;
        let number: u8 = slot.parse().map_err(|_| ParseCategoryColorError)?;
        if number.to_string() != slot {
            return Err(ParseCategoryColorError);
        }
        Ok(Self::Palette(PaletteSlot::try_from(number)?))
    }
}
impl fmt::Display for CategoryColor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Neutral => formatter.write_str("neutral"),
            Self::Palette(slot) => write!(formatter, "cat.{}", slot.get()),
        }
    }
}
impl TryFrom<String> for CategoryColor {
    type Error = ParseCategoryColorError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}
impl From<CategoryColor> for String {
    fn from(value: CategoryColor) -> Self {
        value.to_string()
    }
}

/// Stable builtin key used for localization and rule references.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinCategory {
    Development,
    Learning,
    Communication,
    Entertainment,
    System,
}
impl BuiltinCategory {
    /// Default display order, excluding the virtual unclassified result.
    pub const ALL: [Self; 5] = [
        Self::Development,
        Self::Learning,
        Self::Communication,
        Self::Entertainment,
        Self::System,
    ];

    /// Returns the database and translation-key suffix.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Development => "development",
            Self::Learning => "learning",
            Self::Communication => "communication",
            Self::Entertainment => "entertainment",
            Self::System => "system",
        }
    }
    /// Parses a persisted builtin key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|category| category.key() == key)
    }
    /// Initial tendency; subsequent user edits are retained.
    pub const fn tendency(self) -> CategoryTendency {
        match self {
            Self::Development | Self::Learning => CategoryTendency::Focus,
            Self::Communication | Self::System => CategoryTendency::Neutral,
            Self::Entertainment => CategoryTendency::Distraction,
        }
    }
    /// Initial palette slot from design system section 3.3.
    pub const fn color(self) -> CategoryColor {
        match self {
            Self::Development => CategoryColor::Palette(PaletteSlot(8)),
            Self::Learning => CategoryColor::Palette(PaletteSlot(1)),
            Self::Communication => CategoryColor::Palette(PaletteSlot(3)),
            Self::Entertainment => CategoryColor::Palette(PaletteSlot(13)),
            Self::System => CategoryColor::Palette(PaletteSlot(10)),
        }
    }
}

/// category tendency.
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
    Default,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum CategoryTendency {
    Focus = 1,
    #[default]
    Neutral = 2,
    Distraction = 3,
}

/// A tendency outside the three supported values.
#[derive(Debug, snafu::Snafu)]
#[snafu(display("category tendency must be focus, neutral or distraction"))]
pub struct ParseCategoryTendencyError;
impl FromStr for CategoryTendency {
    type Err = ParseCategoryTendencyError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "focus" => Ok(Self::Focus),
            "neutral" => Ok(Self::Neutral),
            "distraction" => Ok(Self::Distraction),
            _ => Err(ParseCategoryTendencyError),
        }
    }
}
