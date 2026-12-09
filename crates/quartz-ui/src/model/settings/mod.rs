//! Settings page view model: General, Recording, Data, Browser, and About groups (07 section 7, 03 section 6, 05 section 2.1).

use quartz_schema as wire;

use crate::{format::Msg, request::LoadDataError};
#[cfg(feature = "preview")]
mod preview;

mod browser;
mod data;
mod mcp;
mod preferences;
mod status;

pub(crate) use browser::*;
pub(crate) use data::*;
pub(crate) use mcp::*;
pub(crate) use preferences::*;
pub(crate) use status::*;

use browser::BrowserHosts;
use data::DataSettings;
use preferences::Preferences;
use status::CoreStatus;

crate::model::generation::define_generation! {
    /// Monotonic generation counter for dropping late Settings page responses.
    pub(crate) struct SettingsGeneration;
}
/// Effects returned by settings section transitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SettingsEffect {
    None,
    LoadSettings {
        generation: SettingsGeneration,
    },
    SaveSettings {
        request: wire::settings::SettingsSetRequest,
        generation: SettingsGeneration,
    },
    LoadDataInfo {
        generation: SettingsGeneration,
    },
    LoadCoreStatus {
        generation: SettingsGeneration,
    },
    Backup {
        generation: SettingsGeneration,
    },
    Compact {
        generation: SettingsGeneration,
    },
    DeleteRange {
        request: wire::data::DataDeleteRangeRequest,
        generation: SettingsGeneration,
    },
    LoadBrowserHosts {
        generation: SettingsGeneration,
    },
}

#[derive(Debug)]
struct RequestState<T> {
    state: T,
    generation: SettingsGeneration,
}

/// Settings sections keep independent request and mutation state.
#[derive(Debug)]
pub(crate) struct SettingsPage {
    preferences: Preferences,
    data: DataSettings,
    status: CoreStatus,
    browser: BrowserHosts,
    mcp_binary: McpBinaryStatus,
}

impl Default for SettingsPage {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsPage {
    pub(crate) fn new() -> Self {
        Self {
            preferences: Preferences::new(),
            data: DataSettings::new(),
            status: CoreStatus::new(),
            browser: BrowserHosts::new(),
            mcp_binary: McpBinaryStatus::Unknown,
        }
    }

    /// Current load state of `settings.get`.
    #[must_use]
    pub(crate) const fn state(&self) -> &SettingsLoadState {
        self.preferences.state()
    }

    /// Currently displayed settings values once loaded.
    #[must_use]
    pub(crate) const fn values(&self) -> Option<&SettingsValues> {
        self.preferences.values()
    }

    pub(crate) const fn saving_retention(&self) -> bool {
        self.preferences.saving_retention()
    }

    pub(crate) const fn general_change(&self) -> Option<GeneralSettingChange> {
        self.preferences.general_change()
    }

    /// Title retention value shown in the dropdown (reflects pending confirmation target if open).
    #[must_use]
    pub(crate) const fn displayed_title_retention(&self) -> Option<wire::settings::TitleRetention> {
        self.preferences.displayed_title_retention()
    }

    /// Inline error shown inside the General card after a failed update.
    #[must_use]
    pub(crate) fn general_error(&self) -> Option<&LoadDataError> {
        self.preferences.general_error()
    }
    pub(crate) fn general_error_message(&self) -> Msg {
        self.preferences.general_error_message()
    }

    /// Inline error shown inside the Recording card after a failed retention update.
    #[must_use]
    pub(crate) const fn recording_error(&self) -> Option<&LoadDataError> {
        self.preferences.recording_error()
    }

    /// Pending inline confirmation when shortening title retention.
    #[must_use]
    pub(crate) const fn retention_confirm(&self) -> RetentionConfirm {
        self.preferences.retention_confirm()
    }

    /// Whether a `settings.set` update is currently in flight.
    #[must_use]
    pub(crate) const fn save_activity(&self) -> SaveActivity {
        self.preferences.save_activity()
    }

    /// Current load state of `data.info`.
    #[must_use]
    pub(crate) const fn data_info(&self) -> &DataInfoLoadState {
        self.data.data_info()
    }

    /// Current load state of `core.status`.
    #[must_use]
    pub(crate) const fn core_status(&self) -> &CoreStatusLoadState {
        self.status.core_status()
    }

    /// Currently active long-running data maintenance operation.
    #[must_use]
    pub(crate) const fn data_operation(&self) -> DataOperation {
        self.data.data_operation()
    }

    /// Inline error from the last failed manual backup request.
    #[must_use]
    pub(crate) const fn backup_error(&self) -> Option<&LoadDataError> {
        self.data.backup_error()
    }

    /// Latest success or failure notice from database compaction.
    #[must_use]
    pub(crate) const fn compact_notice(&self) -> &CompactNotice {
        self.data.compact_notice()
    }

    /// Selected inclusive start date for deletion.
    #[must_use]
    pub(crate) const fn delete_start(&self) -> Option<wire::topic::LocalDate> {
        self.data.delete_start()
    }

    /// Selected inclusive end date for deletion.
    #[must_use]
    pub(crate) const fn delete_end(&self) -> Option<wire::topic::LocalDate> {
        self.data.delete_end()
    }

    /// Active inline confirmation block for date-range deletion.
    #[must_use]
    pub(crate) const fn delete_confirm(&self) -> DeleteRangeConfirm {
        self.data.delete_confirm()
    }

    /// Latest success or failure notice from date-range deletion.
    #[must_use]
    pub(crate) const fn delete_notice(&self) -> &DeleteNotice {
        self.data.delete_notice()
    }

    /// Current load state of `browser_hosts.status`.
    #[must_use]
    pub(crate) const fn browser_hosts(&self) -> &BrowserHostsLoadState {
        self.browser.browser_hosts()
    }

    /// Validates the currently picked start and end dates against `logical_today`.
    ///
    /// # Errors
    /// Returns [`ValidateDeleteRangeError`] when dates are incomplete, reversed, include today or
    /// the future, or exceed [`MAX_DELETE_RANGE_DAYS`].
    pub(crate) fn delete_range_validation(
        &self,
        logical_today: wire::topic::LocalDate,
    ) -> Result<ValidatedDeleteRange, ValidateDeleteRangeError> {
        self.data.delete_range_validation(logical_today)
    }

    /// Requests fresh settings from core when opening or retrying the Settings page.
    #[must_use]
    pub(crate) fn open(&mut self) -> SettingsEffect {
        self.preferences.open()
    }

    /// Requests fresh `data.info` metadata for the Data and About cards.
    #[must_use]
    pub(crate) fn load_data_info(&mut self) -> SettingsEffect {
        self.data.load_data_info()
    }

    /// Requests fresh `core.status` metadata for the About card.
    #[must_use]
    pub(crate) fn load_core_status(&mut self) -> SettingsEffect {
        self.status.load_core_status()
    }

    /// Requests fresh `browser_hosts.status` metadata for the Browser card.
    #[must_use]
    pub(crate) fn load_browser_hosts(&mut self) -> SettingsEffect {
        self.browser.load_browser_hosts()
    }

    /// Applies the reply from `settings.get`, dropping stale generations and preserving any active
    /// save in flight.
    pub(crate) fn apply_loaded(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::settings::SettingsResponse, LoadDataError>,
    ) {
        self.preferences.apply_loaded(generation, result)
    }

    /// Applies the reply from `data.info`, dropping stale generations.
    pub(crate) fn apply_data_info_loaded(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::data::DataInfoResponse, LoadDataError>,
    ) {
        self.data.apply_data_info_loaded(generation, result)
    }

    /// Applies the reply from `core.status`, dropping stale generations.
    pub(crate) fn apply_core_status_loaded(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::status::CoreStatusResponse, LoadDataError>,
    ) {
        self.status.apply_core_status_loaded(generation, result)
    }

    /// Keeps the About recording status synchronized with live `StateSnapshot` pushes.
    pub(crate) fn sync_recording_state(
        &mut self,
        recording: bool,
        stop_reason: Option<wire::status::StopReason>,
    ) {
        self.status.sync_recording_state(recording, stop_reason)
    }

    /// Applies the reply from `browser_hosts.status`, dropping stale generations.
    pub(crate) fn apply_browser_hosts_loaded(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::browser_hosts::BrowserHostsStatusResponse, LoadDataError>,
    ) {
        self.browser.apply_browser_hosts_loaded(generation, result)
    }

    /// Keeps per-browser live connection flags synchronized with `StateSnapshot` pushes.
    pub(crate) fn sync_browser_streams(&mut self, streams: &[wire::status::BrowserStream]) {
        self.browser.sync_browser_streams(streams)
    }

    /// Revalidates open date-range confirmation if the logical day changes.
    pub(crate) fn on_logical_date_changed(&mut self, logical_today: wire::topic::LocalDate) {
        self.data.on_logical_date_changed(logical_today)
    }

    /// Starts a one-field `settings.set` mutation for the General group with optimistic display
    /// and rollback snapshot.
    #[must_use]
    pub(crate) fn change_general(&mut self, change: GeneralSettingChange) -> SettingsEffect {
        self.preferences.change_general(change)
    }

    /// Handles a user selection in the Title retention dropdown: shortening asks for inline
    /// confirmation first; lengthening sends `settings.set` immediately.
    #[must_use]
    pub(crate) fn select_title_retention(
        &mut self,
        target: wire::settings::TitleRetention,
    ) -> SettingsEffect {
        self.preferences.select_title_retention(target)
    }

    /// Confirms a pending shorter title retention selection and emits `settings.set`.
    #[must_use]
    pub(crate) fn confirm_title_retention(&mut self) -> SettingsEffect {
        self.preferences.confirm_title_retention()
    }

    /// Dismisses a pending shorter title retention confirmation without saving.
    pub(crate) fn cancel_title_retention(&mut self) {
        self.preferences.cancel_title_retention()
    }

    /// Applies the reply from `settings.set`; on failure reverts the displayed control value and
    /// records an inline error on the originating card (General or Recording).
    pub(crate) fn apply_saved(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::settings::SettingsResponse, LoadDataError>,
    ) {
        self.preferences.apply_saved(generation, result)
    }

    /// Triggers `data.backup` unless another data maintenance operation is already running.
    #[must_use]
    pub(crate) fn start_backup(&mut self) -> SettingsEffect {
        self.data.start_backup()
    }

    /// Applies the `data.backup` reply and refreshes `data.info` on success.
    #[must_use]
    pub(crate) fn apply_backup_finished(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::data::BackupEntry, LoadDataError>,
    ) -> SettingsEffect {
        self.data.apply_backup_finished(generation, result)
    }

    /// Triggers `data.compact` unless another data maintenance operation is already running.
    #[must_use]
    pub(crate) fn start_compact(&mut self) -> SettingsEffect {
        self.data.start_compact()
    }

    /// Applies the `data.compact` reply and refreshes `data.info` on success.
    #[must_use]
    pub(crate) fn apply_compact_finished(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::data::DataCompactResponse, LoadDataError>,
    ) -> SettingsEffect {
        self.data.apply_compact_finished(generation, result)
    }

    /// Sets the inclusive deletion start date, capped at yesterday relative to `logical_today`.
    pub(crate) fn set_delete_start(
        &mut self,
        date: wire::topic::LocalDate,
        logical_today: wire::topic::LocalDate,
    ) {
        self.data.set_delete_start(date, logical_today)
    }

    /// Sets the inclusive deletion end date, capped at yesterday relative to `logical_today`.
    pub(crate) fn set_delete_end(
        &mut self,
        date: wire::topic::LocalDate,
        logical_today: wire::topic::LocalDate,
    ) {
        self.data.set_delete_end(date, logical_today)
    }

    /// Opens the inline confirmation block for the current valid range without issuing a request.
    pub(crate) fn request_delete_range(&mut self, logical_today: wire::topic::LocalDate) {
        self.data.request_delete_range(logical_today)
    }

    /// Dismisses the inline date-range deletion confirmation block.
    pub(crate) fn cancel_delete_range(&mut self) {
        self.data.cancel_delete_range()
    }

    /// Confirms date-range deletion after inline confirmation and emits `data.delete_range`.
    #[must_use]
    pub(crate) fn confirm_delete_range(
        &mut self,
        logical_today: wire::topic::LocalDate,
    ) -> SettingsEffect {
        self.data.confirm_delete_range(logical_today)
    }

    /// Applies the `data.delete_range` reply and refreshes `data.info` on success.
    #[must_use]
    pub(crate) fn apply_delete_finished(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::data::DataDeleteRangeResponse, LoadDataError>,
    ) -> SettingsEffect {
        self.data.apply_delete_finished(generation, result)
    }
}

#[cfg(test)]
mod tests;
