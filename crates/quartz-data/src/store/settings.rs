//! Typed JSON access to configuration and persisted scheduler deadlines.
use super::{ReadOnlyStore, Store, schema::settings, versions::BumpVersionError};
use diesel::{ExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl, SqliteConnection};
use quartz_domain::{
    calendar::DayStartOffset,
    capture::{SchedulerKind, UtcInstant},
};
use quartz_schema::settings::{
    McpPrivacy, McpSettings, PrewarmSettings, ResidentSettings, UiSettings,
};
use quartz_types::{FirstDayOfWeekSetting, HourCycleSetting, TitleRetention, UiLanguageSetting};
use serde::{Serialize, de::DeserializeOwned};

pub mod commands;
mod persisted;
use commands::{SelfregSettingsPatch, SettingsPatch};

/// Every supported settings row, including the obsolete recovery marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKey {
    MetadataVersion,
    StatsPolicyVersion,
    DeviceId,
    DayStartOffset,
    MaintenanceDeadline,
    IdleDeadline,
    RemovedPrivacyContextDeadline,
    MidnightDeadline,
    CaptureTitleRetention,
    UiResidentEnabled,
    UiPrewarmEnabled,
    UiPrewarmOnBattery,
    UiLanguage,
    UiHourCycle,
    UiFirstDayOfWeek,
    McpEnabled,
    McpPrivacy,
    McpAllowWrite,
    SelfregEnabled,
    SelfregHotkeyChain,
    SelfregHotkeys,
}
impl SettingKey {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MetadataVersion => "metadata_version",
            Self::StatsPolicyVersion => "stats_policy_version",
            Self::DeviceId => "device_id",
            Self::DayStartOffset => "day.start_offset_min",
            Self::MaintenanceDeadline => "capture.deadline.maintenance",
            Self::IdleDeadline => "capture.deadline.idle",
            Self::RemovedPrivacyContextDeadline => "capture.deadline.privacy_context",
            Self::MidnightDeadline => "capture.deadline.midnight",
            Self::CaptureTitleRetention => "capture.title_retention",
            Self::UiResidentEnabled => "ui.resident.enabled",
            Self::UiPrewarmEnabled => "ui.prewarm.enabled",
            Self::UiPrewarmOnBattery => "ui.prewarm.on_battery",
            Self::UiLanguage => "ui.language",
            Self::UiHourCycle => "ui.hour_cycle",
            Self::UiFirstDayOfWeek => "ui.first_day_of_week",
            Self::McpEnabled => "mcp.enabled",
            Self::McpPrivacy => "mcp.privacy",
            Self::McpAllowWrite => "mcp.allow_write",
            Self::SelfregEnabled => "selfreg.enabled",
            Self::SelfregHotkeyChain => "selfreg.hotkey_chain",
            Self::SelfregHotkeys => "selfreg.hotkeys",
        }
    }
    pub fn deadline(owner: SchedulerKind) -> Self {
        match owner {
            SchedulerKind::Maintenance => Self::MaintenanceDeadline,
            SchedulerKind::Idle => Self::IdleDeadline,
            SchedulerKind::Midnight => Self::MidnightDeadline,
        }
    }
}
impl std::fmt::Display for SettingKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub enum AccessSettingError {
    #[snafu(display("could not version UI settings"))]
    Version { source: Box<BumpVersionError> },
    #[snafu(display("could not access setting"))]
    Database { source: diesel::result::Error },
    #[snafu(display("invalid JSON value for setting {key}"))]
    Json {
        key: SettingKey,
        source: serde_json::Error,
    },
    #[snafu(display("invalid scheduler deadline for setting {key}"))]
    Deadline {
        key: SettingKey,
        source: quartz_domain::capture::AdvanceTimeError,
    },
    #[snafu(display("day start offset must be between 0 and 720 minutes"))]
    DayStartOffset,
    #[snafu(display("statistics policy version must be nonnegative"))]
    StatsPolicyVersion,
    #[snafu(display("metadata version must be nonnegative"))]
    MetadataVersion,
}
impl From<diesel::result::Error> for AccessSettingError {
    fn from(source: diesel::result::Error) -> Self {
        Self::Database { source }
    }
}
/// Whether a settings update changed `capture.title_retention`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionChange {
    Unchanged,
    Changed,
}
/// Committed settings values returned by `Store::update_settings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdatedSettings {
    pub mcp: McpSettings,
    pub ui: UiSettings,
    pub title_retention: TitleRetention,
    pub retention_changed: RetentionChange,
}
pub struct Settings<'connection> {
    connection: &'connection mut SqliteConnection,
}
impl<'connection> Settings<'connection> {
    pub fn new(connection: &'connection mut SqliteConnection) -> Self {
        Self { connection }
    }
}
/// Missing day offset means local midnight (03 §1).
pub(crate) const DEFAULT_DAY_START_OFFSET_MIN: i64 = DayStartOffset::MIDNIGHT.minutes();
/// Maximum logical day offset in minutes (03 §1).
#[cfg(test)]
pub(crate) const MAX_DAY_START_OFFSET_MIN: i64 = DayStartOffset::MAX_MINUTES;
impl Settings<'_> {
    fn mcp_value<T: DeserializeOwned + Default>(
        &mut self,
        key: SettingKey,
    ) -> Result<T, AccessSettingError> {
        match self.get::<T>(key) {
            Ok(value) => Ok(value.unwrap_or_default()),
            Err(error @ AccessSettingError::Json { .. }) => {
                tracing::warn!(%key, %error, "using default for corrupt MCP setting");
                Ok(T::default())
            }
            Err(error) => Err(error),
        }
    }
    fn mcp(&mut self) -> Result<McpSettings, AccessSettingError> {
        Ok(McpSettings {
            enabled: self.mcp_value::<bool>(SettingKey::McpEnabled)?,
            privacy: self.mcp_value::<McpPrivacy>(SettingKey::McpPrivacy)?,
            allow_write: self.mcp_value::<bool>(SettingKey::McpAllowWrite)?,
        })
    }
    fn update_mcp(&mut self, update: commands::McpPatch) -> Result<(), AccessSettingError> {
        if let Some(value) = update.enabled {
            self.put(SettingKey::McpEnabled, &value)?;
        }
        if let Some(value) = update.privacy {
            self.put(SettingKey::McpPrivacy, &value)?;
        }
        if let Some(value) = update.allow_write {
            self.put(SettingKey::McpAllowWrite, &value)?;
        }
        Ok(())
    }
    pub(crate) fn selfreg_enabled(&mut self) -> Result<bool, AccessSettingError> {
        Ok(self.get(SettingKey::SelfregEnabled)?.unwrap_or(true))
    }

    pub(crate) fn put_selfreg_enabled(&mut self, enabled: bool) -> Result<(), AccessSettingError> {
        self.put(SettingKey::SelfregEnabled, &enabled)
    }

    fn selfreg(&mut self) -> Result<quartz_schema::settings::SelfregSettings, AccessSettingError> {
        Ok(quartz_schema::settings::SelfregSettings {
            enabled: self.selfreg_enabled()?.into(),
            hotkey_chain: self
                .get::<Option<persisted::HotkeyChain>>(SettingKey::SelfregHotkeyChain)?
                .flatten()
                .map(Into::into),
            hotkeys: self
                .get::<persisted::HotkeyBindings>(SettingKey::SelfregHotkeys)?
                .unwrap_or_default()
                .into(),
            hotkey_status: Vec::new(),
        })
    }
    fn update_selfreg(&mut self, update: &SelfregSettingsPatch) -> Result<(), AccessSettingError> {
        if let Some(value) = update.enabled {
            self.put_selfreg_enabled(value)?;
        }
        if let Some(value) = &update.hotkey_chain {
            self.put(
                SettingKey::SelfregHotkeyChain,
                &value.clone().map(persisted::HotkeyChain::from),
            )?;
        }
        if let Some(value) = update.hotkeys {
            let mut bindings = self
                .get::<persisted::HotkeyBindings>(SettingKey::SelfregHotkeys)?
                .unwrap_or_default();
            bindings.update(value);
            self.put(SettingKey::SelfregHotkeys, &bindings)?;
        }
        Ok(())
    }
    fn get<T: DeserializeOwned>(
        &mut self,
        key: SettingKey,
    ) -> Result<Option<T>, AccessSettingError> {
        self.raw(key)?
            .map(|value| {
                serde_json::from_str(&value)
                    .map_err(|source| AccessSettingError::Json { key, source })
            })
            .transpose()
    }
    fn put<T: Serialize + ?Sized>(
        &mut self,
        key: SettingKey,
        value: &T,
    ) -> Result<(), AccessSettingError> {
        let value = serde_json::to_string(value)
            .map_err(|source| AccessSettingError::Json { key, source })?;
        self.put_raw(key, &value)?;
        Ok(())
    }
    fn raw(&mut self, key: SettingKey) -> Result<Option<String>, diesel::result::Error> {
        settings::table
            .find(key.as_str())
            .select(settings::value)
            .first(self.connection)
            .optional()
    }
    fn put_raw(&mut self, key: SettingKey, value: &str) -> Result<(), diesel::result::Error> {
        diesel::insert_into(settings::table)
            .values((settings::key.eq(key.as_str()), settings::value.eq(value)))
            .on_conflict(settings::key)
            .do_update()
            .set(settings::value.eq(value))
            .execute(self.connection)?;
        Ok(())
    }
    pub(crate) fn contains(&mut self, key: SettingKey) -> Result<bool, diesel::result::Error> {
        Ok(self.raw(key)?.is_some())
    }
    pub(crate) fn remove(&mut self, key: SettingKey) -> Result<(), diesel::result::Error> {
        diesel::delete(settings::table.find(key.as_str())).execute(self.connection)?;
        Ok(())
    }
    pub(super) fn device_id(&mut self) -> Result<Option<String>, AccessSettingError> {
        self.get(SettingKey::DeviceId)
    }
    pub(super) fn put_device_id(&mut self, value: &str) -> Result<(), AccessSettingError> {
        self.put(SettingKey::DeviceId, value)
    }
    /// Databases without a statistics policy counter start at version zero.
    pub(super) fn stats_policy_version(&mut self) -> Result<i64, AccessSettingError> {
        let value = self
            .get::<i64>(SettingKey::StatsPolicyVersion)?
            .unwrap_or(0);
        if value < 0 {
            return Err(AccessSettingError::StatsPolicyVersion);
        }
        Ok(value)
    }
    pub(super) fn metadata_version(&mut self) -> Result<i64, AccessSettingError> {
        let value = self.get(SettingKey::MetadataVersion)?.unwrap_or_default();
        if value < 0 {
            return Err(AccessSettingError::MetadataVersion);
        }
        Ok(value)
    }
    pub(super) fn put_metadata_version(&mut self, value: i64) -> Result<(), AccessSettingError> {
        if value < 0 {
            return Err(AccessSettingError::MetadataVersion);
        }
        self.put(SettingKey::MetadataVersion, &value)
    }
    pub(super) fn day_start_offset(&mut self) -> Result<DayStartOffset, AccessSettingError> {
        let value = self
            .get(SettingKey::DayStartOffset)?
            .unwrap_or(DEFAULT_DAY_START_OFFSET_MIN);
        DayStartOffset::try_from(value).map_err(|_| AccessSettingError::DayStartOffset)
    }
    #[cfg(any(test, feature = "test-support"))]
    fn validate_day_start_offset(value: i64) -> Result<(), AccessSettingError> {
        DayStartOffset::try_from(value)
            .map(|_| ())
            .map_err(|_| AccessSettingError::DayStartOffset)
    }
    #[cfg(any(test, feature = "test-support"))]
    fn put_day_start_offset(&mut self, value: i64) -> Result<(), AccessSettingError> {
        Self::validate_day_start_offset(value)?;
        self.put(SettingKey::DayStartOffset, &value)
    }
    pub(crate) fn deadline(
        &mut self,
        owner: SchedulerKind,
    ) -> Result<Option<UtcInstant>, AccessSettingError> {
        let key = SettingKey::deadline(owner);
        self.get::<i64>(key)?
            .map(|value| {
                UtcInstant::try_from(value)
                    .map_err(|source| AccessSettingError::Deadline { key, source })
            })
            .transpose()
    }
    pub fn put_deadline(
        &mut self,
        owner: SchedulerKind,
        at: UtcInstant,
    ) -> Result<(), AccessSettingError> {
        let key = SettingKey::deadline(owner);
        let millis =
            i64::try_from(at).map_err(|source| AccessSettingError::Deadline { key, source })?;
        self.put(key, &millis)
    }
    pub(super) fn title_retention(&mut self) -> Result<TitleRetention, AccessSettingError> {
        Ok(self
            .get::<TitleRetention>(SettingKey::CaptureTitleRetention)?
            .unwrap_or_default())
    }
    pub(super) fn put_title_retention(
        &mut self,
        value: TitleRetention,
    ) -> Result<(), AccessSettingError> {
        self.put(SettingKey::CaptureTitleRetention, &value)
    }
    fn recover_capture_value<T: DeserializeOwned + Serialize + Default>(
        &mut self,
        key: SettingKey,
    ) -> Result<(), AccessSettingError> {
        match self.get::<T>(key) {
            Ok(_) => Ok(()),
            Err(error @ AccessSettingError::Json { .. }) => {
                tracing::warn!(%key, %error, "recovering corrupt capture setting to its default");
                self.put(key, &T::default())
            }
            Err(error) => Err(error),
        }
    }
    pub(super) fn first_day_of_week(
        &mut self,
    ) -> Result<FirstDayOfWeekSetting, AccessSettingError> {
        Ok(self
            .get::<FirstDayOfWeekSetting>(SettingKey::UiFirstDayOfWeek)?
            .unwrap_or_default())
    }
    pub(super) fn ui(&mut self) -> Result<UiSettings, AccessSettingError> {
        Ok(UiSettings {
            resident: ResidentSettings {
                enabled: self
                    .get::<persisted::ResidentEnabled>(SettingKey::UiResidentEnabled)?
                    .unwrap_or_default()
                    .into(),
            },
            prewarm: PrewarmSettings {
                enabled: self
                    .get::<persisted::PrewarmEnabled>(SettingKey::UiPrewarmEnabled)?
                    .unwrap_or_default()
                    .into(),
                on_battery: self
                    .get::<persisted::PrewarmOnBattery>(SettingKey::UiPrewarmOnBattery)?
                    .unwrap_or_default()
                    .into(),
            },
            language: self
                .get::<UiLanguageSetting>(SettingKey::UiLanguage)?
                .unwrap_or_default(),
            hour_cycle: self
                .get::<HourCycleSetting>(SettingKey::UiHourCycle)?
                .unwrap_or_default(),
            first_day_of_week: self.first_day_of_week()?,
        })
    }
    fn recover_ui_value<T: DeserializeOwned + Serialize + Default>(
        &mut self,
        key: SettingKey,
    ) -> Result<(), AccessSettingError> {
        match self.get::<T>(key) {
            Ok(_) => Ok(()),
            Err(error @ AccessSettingError::Json { .. }) => {
                tracing::warn!(%key, %error, "recovering corrupt UI setting to its default");
                self.put(key, &T::default())
            }
            Err(error) => Err(error),
        }
    }
    pub(super) fn update_ui(
        &mut self,
        request: &SettingsPatch,
    ) -> Result<UiSettings, AccessSettingError> {
        if let Some(value) = request.resident.and_then(|resident| resident.enabled) {
            self.put(
                SettingKey::UiResidentEnabled,
                &persisted::ResidentEnabled::from(value),
            )?;
        }
        if let Some(prewarm) = request.prewarm {
            if let Some(value) = prewarm.enabled {
                self.put(
                    SettingKey::UiPrewarmEnabled,
                    &persisted::PrewarmEnabled::from(value),
                )?;
            }
            if let Some(value) = prewarm.on_battery {
                self.put(
                    SettingKey::UiPrewarmOnBattery,
                    &persisted::PrewarmOnBattery::from(value),
                )?;
            }
        }
        if let Some(value) = request.language {
            self.put(SettingKey::UiLanguage, &value)?;
        }
        if let Some(value) = request.hour_cycle {
            self.put(SettingKey::UiHourCycle, &value)?;
        }
        if let Some(value) = request.first_day_of_week {
            self.put(SettingKey::UiFirstDayOfWeek, &value)?;
        }
        self.ui()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn corrupt(&mut self, key: SettingKey, value: &str) -> Result<(), diesel::result::Error> {
        self.put_raw(key, value)
    }
    #[cfg(test)]
    pub(super) fn configuration_count(&mut self) -> Result<i64, diesel::result::Error> {
        settings::table
            .filter(settings::key.ne(SettingKey::MetadataVersion.as_str()))
            .count()
            .get_result(self.connection)
    }
}
impl ReadOnlyStore {
    /// Reads persisted settings through the read-only connection and resolves UI defaults.
    ///
    /// # Errors
    /// Returns an error if a stored setting cannot be read or decoded.
    pub fn settings_response(
        &mut self,
        system: quartz_schema::settings::EffectiveUiSettings,
        autostart: quartz_schema::settings::AutostartEnabled,
    ) -> Result<quartz_schema::settings::SettingsResponse, AccessSettingError> {
        let mut settings = Settings::new(&mut self.connection);
        let ui = settings.ui()?;
        let title_retention = settings.title_retention()?;
        Ok(quartz_schema::settings::SettingsResponse {
            mcp: settings.mcp()?,
            selfreg: Some(settings.selfreg()?),
            ui,
            effective: ui.resolve(system),
            autostart,
            title_retention,
        })
    }
}

impl Store {
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_day_offset_write(
        &mut self,
        offset_min: i64,
    ) -> Result<(), super::versions::BumpVersionError> {
        self.write(|tx| {
            Settings::new(tx.connection).put_day_start_offset(offset_min)?;
            tx.effects.bump_metadata(tx.connection)
        })
    }
    pub fn day_start_offset(&mut self) -> Result<DayStartOffset, AccessSettingError> {
        Settings::new(&mut self.writer).day_start_offset()
    }
    pub fn title_retention(&mut self) -> Result<TitleRetention, AccessSettingError> {
        Settings::new(&mut self.writer).title_retention()
    }
    pub fn recover_title_retention(&mut self) -> Result<TitleRetention, AccessSettingError> {
        self.write(|tx| {
            let mut settings = Settings::new(tx.connection);
            settings.recover_capture_value::<TitleRetention>(SettingKey::CaptureTitleRetention)?;
            settings.title_retention()
        })
    }
    pub fn mcp_settings(&mut self) -> Result<McpSettings, AccessSettingError> {
        Settings::new(&mut self.writer).mcp()
    }
    pub fn selfreg_settings(
        &mut self,
    ) -> Result<quartz_schema::settings::SelfregSettings, AccessSettingError> {
        Settings::new(&mut self.writer).selfreg()
    }
    pub fn update_settings(
        &mut self,
        request: SettingsPatch,
    ) -> Result<UpdatedSettings, AccessSettingError> {
        self.write(|tx| {
            let before_mcp = Settings::new(tx.connection).mcp()?;
            let before_selfreg = Settings::new(tx.connection).selfreg()?;
            let before_ui = Settings::new(tx.connection).ui()?;
            let before_retention = Settings::new(tx.connection).title_retention()?;
            let updated_ui = Settings::new(tx.connection).update_ui(&request)?;
            if let Some(update) = &request.selfreg {
                Settings::new(tx.connection).update_selfreg(update)?;
            }
            if let Some(update) = request.mcp {
                Settings::new(tx.connection).update_mcp(update)?;
            }
            let updated_mcp = Settings::new(tx.connection).mcp()?;
            let updated_selfreg = Settings::new(tx.connection).selfreg()?;
            if let Some(retention) = request.title_retention {
                Settings::new(tx.connection).put_title_retention(retention)?;
            }
            let updated_retention = Settings::new(tx.connection).title_retention()?;
            if updated_ui != before_ui
                || updated_selfreg != before_selfreg
                || updated_mcp != before_mcp
            {
                tx.effects.bump_metadata(tx.connection).map_err(|source| {
                    AccessSettingError::Version {
                        source: Box::new(source),
                    }
                })?;
            }
            let retention_changed = if updated_retention != before_retention {
                RetentionChange::Changed
            } else {
                RetentionChange::Unchanged
            };
            Ok(UpdatedSettings {
                mcp: updated_mcp,
                ui: updated_ui,
                title_retention: updated_retention,
                retention_changed,
            })
        })
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn ui_settings(&mut self) -> Result<UiSettings, AccessSettingError> {
        Settings::new(&mut self.writer).ui()
    }
    pub fn recover_ui_settings(&mut self) -> Result<UiSettings, AccessSettingError> {
        self.write(|tx| {
            let mut settings = Settings::new(tx.connection);
            settings
                .recover_ui_value::<persisted::ResidentEnabled>(SettingKey::UiResidentEnabled)?;
            settings.recover_ui_value::<persisted::PrewarmEnabled>(SettingKey::UiPrewarmEnabled)?;
            settings
                .recover_ui_value::<persisted::PrewarmOnBattery>(SettingKey::UiPrewarmOnBattery)?;
            settings.recover_ui_value::<UiLanguageSetting>(SettingKey::UiLanguage)?;
            settings.recover_ui_value::<HourCycleSetting>(SettingKey::UiHourCycle)?;
            settings.recover_ui_value::<FirstDayOfWeekSetting>(SettingKey::UiFirstDayOfWeek)?;
            settings.ui()
        })
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn update_ui_settings(
        &mut self,
        request: SettingsPatch,
    ) -> Result<UiSettings, AccessSettingError> {
        self.write(|tx| {
            let before = Settings::new(tx.connection).ui()?;
            let updated = Settings::new(tx.connection).update_ui(&request)?;
            if updated != before {
                tx.effects.bump_metadata(tx.connection).map_err(|source| {
                    AccessSettingError::Version {
                        source: Box::new(source),
                    }
                })?;
            }
            Ok(updated)
        })
    }
}

impl std::fmt::Debug for Settings<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_directory::DataDirectory;
    use quartz_schema::settings::{PrewarmEnabled, PrewarmOnBattery, ResidentEnabled};

    #[test]
    fn mcp_settings_default_to_disabled_aggregate() {
        let directory = tempfile::tempdir().expect("MCP settings");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
        assert_eq!(
            store.mcp_settings().expect("defaults"),
            McpSettings {
                enabled: false,
                privacy: McpPrivacy::Aggregate,
                allow_write: false,
            }
        );
    }
    #[test]
    fn mcp_settings_round_trip() {
        let directory = tempfile::tempdir().expect("MCP settings");
        let data = DataDirectory::new(directory.path());
        let mut store = Store::open(&data).expect("store");
        let updated = store
            .update_settings(SettingsPatch {
                mcp: Some(commands::McpPatch {
                    enabled: Some(true),
                    privacy: Some(McpPrivacy::Detailed),
                    allow_write: Some(true),
                }),
                ..Default::default()
            })
            .expect("update MCP");
        assert_eq!(
            serde_json::to_value(updated.mcp).expect("JSON"),
            serde_json::json!({
                "enabled": true, "privacy": "detailed", "allow_write": true
            })
        );
        drop(store);
        let mut store = Store::open(&data).expect("reopen");
        assert_eq!(store.mcp_settings().expect("persisted"), updated.mcp);
        let updated = store
            .update_settings(SettingsPatch {
                mcp: Some(commands::McpPatch {
                    enabled: Some(false),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .expect("disable MCP");
        assert_eq!(
            updated.mcp,
            McpSettings {
                enabled: false,
                privacy: McpPrivacy::Detailed,
                allow_write: true,
            }
        );
        let updated = store
            .update_settings(SettingsPatch {
                mcp: Some(commands::McpPatch {
                    privacy: Some(McpPrivacy::Aggregate),
                    allow_write: Some(false),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .expect("aggregate MCP");
        assert_eq!(updated.mcp, McpSettings::default());
    }
    #[test]
    fn invalid_stored_mcp_settings_fall_back_to_defaults() {
        let directory = tempfile::tempdir().expect("MCP settings");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
        let mut reader = store.take_query_reader().expect("reader");
        for value in ["null", "\"unknown\"", "42", "{}", "invalid JSON"] {
            for key in [SettingKey::McpEnabled, SettingKey::McpPrivacy] {
                Settings::new(&mut store.writer)
                    .corrupt(key, value)
                    .expect("corrupt MCP setting");
            }
            assert_eq!(
                store.mcp_settings().expect("defaults"),
                McpSettings::default()
            );
            let response = reader
                .settings_response(
                    quartz_schema::settings::EffectiveUiSettings {
                        resident: Default::default(),
                        prewarm: Default::default(),
                        ui_language: quartz_schema::state::UiLanguage::English,
                        locale: None,
                    },
                    Default::default(),
                )
                .expect("read settings");
            assert_eq!(response.mcp, McpSettings::default());
        }
    }
    #[test]
    fn typed_values_round_trip_for_every_active_key() {
        let directory = tempfile::tempdir().expect("isolated settings");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
        let mut settings = Settings::new(&mut store.writer);
        assert_eq!(settings.ui().expect("defaults"), UiSettings::default());
        assert_eq!(
            settings.day_start_offset().expect("default day").minutes(),
            DEFAULT_DAY_START_OFFSET_MIN
        );
        settings.put_metadata_version(42).expect("metadata write");
        assert_eq!(settings.metadata_version().expect("metadata read"), 42);
        settings
            .put_device_id("installation-guid")
            .expect("device write");
        assert_eq!(
            settings.device_id().expect("device read").as_deref(),
            Some("installation-guid")
        );
        settings
            .put_day_start_offset(MAX_DAY_START_OFFSET_MIN)
            .expect("day write");
        assert_eq!(
            settings.day_start_offset().expect("day read").minutes(),
            MAX_DAY_START_OFFSET_MIN
        );
        assert!(
            settings
                .put_day_start_offset(MAX_DAY_START_OFFSET_MIN + 1)
                .is_err()
        );
        assert!(settings.put_metadata_version(-1).is_err());
        for owner in [
            SchedulerKind::Maintenance,
            SchedulerKind::Idle,
            SchedulerKind::Midnight,
        ] {
            let deadline = UtcInstant::try_from(123).expect("deadline");
            settings
                .put_deadline(owner, deadline)
                .expect("deadline write");
            assert_eq!(
                settings.deadline(owner).expect("deadline read"),
                Some(deadline)
            );
            settings
                .remove(SettingKey::deadline(owner))
                .expect("deadline clear");
            assert_eq!(settings.deadline(owner).expect("cleared deadline"), None);
        }
        for language in [
            UiLanguageSetting::Auto,
            UiLanguageSetting::ZhCn,
            UiLanguageSetting::En,
        ] {
            let ui = settings
                .update_ui(&SettingsPatch {
                    language: Some(language),
                    ..Default::default()
                })
                .expect("language write");
            assert_eq!(ui.language, language);
        }
        for hour_cycle in [
            HourCycleSetting::Auto,
            HourCycleSetting::H12,
            HourCycleSetting::H24,
        ] {
            let ui = settings
                .update_ui(&SettingsPatch {
                    hour_cycle: Some(hour_cycle),
                    ..Default::default()
                })
                .expect("clock write");
            assert_eq!(ui.hour_cycle, hour_cycle);
        }
        for first_day_of_week in [
            FirstDayOfWeekSetting::Auto,
            FirstDayOfWeekSetting::Monday,
            FirstDayOfWeekSetting::Tuesday,
            FirstDayOfWeekSetting::Wednesday,
            FirstDayOfWeekSetting::Thursday,
            FirstDayOfWeekSetting::Friday,
            FirstDayOfWeekSetting::Saturday,
            FirstDayOfWeekSetting::Sunday,
        ] {
            let ui = settings
                .update_ui(&SettingsPatch {
                    first_day_of_week: Some(first_day_of_week),
                    ..Default::default()
                })
                .expect("weekday write");
            assert_eq!(ui.first_day_of_week, first_day_of_week);
        }
        settings
            .corrupt(SettingKey::RemovedPrivacyContextDeadline, "obsolete")
            .expect("removed key");
        assert!(
            settings
                .contains(SettingKey::RemovedPrivacyContextDeadline)
                .expect("presence without decoding")
        );
    }

    #[test]
    fn settings_response_reads_committed_values_from_read_only_connection() {
        use diesel::connection::SimpleConnection;
        use quartz_schema::{
            settings::{AutostartEnabled, EffectiveUiSettings},
            state::UiLanguage,
        };
        let directory = tempfile::tempdir().expect("settings database");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
        store
            .update_settings(SettingsPatch {
                language: Some(UiLanguageSetting::En),
                title_retention: Some(TitleRetention::Forever),
                ..Default::default()
            })
            .expect("committed settings");
        let system = EffectiveUiSettings {
            resident: Default::default(),
            prewarm: Default::default(),
            ui_language: UiLanguage::SimplifiedChinese,
            locale: None,
        };
        let mut reader = store.take_query_reader().expect("read-only connection");
        store
            .writer
            .batch_execute(
                r#"BEGIN; UPDATE settings SET value = '"zh-CN"' WHERE key = 'ui.language';"#,
            )
            .expect("uncommitted writer update");
        let response = reader
            .settings_response(system, AutostartEnabled::Enabled)
            .expect("read committed settings");
        assert_eq!(response.ui.language, UiLanguageSetting::En);
        assert_eq!(response.effective.ui_language, UiLanguage::English);
        assert_eq!(response.title_retention, TitleRetention::Forever);
        assert_eq!(response.autostart, AutostartEnabled::Enabled);
        assert!(response.selfreg.is_some());
        store
            .writer
            .batch_execute("ROLLBACK;")
            .expect("rollback writer");
        store.return_query_reader(reader);
    }

    #[test]
    fn corrupt_ui_values_fail_typed_reads_and_startup_logs_and_repairs_them() {
        let directory = tempfile::tempdir().expect("isolated recovery");
        let log = tempfile::NamedTempFile::new().expect("isolated log");
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(log.reopen().expect("writer")))
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
            for key in [
                SettingKey::UiLanguage,
                SettingKey::UiHourCycle,
                SettingKey::UiFirstDayOfWeek,
                SettingKey::UiPrewarmEnabled,
                SettingKey::UiPrewarmOnBattery,
            ] {
                Settings::new(&mut store.writer)
                    .corrupt(key, "\"unknown\"")
                    .expect("corruption");
                assert!(
                    matches!(store.ui_settings(), Err(AccessSettingError::Json { key: actual, .. }) if actual == key)
                );
                assert_eq!(
                    store.recover_ui_settings().expect("explicit recovery"),
                    UiSettings::default()
                );
                assert_eq!(
                    store.ui_settings().expect("persisted auto"),
                    UiSettings::default()
                );
            }
        });
        let logged = std::fs::read_to_string(log.path()).expect("warning log");
        assert!(logged.contains("WARN"));
        for key in [
            SettingKey::UiLanguage,
            SettingKey::UiHourCycle,
            SettingKey::UiFirstDayOfWeek,
            SettingKey::UiPrewarmEnabled,
            SettingKey::UiPrewarmOnBattery,
        ] {
            assert!(logged.contains(key.as_str()));
        }
        assert!(logged.contains("recovering corrupt UI setting to its default"));
    }

    #[test]
    fn partial_update_rolls_back_when_another_stored_ui_value_is_corrupt() {
        let directory = tempfile::tempdir().expect("isolated atomic settings");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
        Settings::new(&mut store.writer)
            .corrupt(SettingKey::UiHourCycle, "null")
            .expect("corruption");
        assert!(
            store
                .update_ui_settings(SettingsPatch {
                    language: Some(UiLanguageSetting::ZhCn),
                    ..Default::default()
                })
                .is_err()
        );
        assert!(
            !Settings::new(&mut store.writer)
                .contains(SettingKey::UiLanguage)
                .expect("rolled back language")
        );
    }
    #[test]
    fn scheduler_deadlines_reject_precision_loss() {
        let directory = tempfile::tempdir().expect("isolated deadline precision");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
        let timestamp: jiff::Timestamp = "2025-01-02T00:00:00.000001Z"
            .parse()
            .expect("submillisecond timestamp");
        let mut settings = Settings::new(&mut store.writer);
        assert!(matches!(
            settings.put_deadline(SchedulerKind::Idle, UtcInstant::new(timestamp)),
            Err(AccessSettingError::Deadline {
                source: quartz_domain::capture::AdvanceTimeError::Submillisecond,
                ..
            })
        ));
        assert_eq!(
            settings
                .deadline(SchedulerKind::Idle)
                .expect("unchanged deadline"),
            None
        );
    }
    #[test]
    fn prewarm_settings_persist_defaults_partial_updates_and_metadata_versions() {
        use commands::PrewarmPatch;
        let directory = tempfile::tempdir().expect("isolated prewarm settings");
        let data = DataDirectory::new(directory.path());
        let mut store = Store::open(&data).expect("store");
        assert_eq!(
            store.ui_settings().expect("defaults").prewarm,
            PrewarmSettings::default()
        );
        let before = Settings::new(&mut store.writer)
            .metadata_version()
            .expect("version");
        let update = SettingsPatch {
            prewarm: Some(PrewarmPatch {
                enabled: Some(false),
                ..Default::default()
            }),
            ..Default::default()
        };
        let saved = store
            .update_ui_settings(update.clone())
            .expect("save disabled prewarm");
        assert_eq!(saved.prewarm.enabled, PrewarmEnabled::Disabled);
        assert_eq!(saved.prewarm.on_battery, PrewarmOnBattery::Blocked);
        assert_eq!(
            Settings::new(&mut store.writer)
                .metadata_version()
                .expect("version"),
            before + 1
        );
        store.update_ui_settings(update).expect("idempotent update");
        assert_eq!(
            Settings::new(&mut store.writer)
                .metadata_version()
                .expect("version"),
            before + 1
        );
        store
            .update_ui_settings(SettingsPatch {
                prewarm: Some(PrewarmPatch {
                    on_battery: Some(true),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .expect("battery update");
        assert_eq!(
            Settings::new(&mut store.writer)
                .metadata_version()
                .expect("version"),
            before + 2
        );
        drop(store);
        let mut reopened = Store::open(&data).expect("reopen");
        assert_eq!(
            reopened.ui_settings().expect("persisted").prewarm,
            PrewarmSettings {
                enabled: PrewarmEnabled::Disabled,
                on_battery: PrewarmOnBattery::Allowed
            }
        );
        Settings::new(&mut reopened.writer)
            .corrupt(SettingKey::UiPrewarmEnabled, "null")
            .expect("corrupt prewarm setting");
        assert!(reopened.ui_settings().is_err());
        assert_eq!(
            reopened
                .recover_ui_settings()
                .expect("repair")
                .prewarm
                .enabled,
            PrewarmEnabled::Enabled
        );
    }
    #[test]
    fn prewarm_update_rolls_back_when_versioning_fails() {
        let directory = tempfile::tempdir().expect("isolated version failure");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
        Settings::new(&mut store.writer)
            .put_metadata_version(i64::MAX)
            .expect("exhaust metadata version");
        let result = store.update_ui_settings(SettingsPatch {
            prewarm: Some(commands::PrewarmPatch {
                enabled: Some(false),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(matches!(result, Err(AccessSettingError::Version { .. })));
        assert_eq!(
            store.ui_settings().expect("rolled back").prewarm,
            PrewarmSettings::default()
        );
    }
    #[test]
    fn resident_setting_defaults_versions_persists_and_recovers() {
        let directory = tempfile::tempdir().expect("resident settings");
        let data = DataDirectory::new(directory.path());
        let mut store = Store::open(&data).expect("store");
        assert_eq!(
            store.ui_settings().expect("default").resident.enabled,
            ResidentEnabled::Enabled
        );
        let before = Settings::new(&mut store.writer)
            .metadata_version()
            .expect("version");
        let request = SettingsPatch {
            resident: Some(commands::ResidentPatch {
                enabled: Some(false),
            }),
            ..Default::default()
        };
        store.update_ui_settings(request.clone()).expect("update");
        store.update_ui_settings(request).expect("idempotent");
        assert_eq!(
            Settings::new(&mut store.writer)
                .metadata_version()
                .expect("version"),
            before + 1
        );
        drop(store);
        let mut store = Store::open(&data).expect("reopen");
        assert_eq!(
            store.ui_settings().expect("stored").resident.enabled,
            ResidentEnabled::Disabled
        );
        Settings::new(&mut store.writer)
            .corrupt(SettingKey::UiResidentEnabled, "null")
            .expect("corrupt");
        assert!(store.ui_settings().is_err());
        assert_eq!(
            store
                .recover_ui_settings()
                .expect("recovered")
                .resident
                .enabled,
            ResidentEnabled::Enabled
        );
    }
    #[test]
    fn title_retention_setting_defaults_round_trips_tracks_changes_and_recovers() {
        let directory = tempfile::tempdir().expect("title retention settings");
        let data = DataDirectory::new(directory.path());
        let mut store = Store::open(&data).expect("store");
        assert_eq!(
            store.title_retention().expect("default"),
            TitleRetention::Forever
        );
        let first = store
            .update_settings(SettingsPatch {
                title_retention: Some(TitleRetention::Days90),
                ..Default::default()
            })
            .expect("set 90d");
        assert_eq!(first.title_retention, TitleRetention::Days90);
        assert_eq!(first.retention_changed, RetentionChange::Changed);

        let repeat = store
            .update_settings(SettingsPatch {
                title_retention: Some(TitleRetention::Days90),
                ..Default::default()
            })
            .expect("idempotent 90d");
        assert_eq!(repeat.title_retention, TitleRetention::Days90);
        assert_eq!(repeat.retention_changed, RetentionChange::Unchanged);

        drop(store);
        let mut reopened = Store::open(&data).expect("reopen");
        assert_eq!(
            reopened.title_retention().expect("persisted"),
            TitleRetention::Days90
        );
        Settings::new(&mut reopened.writer)
            .corrupt(SettingKey::CaptureTitleRetention, "\"invalid\"")
            .expect("corrupt retention");
        assert!(matches!(
            reopened.title_retention(),
            Err(AccessSettingError::Json {
                key: SettingKey::CaptureTitleRetention,
                ..
            })
        ));
        assert_eq!(
            reopened.recover_title_retention().expect("recover"),
            TitleRetention::Forever
        );
        assert_eq!(
            reopened.title_retention().expect("repaired"),
            TitleRetention::Forever
        );
    }
    #[test]
    fn hotkey_settings_persist_partial_updates_and_explicit_clearing() {
        let directory = tempfile::tempdir().expect("directory");
        let mut store = Store::open(&crate::data_directory::DataDirectory::new(directory.path()))
            .expect("store");
        let id = "10000000-0000-0000-0000-000000000001";
        assert_eq!(
            store.selfreg_settings().expect("defaults"),
            quartz_schema::settings::SelfregSettings::default()
        );
        let request = SettingsPatch {
            selfreg: Some(SelfregSettingsPatch {
                enabled: Some(true),
                hotkey_chain: Some(Some(id.parse().expect("chain ID"))),
                hotkeys: Some(commands::HotkeyBindingsPatch {
                    reserve: Some(None),
                    start: Some(Some(quartz_types::HotkeyBinding {
                        modifiers: 3,
                        key: 112,
                    })),
                    ..Default::default()
                }),
            }),
            ..Default::default()
        };
        store.update_settings(request).expect("save");
        drop(store);
        let mut store = Store::open(&crate::data_directory::DataDirectory::new(directory.path()))
            .expect("reopen");
        let settings = store.selfreg_settings().expect("settings");
        assert_eq!(settings.hotkey_chain.expect("chain").to_string(), id);
        assert!(settings.hotkeys.reserve.is_none());
        assert_eq!(settings.hotkeys.start.expect("start").key, 112);
        assert_eq!(
            settings.enabled,
            quartz_schema::settings::SelfregEnabled::Enabled
        );
        store
            .update_settings(SettingsPatch {
                selfreg: Some(SelfregSettingsPatch {
                    hotkey_chain: Some(None),
                    hotkeys: Some(commands::HotkeyBindingsPatch {
                        start: Some(None),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .expect("save clear");
        let settings = store.selfreg_settings().expect("settings");
        assert!(
            settings.hotkey_chain.is_none()
                && settings.hotkeys.start.is_none()
                && settings.hotkeys.reserve.is_none()
        );
        assert!(settings.hotkeys.immediate.is_some());
    }
}
