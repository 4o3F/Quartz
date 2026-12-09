use serde::{Deserialize, Serialize};
use snafu::{OptionExt as _, Snafu};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpPrivacy {
    #[default]
    Aggregate,
    Detailed,
}

/// Supported UI languages, independent of regional formatting.
#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum UiLanguage {
    /// English.
    #[default]
    #[serde(rename = "en")]
    English,
    /// Simplified Chinese.
    #[serde(rename = "zh-CN")]
    SimplifiedChinese,
    /// Debug catalog for checking text expansion in the interface.
    #[cfg(debug_assertions)]
    #[serde(skip)]
    PseudoEnglish,
}

/// A language code has no translation catalog.
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
#[snafu(display("no translation catalog for language {code:?}"))]
pub struct ParseLanguageError {
    code: String,
}

impl UiLanguage {
    /// Every language with a catalog in this build.
    pub const ALL: &[Self] = &[
        Self::English,
        Self::SimplifiedChinese,
        #[cfg(debug_assertions)]
        Self::PseudoEnglish,
    ];

    /// The locale code rust-i18n and gpui-component use, such as `zh-CN`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::SimplifiedChinese => "zh-CN",
            #[cfg(debug_assertions)]
            Self::PseudoEnglish => "en-XA",
        }
    }

    /// The first supported language of `preferred`, in order; English when none is supported.
    #[must_use]
    pub fn negotiate(preferred: &[&str]) -> Self {
        for language in preferred {
            #[cfg(debug_assertions)]
            if language.eq_ignore_ascii_case("en-XA") {
                return Self::PseudoEnglish;
            }
            match language.split('-').next() {
                Some(base) if base.eq_ignore_ascii_case("zh") => return Self::SimplifiedChinese,
                Some(base) if base.eq_ignore_ascii_case("en") => return Self::English,
                _ => {}
            }
        }
        Self::English
    }
}

impl std::fmt::Display for UiLanguage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::str::FromStr for UiLanguage {
    type Err = ParseLanguageError;

    /// Parses an exact locale code of [`UiLanguage::code`].
    fn from_str(code: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|language| language.code() == code)
            .context(ParseLanguageSnafu { code })
    }
}

/// Clock format resolved from the Windows regional time pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HourCycle {
    /// Twelve-hour clock.
    H12,
    /// Twenty-four-hour clock.
    H24,
}

/// First calendar weekday resolved independently of UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    /// Monday.
    Monday,
    /// Tuesday.
    Tuesday,
    /// Wednesday.
    Wednesday,
    /// Thursday.
    Thursday,
    /// Friday.
    Friday,
    /// Saturday.
    Saturday,
    /// Sunday.
    Sunday,
}

/// UI catalog preference; auto follows the preferred system languages.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiLanguageSetting {
    /// Follow Windows.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    /// Simplified Chinese.
    #[serde(rename = "zh-CN")]
    ZhCn,
    /// English.
    #[serde(rename = "en")]
    En,
}
impl UiLanguageSetting {
    /// Resolves an explicit preference before consulting the system language.
    #[must_use]
    pub fn resolve(self, system: UiLanguage) -> UiLanguage {
        match self {
            Self::Auto => system,
            Self::ZhCn => UiLanguage::SimplifiedChinese,
            Self::En => UiLanguage::English,
        }
    }
}
/// Stored clock preference.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HourCycleSetting {
    /// Follow Windows.
    #[default]
    Auto,
    /// Twelve-hour clock.
    H12,
    /// Twenty-four-hour clock.
    H24,
}
impl HourCycleSetting {
    pub fn resolve(self, system: Option<HourCycle>) -> Option<HourCycle> {
        match self {
            Self::Auto => system,
            Self::H12 => Some(HourCycle::H12),
            Self::H24 => Some(HourCycle::H24),
        }
    }
}
/// Stored first calendar weekday preference.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirstDayOfWeekSetting {
    /// Follow Windows.
    #[default]
    Auto,
    /// Monday.
    Monday,
    /// Tuesday.
    Tuesday,
    /// Wednesday.
    Wednesday,
    /// Thursday.
    Thursday,
    /// Friday.
    Friday,
    /// Saturday.
    Saturday,
    /// Sunday.
    Sunday,
}
impl FirstDayOfWeekSetting {
    pub fn resolve(self, system: Option<Weekday>) -> Option<Weekday> {
        match self {
            Self::Auto => system,
            Self::Monday => Some(Weekday::Monday),
            Self::Tuesday => Some(Weekday::Tuesday),
            Self::Wednesday => Some(Weekday::Wednesday),
            Self::Thursday => Some(Weekday::Thursday),
            Self::Friday => Some(Weekday::Friday),
            Self::Saturday => Some(Weekday::Saturday),
            Self::Sunday => Some(Weekday::Sunday),
        }
    }
}
/// Retention window lengths in logical days (03 §6).
const RETENTION_DAYS_30: u32 = 30;
const RETENTION_DAYS_90: u32 = 90;
const RETENTION_DAYS_365: u32 = 365;

/// Retention period for stored window and browser tab titles (03 §6).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TitleRetention {
    /// Keep stored titles indefinitely.
    #[default]
    #[serde(rename = "forever")]
    Forever,
    /// Purge titles from closed intervals ending at or before 30 logical days ago.
    #[serde(rename = "30d")]
    Days30,
    /// Purge titles from closed intervals ending at or before 90 logical days ago.
    #[serde(rename = "90d")]
    Days90,
    /// Purge titles from closed intervals ending at or before 365 logical days ago.
    #[serde(rename = "365d")]
    Days365,
}
impl TitleRetention {
    /// Number of retained logical days before the current logical day, or `None` for forever.
    #[must_use]
    pub const fn days(self) -> Option<u32> {
        match self {
            Self::Forever => None,
            Self::Days30 => Some(RETENTION_DAYS_30),
            Self::Days90 => Some(RETENTION_DAYS_90),
            Self::Days365 => Some(RETENTION_DAYS_365),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HotkeyBinding {
    pub modifiers: u8,
    pub key: u8,
}
impl<'de> Deserialize<'de> for HotkeyBinding {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Binding {
            modifiers: u8,
            key: u8,
        }
        let value = Binding::deserialize(d)?;
        if value.modifiers & !15 != 0 || value.key == 0 {
            return Err(serde::de::Error::custom("invalid hotkey binding"));
        }
        Ok(Self {
            modifiers: value.modifiers,
            key: value.key,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ui_language_json_encodings_are_stable() {
        for (language, expected) in [
            (UiLanguage::English, json!("en")),
            (UiLanguage::SimplifiedChinese, json!("zh-CN")),
        ] {
            assert_eq!(
                serde_json::to_value(language).expect("language JSON"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<UiLanguage>(expected).expect("language JSON"),
                language
            );
        }
        for invalid in ["en-XA", "en-US", "zh", "english", ""] {
            assert!(
                serde_json::from_value::<UiLanguage>(json!(invalid)).is_err(),
                "{invalid}"
            );
        }
        #[cfg(debug_assertions)]
        assert!(serde_json::to_value(UiLanguage::PseudoEnglish).is_err());
    }

    #[test]
    fn ui_language_setting_json_encodings_are_stable() {
        for (setting, expected) in [
            (UiLanguageSetting::Auto, json!("auto")),
            (UiLanguageSetting::ZhCn, json!("zh-CN")),
            (UiLanguageSetting::En, json!("en")),
        ] {
            assert_eq!(
                serde_json::to_value(setting).expect("setting JSON"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<UiLanguageSetting>(expected).expect("setting JSON"),
                setting
            );
        }
    }
}
