//! General and Recording settings with shared optimistic saves.

use quartz_schema as wire;

use super::{McpPrivacyConfirm, McpWriteConfirm, RequestState, SettingsEffect, SettingsGeneration};
use crate::{format::Msg, request::LoadDataError};
use quartz_types::McpPrivacy;

/// A settings failure keeps its technical cause and the message shown beside the control.
#[derive(Debug)]
struct SettingFailure {
    error: LoadDataError,
    message: Msg,
}
impl From<LoadDataError> for SettingFailure {
    fn from(error: LoadDataError) -> Self {
        Self {
            error,
            message: Msg::SettingsSaveFailed,
        }
    }
}
/// Sort rank for [`wire::settings::TitleRetention::Forever`] so finite periods always compare shorter.
const RETENTION_RANK_FOREVER: u32 = u32::MAX;
/// Whether a conditional settings row should be rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowVisibility {
    Visible,
    Hidden,
}

/// Direction of a requested change to [`wire::settings::TitleRetention`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetentionTransition {
    Unchanged,
    Longer,
    Shorter,
}

/// Classifies whether moving from `current` to `target` keeps, lengthens, or shortens title retention.
#[must_use]
pub(crate) const fn classify_retention_change(
    current: wire::settings::TitleRetention,
    target: wire::settings::TitleRetention,
) -> RetentionTransition {
    let current_rank = match current.days() {
        Some(days) => days,
        None => RETENTION_RANK_FOREVER,
    };
    let target_rank = match target.days() {
        Some(days) => days,
        None => RETENTION_RANK_FOREVER,
    };
    if target_rank == current_rank {
        RetentionTransition::Unchanged
    } else if target_rank < current_rank {
        RetentionTransition::Shorter
    } else {
        RetentionTransition::Longer
    }
}

/// Inline confirmation state when shortening [`wire::settings::TitleRetention`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RetentionConfirm {
    #[default]
    None,
    Pending {
        target: wire::settings::TitleRetention,
    },
}

/// Current settings snapshot displayed by the General and Recording controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SettingsValues {
    pub(crate) autostart: wire::settings::AutostartEnabled,
    pub(crate) title_retention: wire::settings::TitleRetention,
    pub(crate) ui: wire::settings::UiSettings,
    pub(crate) effective: wire::settings::EffectiveUiSettings,
    pub(crate) mcp: wire::settings::McpSettings,
}

impl From<wire::settings::SettingsResponse> for SettingsValues {
    fn from(response: wire::settings::SettingsResponse) -> Self {
        Self {
            autostart: response.autostart,
            title_retention: response.title_retention,
            ui: response.ui,
            effective: response.effective,
            mcp: response.mcp,
        }
    }
}

impl SettingsValues {
    /// Tray hover prewarm is shown only when resident UI is turned off (07 section 7).
    #[must_use]
    pub(crate) const fn prewarm_visibility(&self) -> RowVisibility {
        match self.ui.resident.enabled {
            wire::settings::ResidentEnabled::Disabled => RowVisibility::Visible,
            wire::settings::ResidentEnabled::Enabled => RowVisibility::Hidden,
        }
    }

    /// Battery prewarm is shown only when resident UI is off and prewarm is on (07 section 7).
    #[must_use]
    pub(crate) const fn prewarm_on_battery_visibility(&self) -> RowVisibility {
        match (self.prewarm_visibility(), self.ui.prewarm.enabled) {
            (RowVisibility::Visible, wire::settings::PrewarmEnabled::Enabled) => {
                RowVisibility::Visible
            }
            (RowVisibility::Hidden, _)
            | (RowVisibility::Visible, wire::settings::PrewarmEnabled::Disabled) => {
                RowVisibility::Hidden
            }
        }
    }

    /// Applies one General setting change optimistically while `settings.set` is in flight.
    fn apply_general_change(&mut self, change: GeneralSettingChange) {
        match change {
            GeneralSettingChange::Autostart(value) => self.autostart = value,
            GeneralSettingChange::Resident(value) => self.ui.resident.enabled = value,
            GeneralSettingChange::PrewarmEnabled(value) => self.ui.prewarm.enabled = value,
            GeneralSettingChange::PrewarmOnBattery(value) => self.ui.prewarm.on_battery = value,
            GeneralSettingChange::Language(value) => self.ui.language = value,
            GeneralSettingChange::HourCycle(value) => self.ui.hour_cycle = value,
            GeneralSettingChange::FirstDayOfWeek(value) => self.ui.first_day_of_week = value,
        }
    }

    /// Returns whether `change` differs from the currently displayed value.
    fn differs_from_general(&self, change: GeneralSettingChange) -> bool {
        match change {
            GeneralSettingChange::Autostart(value) => self.autostart != value,
            GeneralSettingChange::Resident(value) => self.ui.resident.enabled != value,
            GeneralSettingChange::PrewarmEnabled(value) => self.ui.prewarm.enabled != value,
            GeneralSettingChange::PrewarmOnBattery(value) => self.ui.prewarm.on_battery != value,
            GeneralSettingChange::Language(value) => self.ui.language != value,
            GeneralSettingChange::HourCycle(value) => self.ui.hour_cycle != value,
            GeneralSettingChange::FirstDayOfWeek(value) => self.ui.first_day_of_week != value,
        }
    }
}

/// One single-field update issued from the General settings card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GeneralSettingChange {
    Autostart(wire::settings::AutostartEnabled),
    Resident(wire::settings::ResidentEnabled),
    PrewarmEnabled(wire::settings::PrewarmEnabled),
    PrewarmOnBattery(wire::settings::PrewarmOnBattery),
    Language(wire::settings::UiLanguageSetting),
    HourCycle(wire::settings::HourCycleSetting),
    FirstDayOfWeek(wire::settings::FirstDayOfWeekSetting),
}

impl GeneralSettingChange {
    /// Converts this change into a minimal one-field `settings.set` wire payload.
    #[must_use]
    pub(crate) fn into_request(self) -> wire::settings::SettingsSetRequest {
        match self {
            Self::Autostart(value) => wire::settings::SettingsSetRequest {
                autostart: Some(value),
                ..Default::default()
            },
            Self::Resident(value) => wire::settings::SettingsSetRequest {
                resident: Some(wire::settings::ResidentUpdate {
                    enabled: Some(value),
                }),
                ..Default::default()
            },
            Self::PrewarmEnabled(value) => wire::settings::SettingsSetRequest {
                prewarm: Some(wire::settings::PrewarmUpdate {
                    enabled: Some(value),
                    on_battery: None,
                }),
                ..Default::default()
            },
            Self::PrewarmOnBattery(value) => wire::settings::SettingsSetRequest {
                prewarm: Some(wire::settings::PrewarmUpdate {
                    enabled: None,
                    on_battery: Some(value),
                }),
                ..Default::default()
            },
            Self::Language(value) => wire::settings::SettingsSetRequest {
                language: Some(value),
                ..Default::default()
            },
            Self::HourCycle(value) => wire::settings::SettingsSetRequest {
                hour_cycle: Some(value),
                ..Default::default()
            },
            Self::FirstDayOfWeek(value) => wire::settings::SettingsSetRequest {
                first_day_of_week: Some(value),
                ..Default::default()
            },
        }
    }
}

/// Load state of `settings.get`.
#[derive(Debug)]
pub(crate) enum SettingsLoadState {
    Loading,
    Ready(SettingsValues),
    Failed(LoadDataError),
}

/// Whether a `settings.set` mutation is currently in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveActivity {
    Idle,
    Saving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveGroup {
    General,
    Recording,
    McpEnabled,
    McpPrivacy,
    McpWrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingSave {
    Idle,
    InFlight {
        generation: SettingsGeneration,
        previous: SettingsValues,
        group: SaveGroup,
    },
}
#[derive(Debug)]
struct SettingsSave {
    generation: SettingsGeneration,
    pending: PendingSave,
    general_error: Option<SettingFailure>,
    general_change: Option<GeneralSettingChange>,
    recording_error: Option<LoadDataError>,
    retention_confirm: RetentionConfirm,
    mcp_error: Option<LoadDataError>,
    mcp_privacy_confirm: McpPrivacyConfirm,
    mcp_write_confirm: McpWriteConfirm,
}

#[derive(Debug)]
pub(super) struct Preferences {
    settings: RequestState<SettingsLoadState>,
    save: SettingsSave,
}

impl Preferences {
    #[cfg(feature = "preview")]
    pub(super) fn set_general_error_message(&mut self, message: Msg) {
        if let Some(failure) = &mut self.save.general_error {
            failure.message = message;
        }
    }

    pub(super) fn new() -> Self {
        Self {
            settings: RequestState {
                state: SettingsLoadState::Loading,
                generation: SettingsGeneration::default(),
            },
            save: SettingsSave {
                generation: SettingsGeneration::default(),
                pending: PendingSave::Idle,
                general_error: None,
                general_change: None,
                recording_error: None,
                retention_confirm: RetentionConfirm::None,
                mcp_error: None,
                mcp_privacy_confirm: McpPrivacyConfirm::None,
                mcp_write_confirm: McpWriteConfirm::None,
            },
        }
    }

    /// Current load state of `settings.get`.
    #[must_use]
    pub(super) const fn state(&self) -> &SettingsLoadState {
        &self.settings.state
    }

    /// Currently displayed settings values once loaded.
    #[must_use]
    pub(super) const fn values(&self) -> Option<&SettingsValues> {
        match &self.settings.state {
            SettingsLoadState::Ready(values) => Some(values),
            SettingsLoadState::Loading | SettingsLoadState::Failed(_) => None,
        }
    }

    pub(super) const fn saving_retention(&self) -> bool {
        matches!(
            self.save.pending,
            PendingSave::InFlight {
                group: SaveGroup::Recording,
                ..
            }
        )
    }

    pub(super) const fn general_change(&self) -> Option<GeneralSettingChange> {
        self.save.general_change
    }

    /// Title retention value shown in the dropdown (reflects pending confirmation target if open).
    #[must_use]
    pub(super) const fn displayed_title_retention(&self) -> Option<wire::settings::TitleRetention> {
        match self.save.retention_confirm {
            RetentionConfirm::Pending { target } => Some(target),
            RetentionConfirm::None => match self.values() {
                Some(values) => Some(values.title_retention),
                None => None,
            },
        }
    }

    /// Inline error shown inside the General card after a failed update.
    #[must_use]
    pub(super) fn general_error(&self) -> Option<&LoadDataError> {
        self.save
            .general_error
            .as_ref()
            .map(|failure| &failure.error)
    }
    pub(super) fn general_error_message(&self) -> Msg {
        self.save
            .general_error
            .as_ref()
            .map_or(Msg::SettingsSaveFailed, |failure| failure.message)
    }

    /// Inline error shown inside the Recording card after a failed retention update.
    #[must_use]
    pub(super) const fn recording_error(&self) -> Option<&LoadDataError> {
        self.save.recording_error.as_ref()
    }

    /// Pending inline confirmation when shortening title retention.
    #[must_use]
    pub(super) const fn retention_confirm(&self) -> RetentionConfirm {
        self.save.retention_confirm
    }

    /// Whether a `settings.set` update is currently in flight.
    #[must_use]
    pub(super) const fn save_activity(&self) -> SaveActivity {
        match self.save.pending {
            PendingSave::Idle => SaveActivity::Idle,
            PendingSave::InFlight { .. } => SaveActivity::Saving,
        }
    }

    /// Requests fresh settings from core when opening or retrying the Settings page.
    #[must_use]
    pub(super) fn open(&mut self) -> SettingsEffect {
        self.settings.generation = self.settings.generation.next();
        if !matches!(self.settings.state, SettingsLoadState::Ready(_)) {
            self.settings.state = SettingsLoadState::Loading;
        }
        self.save.general_error = None;
        self.save.recording_error = None;
        self.save.retention_confirm = RetentionConfirm::None;
        self.save.mcp_error = None;
        self.save.mcp_privacy_confirm = McpPrivacyConfirm::None;
        self.save.mcp_write_confirm = McpWriteConfirm::None;
        SettingsEffect::LoadSettings {
            generation: self.settings.generation,
        }
    }

    /// Applies the reply from `settings.get`, dropping stale generations and preserving any active
    /// save in flight.
    pub(super) fn apply_loaded(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::settings::SettingsResponse, LoadDataError>,
    ) {
        if !self.settings.generation.accepts(generation) {
            return;
        }
        if matches!(self.save.pending, PendingSave::InFlight { .. }) {
            return;
        }
        match result {
            Ok(response) => {
                self.settings.state = SettingsLoadState::Ready(SettingsValues::from(response));
                self.save.general_error = None;
                self.save.recording_error = None;
                self.save.mcp_error = None;
                self.save.mcp_privacy_confirm = McpPrivacyConfirm::None;
                self.save.mcp_write_confirm = McpWriteConfirm::None;
            }
            Err(error) => {
                if matches!(self.settings.state, SettingsLoadState::Ready(_)) {
                    self.save.general_error = Some(error.into());
                } else {
                    self.settings.state = SettingsLoadState::Failed(error);
                }
            }
        }
    }

    /// Starts a one-field `settings.set` mutation for the General group with optimistic display
    /// and rollback snapshot.
    #[must_use]
    pub(super) fn change_general(&mut self, change: GeneralSettingChange) -> SettingsEffect {
        if matches!(self.save.pending, PendingSave::InFlight { .. }) {
            return SettingsEffect::None;
        }
        let SettingsLoadState::Ready(current) = &mut self.settings.state else {
            return SettingsEffect::None;
        };
        if !current.differs_from_general(change) {
            return SettingsEffect::None;
        }
        let previous = *current;
        current.apply_general_change(change);
        self.save.general_change = Some(change);
        self.save.general_error = None;
        self.save.generation = self.save.generation.next();
        self.save.pending = PendingSave::InFlight {
            generation: self.save.generation,
            previous,
            group: SaveGroup::General,
        };
        SettingsEffect::SaveSettings {
            request: change.into_request(),
            generation: self.save.generation,
        }
    }

    /// Handles a user selection in the Title retention dropdown: shortening asks for inline
    /// confirmation first; lengthening sends `settings.set` immediately.
    #[must_use]
    pub(super) fn select_title_retention(
        &mut self,
        target: wire::settings::TitleRetention,
    ) -> SettingsEffect {
        if matches!(self.save.pending, PendingSave::InFlight { .. }) {
            return SettingsEffect::None;
        }
        let SettingsLoadState::Ready(current) = &self.settings.state else {
            return SettingsEffect::None;
        };
        match classify_retention_change(current.title_retention, target) {
            RetentionTransition::Unchanged => {
                self.save.retention_confirm = RetentionConfirm::None;
                SettingsEffect::None
            }
            RetentionTransition::Shorter => {
                self.save.recording_error = None;
                self.save.retention_confirm = RetentionConfirm::Pending { target };
                SettingsEffect::None
            }
            RetentionTransition::Longer => {
                self.save.retention_confirm = RetentionConfirm::None;
                self.begin_title_retention_save(target)
            }
        }
    }

    /// Confirms a pending shorter title retention selection and emits `settings.set`.
    #[must_use]
    pub(super) fn confirm_title_retention(&mut self) -> SettingsEffect {
        if matches!(self.save.pending, PendingSave::InFlight { .. }) {
            return SettingsEffect::None;
        }
        let RetentionConfirm::Pending { target } = self.save.retention_confirm else {
            return SettingsEffect::None;
        };
        self.save.retention_confirm = RetentionConfirm::None;
        self.begin_title_retention_save(target)
    }

    /// Dismisses a pending shorter title retention confirmation without saving.
    pub(super) fn cancel_title_retention(&mut self) {
        self.save.retention_confirm = RetentionConfirm::None;
    }

    fn begin_title_retention_save(
        &mut self,
        target: wire::settings::TitleRetention,
    ) -> SettingsEffect {
        let SettingsLoadState::Ready(current) = &mut self.settings.state else {
            return SettingsEffect::None;
        };
        if current.title_retention == target {
            return SettingsEffect::None;
        }
        let previous = *current;
        current.title_retention = target;
        self.save.recording_error = None;
        self.save.generation = self.save.generation.next();
        self.save.pending = PendingSave::InFlight {
            generation: self.save.generation,
            previous,
            group: SaveGroup::Recording,
        };
        SettingsEffect::SaveSettings {
            request: wire::settings::SettingsSetRequest {
                title_retention: Some(target),
                ..Default::default()
            },
            generation: self.save.generation,
        }
    }

    /// Applies the reply from `settings.set`; on failure reverts the displayed control value and
    /// records an inline error on the originating card (General or Recording).
    pub(super) fn apply_saved(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::settings::SettingsResponse, LoadDataError>,
    ) {
        let PendingSave::InFlight {
            generation: active,
            previous,
            group,
        } = self.save.pending
        else {
            return;
        };
        if !active.accepts(generation) {
            return;
        }
        self.save.pending = PendingSave::Idle;
        match result {
            Ok(response) => {
                self.settings.state = SettingsLoadState::Ready(SettingsValues::from(response));
                match group {
                    SaveGroup::General => self.save.general_error = None,
                    SaveGroup::Recording => self.save.recording_error = None,
                    SaveGroup::McpEnabled | SaveGroup::McpPrivacy | SaveGroup::McpWrite => {
                        self.save.mcp_error = None
                    }
                }
            }
            Err(error) => {
                self.settings.state = SettingsLoadState::Ready(previous);
                match group {
                    SaveGroup::General => self.save.general_error = Some(error.into()),
                    SaveGroup::Recording => self.save.recording_error = Some(error),
                    SaveGroup::McpEnabled | SaveGroup::McpPrivacy | SaveGroup::McpWrite => {
                        self.save.mcp_error = Some(error);
                    }
                }
            }
        }
    }
}

impl Preferences {
    pub(super) const fn saving_mcp(&self) -> bool {
        matches!(
            self.save.pending,
            PendingSave::InFlight {
                group: SaveGroup::McpEnabled | SaveGroup::McpPrivacy | SaveGroup::McpWrite,
                ..
            }
        )
    }

    pub(super) const fn saving_mcp_enabled(&self) -> bool {
        matches!(
            self.save.pending,
            PendingSave::InFlight {
                group: SaveGroup::McpEnabled,
                ..
            }
        )
    }

    pub(super) const fn saving_mcp_privacy(&self) -> bool {
        matches!(
            self.save.pending,
            PendingSave::InFlight {
                group: SaveGroup::McpPrivacy,
                ..
            }
        )
    }

    pub(super) const fn saving_mcp_write(&self) -> bool {
        matches!(
            self.save.pending,
            PendingSave::InFlight {
                group: SaveGroup::McpWrite,
                ..
            }
        )
    }

    pub(super) const fn mcp_error(&self) -> Option<&LoadDataError> {
        self.save.mcp_error.as_ref()
    }

    pub(super) const fn mcp_privacy_confirm(&self) -> McpPrivacyConfirm {
        self.save.mcp_privacy_confirm
    }

    pub(super) const fn mcp_write_confirm(&self) -> McpWriteConfirm {
        self.save.mcp_write_confirm
    }

    pub(super) const fn displayed_mcp_privacy(&self) -> Option<McpPrivacy> {
        match self.save.mcp_privacy_confirm {
            McpPrivacyConfirm::Pending => Some(McpPrivacy::Detailed),
            McpPrivacyConfirm::None => match self.values() {
                Some(values) => Some(values.mcp.privacy),
                None => None,
            },
        }
    }

    pub(super) fn change_mcp_enabled(&mut self, enabled: bool) -> SettingsEffect {
        if self.save_activity() == SaveActivity::Saving {
            return SettingsEffect::None;
        }
        self.save.mcp_privacy_confirm = McpPrivacyConfirm::None;
        self.save.mcp_write_confirm = McpWriteConfirm::None;
        self.begin_mcp_save(wire::settings::McpUpdate {
            enabled: Some(enabled),
            privacy: None,
            allow_write: None,
        })
    }

    pub(super) fn select_mcp_privacy(&mut self, target: McpPrivacy) -> SettingsEffect {
        if self.save_activity() == SaveActivity::Saving {
            return SettingsEffect::None;
        }
        let Some(values) = self.values() else {
            return SettingsEffect::None;
        };
        if !values.mcp.enabled {
            return SettingsEffect::None;
        }
        let current = values.mcp.privacy;
        self.save.mcp_privacy_confirm = McpPrivacyConfirm::None;
        self.save.mcp_write_confirm = McpWriteConfirm::None;
        if current == target {
            return SettingsEffect::None;
        }
        if target == McpPrivacy::Detailed {
            self.save.mcp_error = None;
            self.save.mcp_privacy_confirm = McpPrivacyConfirm::Pending;
            SettingsEffect::None
        } else {
            self.begin_mcp_save(wire::settings::McpUpdate {
                enabled: None,
                privacy: Some(target),
                allow_write: None,
            })
        }
    }

    pub(super) fn confirm_mcp_privacy(&mut self) -> SettingsEffect {
        if !self.values().is_some_and(|values| values.mcp.enabled) {
            self.save.mcp_privacy_confirm = McpPrivacyConfirm::None;
            return SettingsEffect::None;
        }
        if self.save_activity() == SaveActivity::Saving
            || self.save.mcp_privacy_confirm != McpPrivacyConfirm::Pending
        {
            return SettingsEffect::None;
        }
        self.save.mcp_privacy_confirm = McpPrivacyConfirm::None;
        self.begin_mcp_save(wire::settings::McpUpdate {
            enabled: None,
            privacy: Some(McpPrivacy::Detailed),
            allow_write: None,
        })
    }

    pub(super) fn cancel_mcp_privacy(&mut self) {
        self.save.mcp_privacy_confirm = McpPrivacyConfirm::None;
    }

    pub(super) fn change_mcp_write(&mut self, allow_write: bool) -> SettingsEffect {
        if self.save_activity() == SaveActivity::Saving {
            return SettingsEffect::None;
        }
        let Some(values) = self.values() else {
            return SettingsEffect::None;
        };
        if !values.mcp.enabled {
            return SettingsEffect::None;
        }
        let current = values.mcp.allow_write;
        self.save.mcp_privacy_confirm = McpPrivacyConfirm::None;
        self.save.mcp_write_confirm = McpWriteConfirm::None;
        if current == allow_write {
            return SettingsEffect::None;
        }
        if allow_write {
            self.save.mcp_error = None;
            self.save.mcp_write_confirm = McpWriteConfirm::Pending;
            SettingsEffect::None
        } else {
            self.begin_mcp_save(wire::settings::McpUpdate {
                enabled: None,
                privacy: None,
                allow_write: Some(false),
            })
        }
    }

    pub(super) fn confirm_mcp_write(&mut self) -> SettingsEffect {
        if !self.values().is_some_and(|values| values.mcp.enabled) {
            self.save.mcp_write_confirm = McpWriteConfirm::None;
            return SettingsEffect::None;
        }
        if self.save_activity() == SaveActivity::Saving
            || self.save.mcp_write_confirm != McpWriteConfirm::Pending
        {
            return SettingsEffect::None;
        }
        self.save.mcp_write_confirm = McpWriteConfirm::None;
        self.begin_mcp_save(wire::settings::McpUpdate {
            enabled: None,
            privacy: None,
            allow_write: Some(true),
        })
    }

    pub(super) fn cancel_mcp_write(&mut self) {
        self.save.mcp_write_confirm = McpWriteConfirm::None;
    }

    fn begin_mcp_save(&mut self, update: wire::settings::McpUpdate) -> SettingsEffect {
        let SettingsLoadState::Ready(current) = &mut self.settings.state else {
            return SettingsEffect::None;
        };
        let next = wire::settings::McpSettings {
            enabled: update.enabled.unwrap_or(current.mcp.enabled),
            privacy: update.privacy.unwrap_or(current.mcp.privacy),
            allow_write: update.allow_write.unwrap_or(current.mcp.allow_write),
        };
        if current.mcp == next {
            return SettingsEffect::None;
        }
        let previous = *current;
        current.mcp = next;
        self.save.mcp_error = None;
        self.save.generation = self.save.generation.next();
        self.save.pending = PendingSave::InFlight {
            generation: self.save.generation,
            previous,
            group: if update.enabled.is_some() {
                SaveGroup::McpEnabled
            } else if update.privacy.is_some() {
                SaveGroup::McpPrivacy
            } else {
                SaveGroup::McpWrite
            },
        };
        SettingsEffect::SaveSettings {
            request: wire::settings::SettingsSetRequest {
                mcp: Some(update),
                ..Default::default()
            },
            generation: self.save.generation,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::RequestCoreError;

    #[test]
    fn mcp_privacy_confirmation_without_loaded_values_clears_pending() {
        for state in [
            SettingsLoadState::Loading,
            SettingsLoadState::Failed(LoadDataError::from(RequestCoreError::Disconnected)),
        ] {
            let mut preferences = Preferences::new();
            preferences.settings.state = state;
            preferences.save.mcp_privacy_confirm = McpPrivacyConfirm::Pending;

            assert_eq!(preferences.confirm_mcp_privacy(), SettingsEffect::None);
            assert_eq!(preferences.mcp_privacy_confirm(), McpPrivacyConfirm::None);
            assert_eq!(preferences.save_activity(), SaveActivity::Idle);
        }
    }
}
