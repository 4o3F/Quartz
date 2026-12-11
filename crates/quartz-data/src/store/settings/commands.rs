use quartz_types::{
    FirstDayOfWeekSetting, HotkeyBinding, HourCycleSetting, TitleRetention, UiLanguageSetting, Uuid,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ResidentPatch {
    pub enabled: Option<bool>,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PrewarmPatch {
    pub enabled: Option<bool>,
    pub on_battery: Option<bool>,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct HotkeyBindingsPatch {
    pub reserve: Option<Option<HotkeyBinding>>,
    pub start: Option<Option<HotkeyBinding>>,
    pub immediate: Option<Option<HotkeyBinding>>,
    pub report: Option<Option<HotkeyBinding>>,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SelfregSettingsPatch {
    pub enabled: Option<bool>,
    pub hotkey_chain: Option<Option<Uuid>>,
    pub hotkeys: Option<HotkeyBindingsPatch>,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct McpPatch {
    pub enabled: Option<bool>,
    pub privacy: Option<quartz_types::McpPrivacy>,
    pub allow_write: Option<bool>,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SettingsPatch {
    pub mcp: Option<McpPatch>,
    pub title_retention: Option<TitleRetention>,
    pub resident: Option<ResidentPatch>,
    pub prewarm: Option<PrewarmPatch>,
    pub language: Option<UiLanguageSetting>,
    pub hour_cycle: Option<HourCycleSetting>,
    pub first_day_of_week: Option<FirstDayOfWeekSetting>,
    pub selfreg: Option<SelfregSettingsPatch>,
}
