use super::commands;
use quartz_schema::{selfreg::ProtocolObjectId, settings as wire};
use quartz_types::{HotkeyBinding, Uuid};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct ResidentEnabled(bool);
impl Default for ResidentEnabled {
    fn default() -> Self {
        Self(true)
    }
}
impl From<bool> for ResidentEnabled {
    fn from(value: bool) -> Self {
        Self(value)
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
impl From<bool> for PrewarmEnabled {
    fn from(value: bool) -> Self {
        Self(value)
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
impl From<bool> for PrewarmOnBattery {
    fn from(value: bool) -> Self {
        Self(value)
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
impl From<Uuid> for HotkeyChain {
    fn from(value: Uuid) -> Self {
        Self(value)
    }
}
impl From<HotkeyChain> for ProtocolObjectId {
    fn from(value: HotkeyChain) -> Self {
        Self(value.0)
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
impl HotkeyBindings {
    pub(super) fn update(&mut self, update: commands::HotkeyBindingsPatch) {
        if let Some(value) = update.reserve {
            self.reserve = value;
        }
        if let Some(value) = update.start {
            self.start = value;
        }
        if let Some(value) = update.immediate {
            self.immediate = value;
        }
        if let Some(value) = update.report {
            self.report = value;
        }
    }
}
impl From<HotkeyBindings> for wire::HotkeyBindings {
    fn from(value: HotkeyBindings) -> Self {
        Self {
            reserve: value.reserve,
            start: value.start,
            immediate: value.immediate,
            report: value.report,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use quartz_types::{
        FirstDayOfWeekSetting, HourCycleSetting, TitleRetention, UiLanguageSetting,
    };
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
            assert_eq!(stored, expected);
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
            assert_eq!(stored, expected);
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
            assert_eq!(stored, expected);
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
            assert_eq!(stored, expected);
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
                serde_json::to_vec(&ResidentEnabled::from(bool::from(value)))
                    .expect("encode converted"),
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
                serde_json::to_vec(&PrewarmEnabled::from(bool::from(value)))
                    .expect("encode converted"),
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
                serde_json::to_vec(&PrewarmOnBattery::from(bool::from(value)))
                    .expect("encode converted"),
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
                serde_json::to_vec(&value).expect("encode converted"),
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
                serde_json::to_vec(&value.map(|id| HotkeyChain::from(id.0)))
                    .expect("encode converted"),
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
