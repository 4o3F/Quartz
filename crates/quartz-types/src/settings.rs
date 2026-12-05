use serde::{Deserialize, Serialize};

/// Supported production UI languages, independent of regional formatting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiLanguage {
    /// English.
    #[serde(rename = "en")]
    English,
    /// Simplified Chinese.
    #[serde(rename = "zh-CN")]
    SimplifiedChinese,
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
