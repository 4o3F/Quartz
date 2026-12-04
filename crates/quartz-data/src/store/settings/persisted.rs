use quartz_schema::{selfreg::ProtocolObjectId, settings as wire};
use quartz_types::Uuid;
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum TitleRetention {
    #[default]
    #[serde(rename = "forever")]
    Forever,
    #[serde(rename = "30d")]
    Days30,
    #[serde(rename = "90d")]
    Days90,
    #[serde(rename = "365d")]
    Days365,
}
impl From<wire::TitleRetention> for TitleRetention {
    fn from(value: wire::TitleRetention) -> Self {
        match value {
            wire::TitleRetention::Forever => Self::Forever,
            wire::TitleRetention::Days30 => Self::Days30,
            wire::TitleRetention::Days90 => Self::Days90,
            wire::TitleRetention::Days365 => Self::Days365,
        }
    }
}
impl From<TitleRetention> for wire::TitleRetention {
    fn from(value: TitleRetention) -> Self {
        match value {
            TitleRetention::Forever => Self::Forever,
            TitleRetention::Days30 => Self::Days30,
            TitleRetention::Days90 => Self::Days90,
            TitleRetention::Days365 => Self::Days365,
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum UiLanguageSetting {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "en")]
    En,
}
impl From<wire::UiLanguageSetting> for UiLanguageSetting {
    fn from(value: wire::UiLanguageSetting) -> Self {
        match value {
            wire::UiLanguageSetting::Auto => Self::Auto,
            wire::UiLanguageSetting::ZhCn => Self::ZhCn,
            wire::UiLanguageSetting::En => Self::En,
        }
    }
}
impl From<UiLanguageSetting> for wire::UiLanguageSetting {
    fn from(value: UiLanguageSetting) -> Self {
        match value {
            UiLanguageSetting::Auto => Self::Auto,
            UiLanguageSetting::ZhCn => Self::ZhCn,
            UiLanguageSetting::En => Self::En,
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum HourCycleSetting {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "h12")]
    H12,
    #[serde(rename = "h24")]
    H24,
}
impl From<wire::HourCycleSetting> for HourCycleSetting {
    fn from(value: wire::HourCycleSetting) -> Self {
        match value {
            wire::HourCycleSetting::Auto => Self::Auto,
            wire::HourCycleSetting::H12 => Self::H12,
            wire::HourCycleSetting::H24 => Self::H24,
        }
    }
}
impl From<HourCycleSetting> for wire::HourCycleSetting {
    fn from(value: HourCycleSetting) -> Self {
        match value {
            HourCycleSetting::Auto => Self::Auto,
            HourCycleSetting::H12 => Self::H12,
            HourCycleSetting::H24 => Self::H24,
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum FirstDayOfWeekSetting {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "monday")]
    Monday,
    #[serde(rename = "tuesday")]
    Tuesday,
    #[serde(rename = "wednesday")]
    Wednesday,
    #[serde(rename = "thursday")]
    Thursday,
    #[serde(rename = "friday")]
    Friday,
    #[serde(rename = "saturday")]
    Saturday,
    #[serde(rename = "sunday")]
    Sunday,
}
impl From<wire::FirstDayOfWeekSetting> for FirstDayOfWeekSetting {
    fn from(value: wire::FirstDayOfWeekSetting) -> Self {
        match value {
            wire::FirstDayOfWeekSetting::Auto => Self::Auto,
            wire::FirstDayOfWeekSetting::Monday => Self::Monday,
            wire::FirstDayOfWeekSetting::Tuesday => Self::Tuesday,
            wire::FirstDayOfWeekSetting::Wednesday => Self::Wednesday,
            wire::FirstDayOfWeekSetting::Thursday => Self::Thursday,
            wire::FirstDayOfWeekSetting::Friday => Self::Friday,
            wire::FirstDayOfWeekSetting::Saturday => Self::Saturday,
            wire::FirstDayOfWeekSetting::Sunday => Self::Sunday,
        }
    }
}
impl From<FirstDayOfWeekSetting> for wire::FirstDayOfWeekSetting {
    fn from(value: FirstDayOfWeekSetting) -> Self {
        match value {
            FirstDayOfWeekSetting::Auto => Self::Auto,
            FirstDayOfWeekSetting::Monday => Self::Monday,
            FirstDayOfWeekSetting::Tuesday => Self::Tuesday,
            FirstDayOfWeekSetting::Wednesday => Self::Wednesday,
            FirstDayOfWeekSetting::Thursday => Self::Thursday,
            FirstDayOfWeekSetting::Friday => Self::Friday,
            FirstDayOfWeekSetting::Saturday => Self::Saturday,
            FirstDayOfWeekSetting::Sunday => Self::Sunday,
        }
    }
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct ResidentEnabled(bool);
impl Default for ResidentEnabled {
    fn default() -> Self {
        Self(true)
    }
}
impl From<wire::ResidentEnabled> for ResidentEnabled {
    fn from(value: wire::ResidentEnabled) -> Self {
        Self(bool::from(value))
    }
}
impl From<ResidentEnabled> for wire::ResidentEnabled {
    fn from(value: ResidentEnabled) -> Self {
        if value.0 {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct PrewarmEnabled(bool);
impl Default for PrewarmEnabled {
    fn default() -> Self {
        Self(true)
    }
}
impl From<wire::PrewarmEnabled> for PrewarmEnabled {
    fn from(value: wire::PrewarmEnabled) -> Self {
        Self(bool::from(value))
    }
}
impl From<PrewarmEnabled> for wire::PrewarmEnabled {
    fn from(value: PrewarmEnabled) -> Self {
        if value.0 {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct PrewarmOnBattery(bool);
impl From<wire::PrewarmOnBattery> for PrewarmOnBattery {
    fn from(value: wire::PrewarmOnBattery) -> Self {
        Self(bool::from(value))
    }
}
impl From<PrewarmOnBattery> for wire::PrewarmOnBattery {
    fn from(value: PrewarmOnBattery) -> Self {
        if value.0 {
            Self::Allowed
        } else {
            Self::Blocked
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct HotkeyChain(Uuid);
impl From<ProtocolObjectId> for HotkeyChain {
    fn from(value: ProtocolObjectId) -> Self {
        Self(value.0)
    }
}
impl From<HotkeyChain> for ProtocolObjectId {
    fn from(value: HotkeyChain) -> Self {
        Self(value.0)
    }
}
#[derive(Clone, Copy, Serialize)]
pub(super) struct HotkeyBinding {
    #[serde(rename = "modifiers")]
    modifiers: u8,
    #[serde(rename = "key")]
    key: u8,
}
impl<'de> Deserialize<'de> for HotkeyBinding {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Binding {
            modifiers: u8,
            key: u8,
        }
        let value = Binding::deserialize(deserializer)?;
        if value.modifiers & !15 != 0 || value.key == 0 {
            return Err(serde::de::Error::custom("invalid hotkey binding"));
        }
        Ok(Self {
            modifiers: value.modifiers,
            key: value.key,
        })
    }
}
impl From<wire::HotkeyBinding> for HotkeyBinding {
    fn from(value: wire::HotkeyBinding) -> Self {
        Self {
            modifiers: value.modifiers,
            key: value.key,
        }
    }
}
impl From<HotkeyBinding> for wire::HotkeyBinding {
    fn from(value: HotkeyBinding) -> Self {
        Self {
            modifiers: value.modifiers,
            key: value.key,
        }
    }
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct HotkeyBindings {
    #[serde(rename = "reserve")]
    reserve: Option<HotkeyBinding>,
    #[serde(rename = "start")]
    start: Option<HotkeyBinding>,
    #[serde(rename = "immediate")]
    immediate: Option<HotkeyBinding>,
    #[serde(rename = "report")]
    report: Option<HotkeyBinding>,
}
impl Default for HotkeyBindings {
    fn default() -> Self {
        let chord = |key| Some(HotkeyBinding { modifiers: 7, key });
        Self {
            reserve: chord(b'R'),
            start: chord(b'S'),
            immediate: chord(b'I'),
            report: chord(b'P'),
        }
    }
}
impl From<wire::HotkeyBindings> for HotkeyBindings {
    fn from(value: wire::HotkeyBindings) -> Self {
        Self {
            reserve: value.reserve.map(Into::into),
            start: value.start.map(Into::into),
            immediate: value.immediate.map(Into::into),
            report: value.report.map(Into::into),
        }
    }
}
impl From<HotkeyBindings> for wire::HotkeyBindings {
    fn from(value: HotkeyBindings) -> Self {
        Self {
            reserve: value.reserve.map(Into::into),
            start: value.start.map(Into::into),
            immediate: value.immediate.map(Into::into),
            report: value.report.map(Into::into),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn title_retention_historical_bytes() {
        for (json, expected) in [
            (r#""forever""#, wire::TitleRetention::Forever),
            (r#""30d""#, wire::TitleRetention::Days30),
            (r#""90d""#, wire::TitleRetention::Days90),
            (r#""365d""#, wire::TitleRetention::Days365),
        ] {
            let stored: TitleRetention = serde_json::from_str(json).expect("historical JSON");
            assert_eq!(
                serde_json::to_vec(&stored).expect("encode"),
                json.as_bytes()
            );
            let value = wire::TitleRetention::from(stored);
            assert_eq!(value, expected);
            assert_eq!(
                serde_json::to_vec(&TitleRetention::from(value)).expect("encode converted"),
                json.as_bytes()
            );
        }
    }
    #[test]
    fn ui_language_setting_historical_bytes() {
        for (json, expected) in [
            (r#""auto""#, wire::UiLanguageSetting::Auto),
            (r#""zh-CN""#, wire::UiLanguageSetting::ZhCn),
            (r#""en""#, wire::UiLanguageSetting::En),
        ] {
            let stored: UiLanguageSetting = serde_json::from_str(json).expect("historical JSON");
            assert_eq!(
                serde_json::to_vec(&stored).expect("encode"),
                json.as_bytes()
            );
            let value = wire::UiLanguageSetting::from(stored);
            assert_eq!(value, expected);
            assert_eq!(
                serde_json::to_vec(&UiLanguageSetting::from(value)).expect("encode converted"),
                json.as_bytes()
            );
        }
    }
    #[test]
    fn hour_cycle_setting_historical_bytes() {
        for (json, expected) in [
            (r#""auto""#, wire::HourCycleSetting::Auto),
            (r#""h12""#, wire::HourCycleSetting::H12),
            (r#""h24""#, wire::HourCycleSetting::H24),
        ] {
            let stored: HourCycleSetting = serde_json::from_str(json).expect("historical JSON");
            assert_eq!(
                serde_json::to_vec(&stored).expect("encode"),
                json.as_bytes()
            );
            let value = wire::HourCycleSetting::from(stored);
            assert_eq!(value, expected);
            assert_eq!(
                serde_json::to_vec(&HourCycleSetting::from(value)).expect("encode converted"),
                json.as_bytes()
            );
        }
    }
    #[test]
    fn first_day_of_week_setting_historical_bytes() {
        for (json, expected) in [
            (r#""auto""#, wire::FirstDayOfWeekSetting::Auto),
            (r#""monday""#, wire::FirstDayOfWeekSetting::Monday),
            (r#""tuesday""#, wire::FirstDayOfWeekSetting::Tuesday),
            (r#""wednesday""#, wire::FirstDayOfWeekSetting::Wednesday),
            (r#""thursday""#, wire::FirstDayOfWeekSetting::Thursday),
            (r#""friday""#, wire::FirstDayOfWeekSetting::Friday),
            (r#""saturday""#, wire::FirstDayOfWeekSetting::Saturday),
            (r#""sunday""#, wire::FirstDayOfWeekSetting::Sunday),
        ] {
            let stored: FirstDayOfWeekSetting =
                serde_json::from_str(json).expect("historical JSON");
            assert_eq!(
                serde_json::to_vec(&stored).expect("encode"),
                json.as_bytes()
            );
            let value = wire::FirstDayOfWeekSetting::from(stored);
            assert_eq!(value, expected);
            assert_eq!(
                serde_json::to_vec(&FirstDayOfWeekSetting::from(value)).expect("encode converted"),
                json.as_bytes()
            );
        }
    }
    #[test]
    fn resident_enabled_historical_bytes() {
        for (json, expected) in [
            ("true", wire::ResidentEnabled::Enabled),
            ("false", wire::ResidentEnabled::Disabled),
        ] {
            let stored: ResidentEnabled = serde_json::from_str(json).expect("historical JSON");
            assert_eq!(
                serde_json::to_vec(&stored).expect("encode"),
                json.as_bytes()
            );
            let value = wire::ResidentEnabled::from(stored);
            assert_eq!(value, expected);
            assert_eq!(
                serde_json::to_vec(&ResidentEnabled::from(value)).expect("encode converted"),
                json.as_bytes()
            );
        }
    }
    #[test]
    fn prewarm_enabled_historical_bytes() {
        for (json, expected) in [
            ("true", wire::PrewarmEnabled::Enabled),
            ("false", wire::PrewarmEnabled::Disabled),
        ] {
            let stored: PrewarmEnabled = serde_json::from_str(json).expect("historical JSON");
            assert_eq!(
                serde_json::to_vec(&stored).expect("encode"),
                json.as_bytes()
            );
            let value = wire::PrewarmEnabled::from(stored);
            assert_eq!(value, expected);
            assert_eq!(
                serde_json::to_vec(&PrewarmEnabled::from(value)).expect("encode converted"),
                json.as_bytes()
            );
        }
    }
    #[test]
    fn prewarm_on_battery_historical_bytes() {
        for (json, expected) in [
            ("true", wire::PrewarmOnBattery::Allowed),
            ("false", wire::PrewarmOnBattery::Blocked),
        ] {
            let stored: PrewarmOnBattery = serde_json::from_str(json).expect("historical JSON");
            assert_eq!(
                serde_json::to_vec(&stored).expect("encode"),
                json.as_bytes()
            );
            let value = wire::PrewarmOnBattery::from(stored);
            assert_eq!(value, expected);
            assert_eq!(
                serde_json::to_vec(&PrewarmOnBattery::from(value)).expect("encode converted"),
                json.as_bytes()
            );
        }
    }
    #[test]
    fn hotkeys_historical_bytes() {
        for json in [
            r#"{"reserve":{"modifiers":7,"key":82},"start":{"modifiers":7,"key":83},"immediate":{"modifiers":7,"key":73},"report":{"modifiers":7,"key":80}}"#,
            r#"{"reserve":null,"start":{"modifiers":3,"key":112},"immediate":null,"report":null}"#,
        ] {
            let stored: HotkeyBindings = serde_json::from_str(json).expect("historical JSON");
            assert_eq!(
                serde_json::to_vec(&stored).expect("encode"),
                json.as_bytes()
            );
            let value = wire::HotkeyBindings::from(stored);
            assert_eq!(
                serde_json::to_vec(&HotkeyBindings::from(value)).expect("encode converted"),
                json.as_bytes()
            );
        }
    }
    #[test]
    fn hotkey_chain_historical_bytes() {
        for json in [r#""71f5a800-423a-4000-8000-000000000001""#, "null"] {
            let stored: Option<HotkeyChain> = serde_json::from_str(json).expect("historical JSON");
            assert_eq!(
                serde_json::to_vec(&stored).expect("encode"),
                json.as_bytes()
            );
            let value = stored.map(ProtocolObjectId::from);
            assert_eq!(
                serde_json::to_vec(&value.map(HotkeyChain::from)).expect("encode converted"),
                json.as_bytes()
            );
        }
        assert!(serde_json::from_str::<HotkeyChain>(r#""invalid""#).is_err());
    }
    #[test]
    fn hotkey_defaults_and_validation_preserve_historical_reads() {
        let stored: HotkeyBindings = serde_json::from_str("{}").expect("default bindings");
        assert_eq!(
            wire::HotkeyBindings::from(stored),
            wire::HotkeyBindings::default()
        );
        let stored: HotkeyBindings =
            serde_json::from_str(r#"{"reserve":null,"extra":true}"#).expect("partial bindings");
        let value = wire::HotkeyBindings::from(stored);
        assert!(value.reserve.is_none());
        assert_eq!(value.start, wire::HotkeyBindings::default().start);
        for json in [
            r#"{"modifiers":16,"key":82}"#,
            r#"{"modifiers":7,"key":0}"#,
            r#"{"modifiers":7,"key":256}"#,
            r#"{"modifiers":7,"key":82,"extra":true}"#,
        ] {
            assert!(
                serde_json::from_str::<HotkeyBinding>(json).is_err(),
                "{json}"
            );
        }
    }
}
