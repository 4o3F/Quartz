//! Stored UI preferences and their effective presentation values.
use crate::state::{HourCycle, LocaleSettings, UiLanguage, Weekday};
use serde::{Deserialize, Serialize};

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
    fn resolve(self, system: Option<HourCycle>) -> Option<HourCycle> {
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
    fn resolve(self, system: Option<Weekday>) -> Option<Weekday> {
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
/// Whether Quartz launches automatically when the user signs in to Windows (01 §8).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum AutostartEnabled {
    /// The current executable is registered in the Windows Run key.
    Enabled,
    /// Autostart is not registered for the current executable.
    #[default]
    Disabled,
}
impl From<bool> for AutostartEnabled {
    fn from(value: bool) -> Self {
        if value { Self::Enabled } else { Self::Disabled }
    }
}
impl From<AutostartEnabled> for bool {
    fn from(value: AutostartEnabled) -> Self {
        value == AutostartEnabled::Enabled
    }
}
/// Whether the UI remains running without a window.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum ResidentEnabled {
    /// Keep the UI process ready for the next open request.
    #[default]
    Enabled,
    /// Start the UI on demand and quit after its last window closes.
    Disabled,
}
impl From<bool> for ResidentEnabled {
    fn from(value: bool) -> Self {
        if value { Self::Enabled } else { Self::Disabled }
    }
}
impl From<ResidentEnabled> for bool {
    fn from(value: ResidentEnabled) -> Self {
        value == ResidentEnabled::Enabled
    }
}
/// Stored and effective resident policy.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResidentSettings {
    /// ui.resident.enabled, defaulting to true.
    pub enabled: ResidentEnabled,
}
/// Partial resident policy update.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResidentUpdate {
    /// Optional enablement change; explicit null is rejected.
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub enabled: Option<ResidentEnabled>,
}
/// Whether tray hover may launch a hidden UI process.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum PrewarmEnabled {
    /// Hover may launch a prewarm process.
    #[default]
    Enabled,
    /// Hover leaves the UI process stopped.
    Disabled,
}
impl From<bool> for PrewarmEnabled {
    fn from(value: bool) -> Self {
        if value { Self::Enabled } else { Self::Disabled }
    }
}
impl From<PrewarmEnabled> for bool {
    fn from(value: PrewarmEnabled) -> Self {
        value == PrewarmEnabled::Enabled
    }
}
/// Whether prewarming is allowed while the machine runs on battery.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum PrewarmOnBattery {
    /// Battery power permits prewarming.
    Allowed,
    /// Battery power prevents prewarming.
    #[default]
    Blocked,
}
impl From<bool> for PrewarmOnBattery {
    fn from(value: bool) -> Self {
        if value { Self::Allowed } else { Self::Blocked }
    }
}
impl From<PrewarmOnBattery> for bool {
    fn from(value: PrewarmOnBattery) -> Self {
        value == PrewarmOnBattery::Allowed
    }
}
/// Stored and effective prewarm policy; it does not depend on the system locale.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrewarmSettings {
    /// ui.prewarm.enabled, defaulting to true.
    pub enabled: PrewarmEnabled,
    /// ui.prewarm.on_battery, defaulting to false.
    pub on_battery: PrewarmOnBattery,
}
/// Partial prewarm updates; explicit null and non-boolean values are rejected.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrewarmUpdate {
    /// Optional enablement change.
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub enabled: Option<PrewarmEnabled>,
    /// Optional battery permission change.
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub on_battery: Option<PrewarmOnBattery>,
}
/// Stored UI preferences with defaults for absent rows.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiSettings {
    /// Keep the UI process running without a window.
    #[serde(default)]
    pub resident: ResidentSettings,
    /// Tray hover prewarming policy.
    #[serde(default)]
    pub prewarm: PrewarmSettings,
    /// Catalog preference.
    pub language: UiLanguageSetting,
    /// Clock preference.
    pub hour_cycle: HourCycleSetting,
    /// Weekday preference.
    pub first_day_of_week: FirstDayOfWeekSetting,
}
impl UiSettings {
    /// Resolves preferences using the system values read at core startup.
    #[must_use]
    pub fn resolve(self, system: EffectiveUiSettings) -> EffectiveUiSettings {
        let hour_cycle = self
            .hour_cycle
            .resolve(system.locale.map(|locale| locale.hour_cycle));
        let first_day_of_week = self
            .first_day_of_week
            .resolve(system.locale.map(|locale| locale.first_day_of_week));
        EffectiveUiSettings {
            resident: self.resident,
            prewarm: self.prewarm,
            ui_language: self.language.resolve(system.ui_language),
            locale: match hour_cycle {
                Some(hour_cycle) => first_day_of_week.map(|first_day_of_week| LocaleSettings {
                    hour_cycle,
                    first_day_of_week,
                }),
                None => None,
            },
        }
    }
}
/// Resolved values shared by the tray, state publisher, and settings replies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveUiSettings {
    /// Effective UI process lifetime policy.
    #[serde(default)]
    pub resident: ResidentSettings,
    /// Prewarming policy evaluated with the current power source on hover.
    #[serde(default)]
    pub prewarm: PrewarmSettings,
    /// Effective catalog.
    pub ui_language: UiLanguage,
    /// Absent when an automatic regional value could not be read.
    pub locale: Option<LocaleSettings>,
}
/// Empty settings.get body; like other empty read bodies it ignores unknown fields.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsGetRequest {}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum SelfregEnabled {
    /// Default since 2026-11-29: the protocol is on unless the user turns it off.
    #[default]
    Enabled,
    Disabled,
}
impl From<bool> for SelfregEnabled {
    fn from(value: bool) -> Self {
        if value { Self::Enabled } else { Self::Disabled }
    }
}
impl From<SelfregEnabled> for bool {
    fn from(value: SelfregEnabled) -> Self {
        value == SelfregEnabled::Enabled
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyAction {
    Reserve,
    Start,
    Immediate,
    Report,
}
impl HotkeyAction {
    pub const ALL: [Self; 4] = [Self::Reserve, Self::Start, Self::Immediate, Self::Report];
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyBindings {
    pub reserve: Option<HotkeyBinding>,
    pub start: Option<HotkeyBinding>,
    pub immediate: Option<HotkeyBinding>,
    pub report: Option<HotkeyBinding>,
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
    pub fn binding(self, action: HotkeyAction) -> Option<HotkeyBinding> {
        match action {
            HotkeyAction::Reserve => self.reserve,
            HotkeyAction::Start => self.start,
            HotkeyAction::Immediate => self.immediate,
            HotkeyAction::Report => self.report,
        }
    }
    pub fn update(&mut self, update: HotkeyBindingsUpdate) {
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
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HotkeyBindingsUpdate {
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub reserve: Option<Option<HotkeyBinding>>,
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub start: Option<Option<HotkeyBinding>>,
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub immediate: Option<Option<HotkeyBinding>>,
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub report: Option<Option<HotkeyBinding>>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HotkeyRegistrationResult {
    Registered,
    Failed { code: u32 },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyRegistration {
    pub action: HotkeyAction,
    pub binding: HotkeyBinding,
    pub result: HotkeyRegistrationResult,
}
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregSettings {
    #[serde(default)]
    pub enabled: SelfregEnabled,
    #[serde(default)]
    pub hotkey_chain: Option<crate::selfreg::ProtocolObjectId>,
    #[serde(default)]
    pub hotkeys: HotkeyBindings,
    #[serde(default)]
    pub hotkey_status: Vec<HotkeyRegistration>,
}
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfregUpdate {
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub hotkey_chain: Option<Option<crate::selfreg::ProtocolObjectId>>,
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub hotkeys: Option<HotkeyBindingsUpdate>,
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub enabled: Option<SelfregEnabled>,
}
/// Partial settings.set body with typed preferences and nested prewarm updates.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsSetRequest {
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub selfreg: Option<SelfregUpdate>,
    /// Optional Windows autostart update; explicit null is rejected.
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub autostart: Option<AutostartEnabled>,
    /// Optional title retention period update (`capture.title_retention`); explicit null is rejected.
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub title_retention: Option<TitleRetention>,
    /// Optional partial update to ui.resident.*.
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub resident: Option<ResidentUpdate>,
    /// Optional partial update to ui.prewarm.*.
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub prewarm: Option<PrewarmUpdate>,
    /// Optional ui.language update.
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub language: Option<UiLanguageSetting>,
    /// Optional ui.hour_cycle update.
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub hour_cycle: Option<HourCycleSetting>,
    /// Optional ui.first_day_of_week update.
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub first_day_of_week: Option<FirstDayOfWeekSetting>,
}
fn present_value<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}
/// Reply for both settings operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selfreg: Option<SelfregSettings>,
    /// Stored preferences.
    pub ui: UiSettings,
    /// Effective presentation values.
    pub effective: EffectiveUiSettings,
    /// Current Windows autostart state read from the registry at request time.
    #[serde(default)]
    pub autostart: AutostartEnabled,
    /// Configured window and browser tab title retention period (03 §6).
    #[serde(default)]
    pub title_retention: TitleRetention,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_requests_reject_unknown_fields_at_every_update_level() {
        for body in [
            serde_json::json!({"extra": true}),
            serde_json::json!({"resident": {"extra": true}}),
            serde_json::json!({"prewarm": {"extra": true}}),
            serde_json::json!({"selfreg": {"extra": true}}),
            serde_json::json!({"selfreg": {"hotkeys": {"extra": true}}}),
        ] {
            assert!(
                serde_json::from_value::<SettingsSetRequest>(body.clone()).is_err(),
                "{body}"
            );
        }
        // Empty read bodies stay tolerant of unknown fields, like other empty reads.
        assert!(
            serde_json::from_value::<SettingsGetRequest>(serde_json::json!({"extra": true}))
                .is_ok()
        );
        assert!(
            serde_json::from_value::<ResidentSettings>(
                serde_json::json!({"enabled": true, "extra": true})
            )
            .is_ok()
        );
        assert!(
            serde_json::from_value::<PrewarmSettings>(
                serde_json::json!({"enabled": true, "on_battery": false, "extra": true})
            )
            .is_ok()
        );
    }

    #[test]
    fn setting_wire_values_and_partial_update_validation() {
        let update: SettingsSetRequest = serde_json::from_value(serde_json::json!({"language":"zh-CN", "hour_cycle":"h12", "first_day_of_week":"sunday"})).expect("typed update");
        assert_eq!(update.language, Some(UiLanguageSetting::ZhCn));
        assert_eq!(update.hour_cycle, Some(HourCycleSetting::H12));
        assert_eq!(
            update.first_day_of_week,
            Some(FirstDayOfWeekSetting::Sunday)
        );
        assert_eq!(
            serde_json::to_value(SettingsSetRequest::default()).expect("empty update"),
            serde_json::json!({})
        );
        for body in [
            serde_json::json!({"autostart":null}),
            serde_json::json!({"autostart":"yes"}),
            serde_json::json!({"language":null}),
            serde_json::json!({"language":"fr"}),
            serde_json::json!({"hour_cycle":24}),
            serde_json::json!({"first_day_of_week":"noday"}),
        ] {
            assert!(serde_json::from_value::<SettingsSetRequest>(body).is_err());
        }
    }
    #[test]
    fn autostart_wire_values_round_trip_and_default_additively() {
        let enabled: SettingsSetRequest =
            serde_json::from_value(serde_json::json!({"autostart": true})).expect("enable");
        assert_eq!(enabled.autostart, Some(AutostartEnabled::Enabled));
        assert_eq!(
            serde_json::to_value(enabled).expect("serialize enable"),
            serde_json::json!({"autostart": true})
        );
        let disabled: SettingsSetRequest =
            serde_json::from_value(serde_json::json!({"autostart": false})).expect("disable");
        assert_eq!(disabled.autostart, Some(AutostartEnabled::Disabled));
        assert_eq!(
            serde_json::to_value(disabled).expect("serialize disable"),
            serde_json::json!({"autostart": false})
        );
        let legacy_response: SettingsResponse = serde_json::from_value(serde_json::json!({
            "ui": {
                "language": "auto",
                "hour_cycle": "auto",
                "first_day_of_week": "auto"
            },
            "effective": {
                "ui_language": "en",
                "locale": null
            }
        }))
        .expect("legacy response without autostart");
        assert_eq!(legacy_response.autostart, AutostartEnabled::Disabled);
        assert_eq!(legacy_response.title_retention, TitleRetention::Forever);
    }
    #[test]
    fn title_retention_wire_values_round_trip_and_reject_null_and_unknown_values() {
        for (wire, expected, expected_days) in [
            ("forever", TitleRetention::Forever, None),
            ("30d", TitleRetention::Days30, Some(RETENTION_DAYS_30)),
            ("90d", TitleRetention::Days90, Some(RETENTION_DAYS_90)),
            ("365d", TitleRetention::Days365, Some(RETENTION_DAYS_365)),
        ] {
            let parsed: SettingsSetRequest =
                serde_json::from_value(serde_json::json!({"title_retention": wire}))
                    .expect("valid retention");
            assert_eq!(parsed.title_retention, Some(expected));
            assert_eq!(expected.days(), expected_days);
            assert_eq!(
                serde_json::to_value(parsed).expect("serialize retention"),
                serde_json::json!({"title_retention": wire})
            );
        }
        assert_eq!(TitleRetention::default(), TitleRetention::Forever);
        for body in [
            serde_json::json!({"title_retention": null}),
            serde_json::json!({"title_retention": "7d"}),
            serde_json::json!({"title_retention": 90}),
        ] {
            assert!(
                serde_json::from_value::<SettingsSetRequest>(body).is_err(),
                "invalid title_retention must fail"
            );
        }
    }
    #[test]
    fn explicit_preferences_override_system_and_auto_preserves_it() {
        let system = EffectiveUiSettings {
            resident: Default::default(),
            prewarm: Default::default(),
            ui_language: UiLanguage::English,
            locale: Some(LocaleSettings {
                hour_cycle: HourCycle::H24,
                first_day_of_week: Weekday::Monday,
            }),
        };
        assert_eq!(UiSettings::default().resolve(system), system);
        let settings = UiSettings {
            resident: Default::default(),
            prewarm: Default::default(),
            language: UiLanguageSetting::ZhCn,
            hour_cycle: HourCycleSetting::H12,
            first_day_of_week: FirstDayOfWeekSetting::Sunday,
        };
        assert_eq!(
            settings.resolve(system),
            EffectiveUiSettings {
                resident: Default::default(),
                prewarm: Default::default(),
                ui_language: UiLanguage::SimplifiedChinese,
                locale: Some(LocaleSettings {
                    hour_cycle: HourCycle::H12,
                    first_day_of_week: Weekday::Sunday
                })
            }
        );
        let unavailable = EffectiveUiSettings {
            locale: None,
            ..system
        };
        assert_eq!(UiSettings::default().resolve(unavailable).locale, None);
        assert!(settings.resolve(unavailable).locale.is_some());
        assert_eq!(
            UiLanguageSetting::En.resolve(UiLanguage::SimplifiedChinese),
            UiLanguage::English
        );
    }
    #[test]
    fn hotkey_defaults_partial_updates_clearing_and_status_round_trip() {
        let mut bindings = HotkeyBindings::default();
        for (action, key) in HotkeyAction::ALL.into_iter().zip(*b"RSIP") {
            assert_eq!(
                bindings.binding(action),
                Some(HotkeyBinding { modifiers: 7, key })
            );
        }
        let update: SettingsSetRequest = serde_json::from_value(serde_json::json!({
            "selfreg": {
                "hotkey_chain": null,
                "hotkeys": {
                    "reserve": null,
                    "report": null,
                    "start": { "modifiers": 3, "key": 112 }
                }
            }
        }))
        .expect("update");
        let update = update.selfreg.expect("selfreg");
        assert_eq!(update.hotkey_chain, Some(None));
        bindings.update(update.hotkeys.expect("bindings"));
        assert!(bindings.reserve.is_none() && bindings.report.is_none());
        assert_eq!(bindings.start.expect("start").key, 112);
        let status = HotkeyRegistration {
            action: HotkeyAction::Start,
            binding: HotkeyBinding {
                modifiers: 7,
                key: b'S',
            },
            result: HotkeyRegistrationResult::Failed { code: 1409 },
        };
        assert_eq!(
            serde_json::from_value::<HotkeyRegistration>(
                serde_json::to_value(status).expect("encode")
            )
            .expect("decode"),
            status
        );
        let legacy: SelfregSettings =
            serde_json::from_value(serde_json::json!({"enabled":true})).expect("legacy");
        assert_eq!(legacy.hotkeys, HotkeyBindings::default());
        assert!(legacy.hotkey_chain.is_none() && legacy.hotkey_status.is_empty());
    }
    #[test]
    fn hotkey_settings_reject_invalid_modifiers_keys_and_chain_identities() {
        for value in [
            serde_json::json!({"modifiers":16,"key":82}),
            serde_json::json!({"modifiers":7,"key":0}),
            serde_json::json!({"modifiers":7,"key":256}),
        ] {
            assert!(serde_json::from_value::<HotkeyBinding>(value).is_err());
        }
        assert!(
            serde_json::from_value::<SettingsSetRequest>(
                serde_json::json!({"selfreg":{"hotkey_chain":"not-a-uuid"}})
            )
            .is_err()
        );
        assert!(
            serde_json::from_value::<SettingsSetRequest>(
                serde_json::json!({"selfreg":{"hotkeys":null}})
            )
            .is_err()
        );
    }
}
