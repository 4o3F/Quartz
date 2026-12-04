//! Settings page view model: General, Recording, Data, Browser, and About groups (07 section 7, 03 section 6, 05 section 2.1).

use quartz_protocol as wire;

use crate::{format::Msg, link::LoadDataError};
#[cfg(feature = "preview")]
mod preview;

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
/// Maximum number of recent backups listed in the Data group.
pub(crate) const MAX_VISIBLE_BACKUPS: usize = 5;
/// Maximum number of logical days accepted by a single `data.delete_range` request (03 section 6).
pub(crate) const MAX_DELETE_RANGE_DAYS: usize = wire::query::RANGE_MAX_DAYS;
/// Sort rank for [`wire::settings::TitleRetention::Forever`] so finite periods always compare shorter.
const RETENTION_RANK_FOREVER: u32 = u32::MAX;

/// Monotonic generation counter for dropping late Settings page responses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) struct SettingsGeneration(u64);

impl SettingsGeneration {
    /// Returns the next monotonic generation.
    #[must_use]
    pub(crate) const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    /// Returns whether `incoming` matches the active generation.
    #[must_use]
    pub(crate) const fn accepts(self, incoming: Self) -> bool {
        self.0 == incoming.0
    }
}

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
}

impl From<wire::settings::SettingsResponse> for SettingsValues {
    fn from(response: wire::settings::SettingsResponse) -> Self {
        Self {
            autostart: response.autostart,
            title_retention: response.title_retention,
            ui: response.ui,
            effective: response.effective,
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

/// Sorts backup entries newest-first (breaking ties by descending file name) and keeps at most
/// [`MAX_VISIBLE_BACKUPS`] entries.
#[must_use]
pub(crate) fn visible_backups(entries: &[wire::data::BackupEntry]) -> Vec<wire::data::BackupEntry> {
    let mut sorted = entries.to_vec();
    sorted.sort_by(|left, right| {
        right
            .created_utc_ms
            .cmp(&left.created_utc_ms)
            .then_with(|| right.file_name.cmp(&left.file_name))
    });
    sorted.truncate(MAX_VISIBLE_BACKUPS);
    sorted
}

/// Normalized `data.info` snapshot displayed in the Data and About groups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DataInfoView {
    pub(crate) database_path: String,
    pub(crate) database_bytes: u64,
    pub(crate) logs_path: String,
    pub(crate) backups: Vec<wire::data::BackupEntry>,
    pub(crate) backup_count: usize,
}

impl From<wire::data::DataInfoResponse> for DataInfoView {
    fn from(response: wire::data::DataInfoResponse) -> Self {
        let backups = visible_backups(&response.backups);
        let backup_count = backups.len();
        Self {
            database_path: response.database_path,
            database_bytes: response.database_bytes,
            logs_path: response.logs_path,
            backups,
            backup_count,
        }
    }
}

/// Load state of `data.info`.
#[derive(Debug)]
pub(crate) enum DataInfoLoadState {
    Loading,
    Ready(DataInfoView),
    Failed(LoadDataError),
}

/// Load state of `core.status`.
#[derive(Debug)]
pub(crate) enum CoreStatusLoadState {
    Loading,
    Ready(wire::status::CoreStatusResponse),
    Failed(LoadDataError),
}

/// Load state of `browser_hosts.status`.
#[derive(Debug)]
pub(crate) enum BrowserHostsLoadState {
    Loading,
    Ready(Vec<wire::browser_hosts::BrowserHostEntry>),
    Failed(LoadDataError),
}

/// User-facing status label category for a browser Native Messaging host row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BrowserHostDisplayStatus {
    Connected,
    NotConnected,
    NeedsRepair,
    HostMissing,
}

/// Derived read-only UI status for one browser host row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BrowserHostPresentation {
    pub(crate) browser: wire::browser::BrowserKind,
    pub(crate) status: BrowserHostDisplayStatus,
}

/// Maps a wire [`wire::browser_hosts::BrowserHostEntry`] to its displayed status.
#[must_use]
pub(crate) const fn browser_host_presentation(
    entry: wire::browser_hosts::BrowserHostEntry,
) -> BrowserHostPresentation {
    let status = match (entry.registration, entry.connected) {
        (wire::browser_hosts::BrowserHostRegistration::HostMissing, _) => {
            BrowserHostDisplayStatus::HostMissing
        }
        (wire::browser_hosts::BrowserHostRegistration::NeedsRepair, _) => {
            BrowserHostDisplayStatus::NeedsRepair
        }
        (
            wire::browser_hosts::BrowserHostRegistration::Registered,
            wire::browser_hosts::BrowserHostConnection::Connected,
        ) => BrowserHostDisplayStatus::Connected,
        (
            wire::browser_hosts::BrowserHostRegistration::Registered,
            wire::browser_hosts::BrowserHostConnection::Disconnected,
        ) => BrowserHostDisplayStatus::NotConnected,
    };
    BrowserHostPresentation {
        browser: entry.browser,
        status,
    }
}

/// Currently running long-lived data maintenance operation, blocking concurrent submissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DataOperation {
    #[default]
    Idle,
    BackingUp,
    Compacting,
    Deleting,
}

impl DataOperation {
    /// Returns whether any data maintenance operation is currently in flight.
    #[must_use]
    pub(crate) const fn is_busy(self) -> bool {
        !matches!(self, Self::Idle)
    }
}

/// Result or failure notice for the Compact database section.
#[derive(Debug, Default)]
pub(crate) enum CompactNotice {
    #[default]
    None,
    Succeeded(wire::data::DataCompactResponse),
    Failed(LoadDataError),
}

/// Result or failure notice for the Delete by date range section.
#[derive(Debug, Default)]
pub(crate) enum DeleteNotice {
    #[default]
    None,
    Succeeded {
        deleted_ms: i64,
    },
    Failed(LoadDataError),
}

/// Validation failure for the inclusive UI date-range deletion selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ValidateDeleteRangeError {
    MissingDates,
    EndBeforeStart,
    EndAfterYesterday,
    ExceedsMaxSpan,
}

/// Validated inclusive UI date range paired with its half-open protocol request `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ValidatedDeleteRange {
    pub(crate) start_inclusive: wire::topic::LocalDate,
    pub(crate) end_inclusive: wire::topic::LocalDate,
    pub(crate) request: wire::data::DataDeleteRangeRequest,
    pub(crate) days: usize,
}

/// Latest selectable inclusive logical date for deletion: yesterday relative to `logical_today`.
#[must_use]
pub(crate) fn max_deletable_date(
    logical_today: wire::topic::LocalDate,
) -> Option<wire::topic::LocalDate> {
    logical_today.yesterday().ok()
}

/// Validates an inclusive `[start_inclusive, end_inclusive]` selection against `logical_today`
/// and converts it to the half-open `data.delete_range` protocol request `[start_date, end_date)`.
///
/// # Errors
/// Rejects reversed ranges, dates on or after `logical_today`, or spans longer than
/// [`MAX_DELETE_RANGE_DAYS`].
pub(crate) fn build_delete_range_request(
    start_inclusive: wire::topic::LocalDate,
    end_inclusive: wire::topic::LocalDate,
    logical_today: wire::topic::LocalDate,
) -> Result<ValidatedDeleteRange, ValidateDeleteRangeError> {
    let Some(yesterday) = max_deletable_date(logical_today) else {
        return Err(ValidateDeleteRangeError::EndAfterYesterday);
    };
    if start_inclusive > end_inclusive {
        return Err(ValidateDeleteRangeError::EndBeforeStart);
    }
    if end_inclusive > yesterday {
        return Err(ValidateDeleteRangeError::EndAfterYesterday);
    }
    let Ok(end_exclusive) = end_inclusive.tomorrow() else {
        return Err(ValidateDeleteRangeError::EndAfterYesterday);
    };
    let mut cursor = start_inclusive;
    let mut days: usize = 0;
    while cursor < end_exclusive {
        if days == MAX_DELETE_RANGE_DAYS {
            return Err(ValidateDeleteRangeError::ExceedsMaxSpan);
        }
        days += 1;
        let Ok(next) = cursor.tomorrow() else {
            return Err(ValidateDeleteRangeError::ExceedsMaxSpan);
        };
        cursor = next;
    }
    if days == 0 {
        return Err(ValidateDeleteRangeError::EndBeforeStart);
    }
    Ok(ValidatedDeleteRange {
        start_inclusive,
        end_inclusive,
        request: wire::data::DataDeleteRangeRequest {
            start_date: start_inclusive,
            end_date: end_exclusive,
        },
        days,
    })
}

/// Inline confirmation state for date-range deletion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DeleteRangeConfirm {
    #[default]
    None,
    Pending(ValidatedDeleteRange),
}

/// Side effect emitted by [`SettingsPage`] state transitions.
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

#[derive(Debug)]
struct SettingsSave {
    generation: SettingsGeneration,
    pending: PendingSave,
    general_error: Option<SettingFailure>,
    general_change: Option<GeneralSettingChange>,
    recording_error: Option<LoadDataError>,
    retention_confirm: RetentionConfirm,
}

#[derive(Debug)]
struct DataOpState {
    operation: DataOperation,
    generation: SettingsGeneration,
    backup_error: Option<LoadDataError>,
    compact_notice: CompactNotice,
}

#[derive(Debug)]
struct DeleteRangeDraft {
    start: Option<wire::topic::LocalDate>,
    end: Option<wire::topic::LocalDate>,
    confirm: DeleteRangeConfirm,
    notice: DeleteNotice,
}

/// Settings requests, edits and maintenance operations keep independent generations.
#[derive(Debug)]
pub(crate) struct SettingsPage {
    settings: RequestState<SettingsLoadState>,
    save: SettingsSave,
    data_info: RequestState<DataInfoLoadState>,
    core_status: RequestState<CoreStatusLoadState>,
    maintenance: DataOpState,
    deletion: DeleteRangeDraft,
    browser_hosts: RequestState<BrowserHostsLoadState>,
}

impl Default for SettingsPage {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsPage {
    /// Creates an unloaded Settings page state machine.
    #[must_use]
    pub(crate) fn new() -> Self {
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
            },
            data_info: RequestState {
                state: DataInfoLoadState::Loading,
                generation: SettingsGeneration::default(),
            },
            core_status: RequestState {
                state: CoreStatusLoadState::Loading,
                generation: SettingsGeneration::default(),
            },
            maintenance: DataOpState {
                operation: DataOperation::Idle,
                generation: SettingsGeneration::default(),
                backup_error: None,
                compact_notice: CompactNotice::None,
            },
            deletion: DeleteRangeDraft {
                start: None,
                end: None,
                confirm: DeleteRangeConfirm::None,
                notice: DeleteNotice::None,
            },
            browser_hosts: RequestState {
                state: BrowserHostsLoadState::Loading,
                generation: SettingsGeneration::default(),
            },
        }
    }

    /// Current load state of `settings.get`.
    #[must_use]
    pub(crate) const fn state(&self) -> &SettingsLoadState {
        &self.settings.state
    }

    /// Currently displayed settings values once loaded.
    #[must_use]
    pub(crate) const fn values(&self) -> Option<&SettingsValues> {
        match &self.settings.state {
            SettingsLoadState::Ready(values) => Some(values),
            SettingsLoadState::Loading | SettingsLoadState::Failed(_) => None,
        }
    }

    pub(crate) const fn saving_retention(&self) -> bool {
        matches!(
            self.save.pending,
            PendingSave::InFlight {
                group: SaveGroup::Recording,
                ..
            }
        )
    }

    pub(crate) const fn general_change(&self) -> Option<GeneralSettingChange> {
        self.save.general_change
    }

    /// Title retention value shown in the dropdown (reflects pending confirmation target if open).
    #[must_use]
    pub(crate) const fn displayed_title_retention(&self) -> Option<wire::settings::TitleRetention> {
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
    pub(crate) fn general_error(&self) -> Option<&LoadDataError> {
        self.save
            .general_error
            .as_ref()
            .map(|failure| &failure.error)
    }
    pub(crate) fn general_error_message(&self) -> Msg {
        self.save
            .general_error
            .as_ref()
            .map_or(Msg::SettingsSaveFailed, |failure| failure.message)
    }

    /// Inline error shown inside the Recording card after a failed retention update.
    #[must_use]
    pub(crate) const fn recording_error(&self) -> Option<&LoadDataError> {
        self.save.recording_error.as_ref()
    }

    /// Pending inline confirmation when shortening title retention.
    #[must_use]
    pub(crate) const fn retention_confirm(&self) -> RetentionConfirm {
        self.save.retention_confirm
    }

    /// Whether a `settings.set` update is currently in flight.
    #[must_use]
    pub(crate) const fn save_activity(&self) -> SaveActivity {
        match self.save.pending {
            PendingSave::Idle => SaveActivity::Idle,
            PendingSave::InFlight { .. } => SaveActivity::Saving,
        }
    }

    /// Current load state of `data.info`.
    #[must_use]
    pub(crate) const fn data_info(&self) -> &DataInfoLoadState {
        &self.data_info.state
    }

    /// Current load state of `core.status`.
    #[must_use]
    pub(crate) const fn core_status(&self) -> &CoreStatusLoadState {
        &self.core_status.state
    }

    /// Currently active long-running data maintenance operation.
    #[must_use]
    pub(crate) const fn data_operation(&self) -> DataOperation {
        self.maintenance.operation
    }

    /// Inline error from the last failed manual backup request.
    #[must_use]
    pub(crate) const fn backup_error(&self) -> Option<&LoadDataError> {
        self.maintenance.backup_error.as_ref()
    }

    /// Latest success or failure notice from database compaction.
    #[must_use]
    pub(crate) const fn compact_notice(&self) -> &CompactNotice {
        &self.maintenance.compact_notice
    }

    /// Selected inclusive start date for deletion.
    #[must_use]
    pub(crate) const fn delete_start(&self) -> Option<wire::topic::LocalDate> {
        self.deletion.start
    }

    /// Selected inclusive end date for deletion.
    #[must_use]
    pub(crate) const fn delete_end(&self) -> Option<wire::topic::LocalDate> {
        self.deletion.end
    }

    /// Active inline confirmation block for date-range deletion.
    #[must_use]
    pub(crate) const fn delete_confirm(&self) -> DeleteRangeConfirm {
        self.deletion.confirm
    }

    /// Latest success or failure notice from date-range deletion.
    #[must_use]
    pub(crate) const fn delete_notice(&self) -> &DeleteNotice {
        &self.deletion.notice
    }

    /// Current load state of `browser_hosts.status`.
    #[must_use]
    pub(crate) const fn browser_hosts(&self) -> &BrowserHostsLoadState {
        &self.browser_hosts.state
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
        let (Some(start), Some(end)) = (self.deletion.start, self.deletion.end) else {
            return Err(ValidateDeleteRangeError::MissingDates);
        };
        build_delete_range_request(start, end, logical_today)
    }

    /// Requests fresh settings from core when opening or retrying the Settings page.
    #[must_use]
    pub(crate) fn open(&mut self) -> SettingsEffect {
        self.settings.generation = self.settings.generation.next();
        if !matches!(self.settings.state, SettingsLoadState::Ready(_)) {
            self.settings.state = SettingsLoadState::Loading;
        }
        self.save.general_error = None;
        self.save.recording_error = None;
        self.save.retention_confirm = RetentionConfirm::None;
        SettingsEffect::LoadSettings {
            generation: self.settings.generation,
        }
    }

    /// Requests fresh `data.info` metadata for the Data and About cards.
    #[must_use]
    pub(crate) fn load_data_info(&mut self) -> SettingsEffect {
        self.data_info.generation = self.data_info.generation.next();
        if !matches!(self.data_info.state, DataInfoLoadState::Ready(_)) {
            self.data_info.state = DataInfoLoadState::Loading;
        }
        SettingsEffect::LoadDataInfo {
            generation: self.data_info.generation,
        }
    }

    /// Requests fresh `core.status` metadata for the About card.
    #[must_use]
    pub(crate) fn load_core_status(&mut self) -> SettingsEffect {
        self.core_status.generation = self.core_status.generation.next();
        if !matches!(self.core_status.state, CoreStatusLoadState::Ready(_)) {
            self.core_status.state = CoreStatusLoadState::Loading;
        }
        SettingsEffect::LoadCoreStatus {
            generation: self.core_status.generation,
        }
    }

    /// Requests fresh `browser_hosts.status` metadata for the Browser card.
    #[must_use]
    pub(crate) fn load_browser_hosts(&mut self) -> SettingsEffect {
        self.browser_hosts.generation = self.browser_hosts.generation.next();
        if !matches!(self.browser_hosts.state, BrowserHostsLoadState::Ready(_)) {
            self.browser_hosts.state = BrowserHostsLoadState::Loading;
        }
        SettingsEffect::LoadBrowserHosts {
            generation: self.browser_hosts.generation,
        }
    }

    /// Applies the reply from `settings.get`, dropping stale generations and preserving any active
    /// save in flight.
    pub(crate) fn apply_loaded(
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

    /// Applies the reply from `data.info`, dropping stale generations.
    pub(crate) fn apply_data_info_loaded(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::data::DataInfoResponse, LoadDataError>,
    ) {
        if !self.data_info.generation.accepts(generation) {
            return;
        }
        match result {
            Ok(response) => {
                self.data_info.state = DataInfoLoadState::Ready(DataInfoView::from(response));
            }
            Err(error) => {
                if !matches!(self.data_info.state, DataInfoLoadState::Ready(_)) {
                    self.data_info.state = DataInfoLoadState::Failed(error);
                }
            }
        }
    }

    /// Applies the reply from `core.status`, dropping stale generations.
    pub(crate) fn apply_core_status_loaded(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::status::CoreStatusResponse, LoadDataError>,
    ) {
        if !self.core_status.generation.accepts(generation) {
            return;
        }
        match result {
            Ok(response) => {
                self.core_status.state = CoreStatusLoadState::Ready(response);
            }
            Err(error) => {
                if !matches!(self.core_status.state, CoreStatusLoadState::Ready(_)) {
                    self.core_status.state = CoreStatusLoadState::Failed(error);
                }
            }
        }
    }

    /// Keeps the About recording status synchronized with live `StateSnapshot` pushes.
    pub(crate) fn sync_recording_state(
        &mut self,
        recording: bool,
        stop_reason: Option<wire::status::StopReason>,
    ) {
        if let CoreStatusLoadState::Ready(status) = &mut self.core_status.state {
            status.recording = recording;
            status.stop_reason = stop_reason;
        }
    }

    /// Applies the reply from `browser_hosts.status`, dropping stale generations.
    pub(crate) fn apply_browser_hosts_loaded(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::browser_hosts::BrowserHostsStatusResponse, LoadDataError>,
    ) {
        if !self.browser_hosts.generation.accepts(generation) {
            return;
        }
        match result {
            Ok(response) => {
                self.browser_hosts.state = BrowserHostsLoadState::Ready(response.hosts);
            }
            Err(error) => {
                if !matches!(self.browser_hosts.state, BrowserHostsLoadState::Ready(_)) {
                    self.browser_hosts.state = BrowserHostsLoadState::Failed(error);
                }
            }
        }
    }

    /// Keeps per-browser live connection flags synchronized with `StateSnapshot` pushes.
    pub(crate) fn sync_browser_streams(&mut self, streams: &[wire::status::BrowserStream]) {
        if let BrowserHostsLoadState::Ready(hosts) = &mut self.browser_hosts.state {
            for host in hosts {
                host.connected = if streams.iter().any(|stream| stream.browser == host.browser) {
                    wire::browser_hosts::BrowserHostConnection::Connected
                } else {
                    wire::browser_hosts::BrowserHostConnection::Disconnected
                };
            }
        }
    }

    /// Revalidates open date-range confirmation if the logical day changes.
    pub(crate) fn on_logical_date_changed(&mut self, logical_today: wire::topic::LocalDate) {
        if let DeleteRangeConfirm::Pending(range) = self.deletion.confirm
            && build_delete_range_request(range.start_inclusive, range.end_inclusive, logical_today)
                .is_err()
        {
            self.deletion.confirm = DeleteRangeConfirm::None;
        }
    }

    /// Starts a one-field `settings.set` mutation for the General group with optimistic display
    /// and rollback snapshot.
    #[must_use]
    pub(crate) fn change_general(&mut self, change: GeneralSettingChange) -> SettingsEffect {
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
    pub(crate) fn select_title_retention(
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
    pub(crate) fn confirm_title_retention(&mut self) -> SettingsEffect {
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
    pub(crate) fn cancel_title_retention(&mut self) {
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
    pub(crate) fn apply_saved(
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
                }
            }
            Err(error) => {
                self.settings.state = SettingsLoadState::Ready(previous);
                match group {
                    SaveGroup::General => self.save.general_error = Some(error.into()),
                    SaveGroup::Recording => self.save.recording_error = Some(error),
                }
            }
        }
    }

    /// Triggers `data.backup` unless another data maintenance operation is already running.
    #[must_use]
    pub(crate) fn start_backup(&mut self) -> SettingsEffect {
        if self.maintenance.operation.is_busy() {
            return SettingsEffect::None;
        }
        self.maintenance.backup_error = None;
        self.maintenance.operation = DataOperation::BackingUp;
        self.maintenance.generation = self.maintenance.generation.next();
        SettingsEffect::Backup {
            generation: self.maintenance.generation,
        }
    }

    /// Applies the `data.backup` reply and refreshes `data.info` on success.
    #[must_use]
    pub(crate) fn apply_backup_finished(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::data::BackupEntry, LoadDataError>,
    ) -> SettingsEffect {
        if self.maintenance.operation != DataOperation::BackingUp
            || !self.maintenance.generation.accepts(generation)
        {
            return SettingsEffect::None;
        }
        self.maintenance.operation = DataOperation::Idle;
        match result {
            Ok(_) => {
                self.maintenance.backup_error = None;
                self.load_data_info()
            }
            Err(error) => {
                self.maintenance.backup_error = Some(error);
                SettingsEffect::None
            }
        }
    }

    /// Triggers `data.compact` unless another data maintenance operation is already running.
    #[must_use]
    pub(crate) fn start_compact(&mut self) -> SettingsEffect {
        if self.maintenance.operation.is_busy() {
            return SettingsEffect::None;
        }
        self.maintenance.compact_notice = CompactNotice::None;
        self.maintenance.operation = DataOperation::Compacting;
        self.maintenance.generation = self.maintenance.generation.next();
        SettingsEffect::Compact {
            generation: self.maintenance.generation,
        }
    }

    /// Applies the `data.compact` reply and refreshes `data.info` on success.
    #[must_use]
    pub(crate) fn apply_compact_finished(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::data::DataCompactResponse, LoadDataError>,
    ) -> SettingsEffect {
        if self.maintenance.operation != DataOperation::Compacting
            || !self.maintenance.generation.accepts(generation)
        {
            return SettingsEffect::None;
        }
        self.maintenance.operation = DataOperation::Idle;
        match result {
            Ok(response) => {
                self.maintenance.compact_notice = CompactNotice::Succeeded(response);
                self.load_data_info()
            }
            Err(error) => {
                self.maintenance.compact_notice = CompactNotice::Failed(error);
                SettingsEffect::None
            }
        }
    }

    /// Sets the inclusive deletion start date, capped at yesterday relative to `logical_today`.
    pub(crate) fn set_delete_start(
        &mut self,
        date: wire::topic::LocalDate,
        logical_today: wire::topic::LocalDate,
    ) {
        let Some(yesterday) = max_deletable_date(logical_today) else {
            return;
        };
        let capped = date.min(yesterday);
        self.deletion.start = Some(capped);
        self.deletion.confirm = DeleteRangeConfirm::None;
        self.deletion.notice = DeleteNotice::None;
    }

    /// Sets the inclusive deletion end date, capped at yesterday relative to `logical_today`.
    pub(crate) fn set_delete_end(
        &mut self,
        date: wire::topic::LocalDate,
        logical_today: wire::topic::LocalDate,
    ) {
        let Some(yesterday) = max_deletable_date(logical_today) else {
            return;
        };
        let capped = date.min(yesterday);
        self.deletion.end = Some(capped);
        self.deletion.confirm = DeleteRangeConfirm::None;
        self.deletion.notice = DeleteNotice::None;
    }

    /// Opens the inline confirmation block for the current valid range without issuing a request.
    pub(crate) fn request_delete_range(&mut self, logical_today: wire::topic::LocalDate) {
        if self.maintenance.operation.is_busy() {
            return;
        }
        if let Ok(validated) = self.delete_range_validation(logical_today) {
            self.deletion.notice = DeleteNotice::None;
            self.deletion.confirm = DeleteRangeConfirm::Pending(validated);
        }
    }

    /// Dismisses the inline date-range deletion confirmation block.
    pub(crate) fn cancel_delete_range(&mut self) {
        self.deletion.confirm = DeleteRangeConfirm::None;
    }

    /// Confirms date-range deletion after inline confirmation and emits `data.delete_range`.
    #[must_use]
    pub(crate) fn confirm_delete_range(
        &mut self,
        logical_today: wire::topic::LocalDate,
    ) -> SettingsEffect {
        if self.maintenance.operation.is_busy() {
            return SettingsEffect::None;
        }
        let DeleteRangeConfirm::Pending(pending) = self.deletion.confirm else {
            return SettingsEffect::None;
        };
        let Ok(validated) = build_delete_range_request(
            pending.start_inclusive,
            pending.end_inclusive,
            logical_today,
        ) else {
            self.deletion.confirm = DeleteRangeConfirm::None;
            return SettingsEffect::None;
        };
        self.deletion.confirm = DeleteRangeConfirm::None;
        self.deletion.notice = DeleteNotice::None;
        self.maintenance.operation = DataOperation::Deleting;
        self.maintenance.generation = self.maintenance.generation.next();
        SettingsEffect::DeleteRange {
            request: validated.request,
            generation: self.maintenance.generation,
        }
    }

    /// Applies the `data.delete_range` reply and refreshes `data.info` on success.
    #[must_use]
    pub(crate) fn apply_delete_finished(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::data::DataDeleteRangeResponse, LoadDataError>,
    ) -> SettingsEffect {
        if self.maintenance.operation != DataOperation::Deleting
            || !self.maintenance.generation.accepts(generation)
        {
            return SettingsEffect::None;
        }
        self.maintenance.operation = DataOperation::Idle;
        match result {
            Ok(response) => {
                self.deletion.notice = DeleteNotice::Succeeded {
                    deleted_ms: response.deleted_ms,
                };
                self.load_data_info()
            }
            Err(error) => {
                self.deletion.notice = DeleteNotice::Failed(error);
                SettingsEffect::None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::RequestCoreError;
    use jiff::civil::date;

    fn sample_response(
        resident: wire::settings::ResidentEnabled,
        prewarm_enabled: wire::settings::PrewarmEnabled,
        prewarm_on_battery: wire::settings::PrewarmOnBattery,
    ) -> wire::settings::SettingsResponse {
        let ui = wire::settings::UiSettings {
            resident: wire::settings::ResidentSettings { enabled: resident },
            prewarm: wire::settings::PrewarmSettings {
                enabled: prewarm_enabled,
                on_battery: prewarm_on_battery,
            },
            language: wire::settings::UiLanguageSetting::Auto,
            hour_cycle: wire::settings::HourCycleSetting::Auto,
            first_day_of_week: wire::settings::FirstDayOfWeekSetting::Auto,
        };
        let system = wire::settings::EffectiveUiSettings {
            resident: wire::settings::ResidentSettings::default(),
            prewarm: wire::settings::PrewarmSettings::default(),
            ui_language: wire::state::UiLanguage::SimplifiedChinese,
            locale: Some(wire::state::LocaleSettings {
                hour_cycle: wire::state::HourCycle::H24,
                first_day_of_week: wire::state::Weekday::Monday,
            }),
        };
        wire::settings::SettingsResponse {
            selfreg: None,
            ui,
            effective: ui.resolve(system),
            autostart: wire::settings::AutostartEnabled::Disabled,
            title_retention: wire::settings::TitleRetention::Forever,
        }
    }

    fn ready_page() -> SettingsPage {
        let mut page = SettingsPage::new();
        let SettingsEffect::LoadSettings { generation } = page.open() else {
            panic!("opening settings emits LoadSettings");
        };
        page.apply_loaded(
            generation,
            Ok(sample_response(
                wire::settings::ResidentEnabled::Enabled,
                wire::settings::PrewarmEnabled::Enabled,
                wire::settings::PrewarmOnBattery::Blocked,
            )),
        );
        page
    }

    #[test]
    fn prewarm_rows_appear_only_when_resident_is_disabled_and_battery_only_when_prewarm_is_enabled()
    {
        let resident_on = SettingsValues::from(sample_response(
            wire::settings::ResidentEnabled::Enabled,
            wire::settings::PrewarmEnabled::Enabled,
            wire::settings::PrewarmOnBattery::Allowed,
        ));
        assert_eq!(resident_on.prewarm_visibility(), RowVisibility::Hidden);
        assert_eq!(
            resident_on.prewarm_on_battery_visibility(),
            RowVisibility::Hidden
        );

        let resident_off_prewarm_on = SettingsValues::from(sample_response(
            wire::settings::ResidentEnabled::Disabled,
            wire::settings::PrewarmEnabled::Enabled,
            wire::settings::PrewarmOnBattery::Blocked,
        ));
        assert_eq!(
            resident_off_prewarm_on.prewarm_visibility(),
            RowVisibility::Visible
        );
        assert_eq!(
            resident_off_prewarm_on.prewarm_on_battery_visibility(),
            RowVisibility::Visible
        );

        let resident_off_prewarm_off = SettingsValues::from(sample_response(
            wire::settings::ResidentEnabled::Disabled,
            wire::settings::PrewarmEnabled::Disabled,
            wire::settings::PrewarmOnBattery::Allowed,
        ));
        assert_eq!(
            resident_off_prewarm_off.prewarm_visibility(),
            RowVisibility::Visible
        );
        assert_eq!(
            resident_off_prewarm_off.prewarm_on_battery_visibility(),
            RowVisibility::Hidden
        );
    }

    #[test]
    fn failed_settings_set_reverts_displayed_value_and_records_inline_error() {
        let mut page = ready_page();
        let SettingsEffect::SaveSettings {
            request,
            generation: save_gen,
        } = page.change_general(GeneralSettingChange::Autostart(
            wire::settings::AutostartEnabled::Enabled,
        ))
        else {
            panic!("toggling autostart emits SaveSettings");
        };
        assert_eq!(
            request,
            wire::settings::SettingsSetRequest {
                autostart: Some(wire::settings::AutostartEnabled::Enabled),
                ..Default::default()
            }
        );
        assert_eq!(
            page.values().expect("optimistic values").autostart,
            wire::settings::AutostartEnabled::Enabled
        );
        assert_eq!(page.save_activity(), SaveActivity::Saving);
        assert_eq!(
            page.general_change(),
            Some(GeneralSettingChange::Autostart(
                wire::settings::AutostartEnabled::Enabled
            ))
        );
        assert!(!page.saving_retention());

        page.apply_saved(
            save_gen,
            Err(LoadDataError::from(RequestCoreError::Disconnected)),
        );
        assert_eq!(page.save_activity(), SaveActivity::Idle);
        assert_eq!(
            page.values().expect("reverted values").autostart,
            wire::settings::AutostartEnabled::Disabled
        );
        assert!(page.general_error().is_some());
    }

    #[test]
    fn settings_open_loads_and_one_field_set_applies_committed_response() {
        let mut page = SettingsPage::new();
        assert!(matches!(page.state(), SettingsLoadState::Loading));
        let SettingsEffect::LoadSettings { generation } = page.open() else {
            panic!("open emits LoadSettings");
        };
        page.apply_loaded(
            generation,
            Err(LoadDataError::from(RequestCoreError::Disconnected)),
        );
        assert!(matches!(page.state(), SettingsLoadState::Failed(_)));

        let SettingsEffect::LoadSettings { generation } = page.open() else {
            panic!("retry open emits LoadSettings");
        };
        assert!(matches!(page.state(), SettingsLoadState::Loading));
        let initial = sample_response(
            wire::settings::ResidentEnabled::Enabled,
            wire::settings::PrewarmEnabled::Enabled,
            wire::settings::PrewarmOnBattery::Blocked,
        );
        page.apply_loaded(generation, Ok(initial.clone()));
        assert!(matches!(page.state(), SettingsLoadState::Ready(_)));

        assert_eq!(
            page.change_general(GeneralSettingChange::Resident(
                wire::settings::ResidentEnabled::Enabled,
            )),
            SettingsEffect::None
        );

        let SettingsEffect::SaveSettings {
            request,
            generation: save_gen,
        } = page.change_general(GeneralSettingChange::Language(
            wire::settings::UiLanguageSetting::En,
        ))
        else {
            panic!("changing language emits SaveSettings");
        };
        assert_eq!(
            request,
            wire::settings::SettingsSetRequest {
                language: Some(wire::settings::UiLanguageSetting::En),
                ..Default::default()
            }
        );

        let mut committed = initial;
        committed.ui.language = wire::settings::UiLanguageSetting::En;
        committed.effective.ui_language = wire::state::UiLanguage::English;
        page.apply_saved(save_gen, Ok(committed));

        assert_eq!(page.save_activity(), SaveActivity::Idle);
        assert!(page.general_error().is_none());
        assert_eq!(
            page.values().expect("committed values").ui.language,
            wire::settings::UiLanguageSetting::En
        );
    }

    #[test]
    fn shortening_title_retention_requires_confirmation_and_failure_reverts_with_recording_error() {
        let mut page = ready_page();
        assert_eq!(
            page.select_title_retention(wire::settings::TitleRetention::Days90),
            SettingsEffect::None
        );
        assert_eq!(
            page.retention_confirm(),
            RetentionConfirm::Pending {
                target: wire::settings::TitleRetention::Days90
            }
        );
        assert_eq!(
            page.displayed_title_retention(),
            Some(wire::settings::TitleRetention::Days90)
        );
        assert_eq!(
            page.values()
                .expect("unchanged before confirm")
                .title_retention,
            wire::settings::TitleRetention::Forever
        );

        page.cancel_title_retention();
        assert_eq!(page.retention_confirm(), RetentionConfirm::None);
        assert_eq!(
            page.displayed_title_retention(),
            Some(wire::settings::TitleRetention::Forever)
        );

        assert_eq!(
            page.select_title_retention(wire::settings::TitleRetention::Days30),
            SettingsEffect::None
        );
        let SettingsEffect::SaveSettings {
            request,
            generation,
        } = page.confirm_title_retention()
        else {
            panic!("confirming shorter retention emits SaveSettings");
        };
        assert_eq!(
            request,
            wire::settings::SettingsSetRequest {
                title_retention: Some(wire::settings::TitleRetention::Days30),
                ..Default::default()
            }
        );
        assert_eq!(page.retention_confirm(), RetentionConfirm::None);

        page.apply_saved(
            generation,
            Err(LoadDataError::from(RequestCoreError::Timeout)),
        );
        assert_eq!(
            page.values().expect("reverted retention").title_retention,
            wire::settings::TitleRetention::Forever
        );
        assert!(page.recording_error().is_some());
        assert!(page.general_error().is_none());

        // Lengthening from 30d to 365d sends immediately without confirmation.
        let mut committed = sample_response(
            wire::settings::ResidentEnabled::Enabled,
            wire::settings::PrewarmEnabled::Enabled,
            wire::settings::PrewarmOnBattery::Blocked,
        );
        committed.title_retention = wire::settings::TitleRetention::Days30;
        let SettingsEffect::LoadSettings { generation: load } = page.open() else {
            panic!("reload");
        };
        page.apply_loaded(load, Ok(committed));
        let SettingsEffect::SaveSettings { request, .. } =
            page.select_title_retention(wire::settings::TitleRetention::Days365)
        else {
            panic!("lengthening retention sends immediately");
        };
        assert_eq!(
            request,
            wire::settings::SettingsSetRequest {
                title_retention: Some(wire::settings::TitleRetention::Days365),
                ..Default::default()
            }
        );
    }

    #[test]
    fn inclusive_date_range_converts_to_half_open_and_caps_at_yesterday() {
        let today = date(2026, 11, 27);
        let yesterday = date(2026, 11, 26);
        assert_eq!(max_deletable_date(today), Some(yesterday));

        let single_day =
            build_delete_range_request(yesterday, yesterday, today).expect("single finished day");
        assert_eq!(single_day.days, 1);
        assert_eq!(
            single_day.request,
            wire::data::DataDeleteRangeRequest {
                start_date: yesterday,
                end_date: today,
            }
        );

        let multi_day = build_delete_range_request(date(2026, 11, 20), yesterday, today)
            .expect("multi-day range");
        assert_eq!(multi_day.days, 7);
        assert_eq!(
            multi_day.request,
            wire::data::DataDeleteRangeRequest {
                start_date: date(2026, 11, 20),
                end_date: today,
            }
        );

        assert_eq!(
            build_delete_range_request(date(2026, 11, 20), today, today),
            Err(ValidateDeleteRangeError::EndAfterYesterday)
        );
        assert_eq!(
            build_delete_range_request(yesterday, date(2026, 11, 20), today),
            Err(ValidateDeleteRangeError::EndBeforeStart)
        );
        assert_eq!(
            build_delete_range_request(date(2025, 11, 20), yesterday, today),
            Err(ValidateDeleteRangeError::ExceedsMaxSpan)
        );

        let mut page = ready_page();
        page.set_delete_start(date(2026, 11, 20), today);
        page.set_delete_end(date(2026, 11, 30), today);
        assert_eq!(page.delete_start(), Some(date(2026, 11, 20)));
        assert_eq!(page.delete_end(), Some(yesterday));
    }

    #[test]
    fn date_range_deletion_requires_confirmation_and_refreshes_info_after_success() {
        let today = date(2026, 11, 27);
        let mut page = ready_page();
        page.set_delete_start(date(2026, 11, 20), today);
        page.set_delete_end(date(2026, 11, 22), today);

        // Confirming before opening inline confirmation is a no-op.
        assert_eq!(page.confirm_delete_range(today), SettingsEffect::None);

        page.request_delete_range(today);
        assert!(matches!(
            page.delete_confirm(),
            DeleteRangeConfirm::Pending(range) if range.days == 3
        ));

        page.cancel_delete_range();
        assert_eq!(page.delete_confirm(), DeleteRangeConfirm::None);

        page.request_delete_range(today);
        let SettingsEffect::DeleteRange {
            request,
            generation,
        } = page.confirm_delete_range(today)
        else {
            panic!("confirmed delete emits DeleteRange");
        };
        assert_eq!(
            request,
            wire::data::DataDeleteRangeRequest {
                start_date: date(2026, 11, 20),
                end_date: date(2026, 11, 23),
            }
        );
        assert_eq!(page.data_operation(), DataOperation::Deleting);

        let follow_up = page.apply_delete_finished(
            generation,
            Ok(wire::data::DataDeleteRangeResponse {
                deleted_ms: 5_400_000,
                versions: wire::query::QueryVersions("v1".into()),
            }),
        );
        assert!(matches!(follow_up, SettingsEffect::LoadDataInfo { .. }));
        assert_eq!(page.data_operation(), DataOperation::Idle);
        assert!(matches!(
            page.delete_notice(),
            DeleteNotice::Succeeded {
                deleted_ms: 5_400_000
            }
        ));
    }

    #[test]
    fn busy_data_operation_blocks_double_submit_until_completion() {
        let today = date(2026, 11, 27);
        let mut page = ready_page();
        page.set_delete_start(date(2026, 11, 20), today);
        page.set_delete_end(date(2026, 11, 21), today);

        let SettingsEffect::Compact { generation } = page.start_compact() else {
            panic!("start_compact emits Compact");
        };
        assert_eq!(page.data_operation(), DataOperation::Compacting);
        assert_eq!(page.start_compact(), SettingsEffect::None);
        assert_eq!(page.start_backup(), SettingsEffect::None);
        page.request_delete_range(today);
        assert_eq!(page.delete_confirm(), DeleteRangeConfirm::None);

        let follow_up = page.apply_compact_finished(
            generation,
            Ok(wire::data::DataCompactResponse {
                before_bytes: 20_000_000,
                after_bytes: 12_000_000,
            }),
        );
        assert!(matches!(follow_up, SettingsEffect::LoadDataInfo { .. }));
        assert_eq!(page.data_operation(), DataOperation::Idle);
        assert!(matches!(
            page.compact_notice(),
            CompactNotice::Succeeded(wire::data::DataCompactResponse {
                before_bytes: 20_000_000,
                after_bytes: 12_000_000,
            })
        ));

        let SettingsEffect::Backup {
            generation: backup_gen,
        } = page.start_backup()
        else {
            panic!("start_backup emits Backup once idle");
        };
        assert_eq!(page.start_backup(), SettingsEffect::None);
        assert_eq!(
            page.apply_backup_finished(
                backup_gen,
                Err(LoadDataError::from(RequestCoreError::Timeout)),
            ),
            SettingsEffect::None
        );
        assert_eq!(page.data_operation(), DataOperation::Idle);
        assert!(page.backup_error().is_some());
    }

    #[test]
    fn backup_list_orders_newest_first_and_truncates_to_five_entries() {
        let entries: Vec<wire::data::BackupEntry> = [300, 100, 600, 400, 700, 200, 500]
            .into_iter()
            .map(|ts| wire::data::BackupEntry {
                file_name: format!("manual-{ts}.db"),
                bytes: 1024,
                created_utc_ms: ts,
                kind: wire::data::BackupKind::Manual,
            })
            .collect();

        let mut page = ready_page();
        let SettingsEffect::LoadDataInfo { generation } = page.load_data_info() else {
            panic!("load_data_info emits LoadDataInfo");
        };
        page.apply_data_info_loaded(
            generation,
            Ok(wire::data::DataInfoResponse {
                database_path: r"C:\Quartz\quartz.db".into(),
                database_bytes: 4096,
                logs_path: r"C:\Quartz\logs".into(),
                backups_path: r"C:\Quartz\backups".into(),
                backups: entries,
            }),
        );
        let DataInfoLoadState::Ready(info) = page.data_info() else {
            panic!("data info ready");
        };
        assert_eq!(info.backups.len(), MAX_VISIBLE_BACKUPS);
        let timestamps: Vec<i64> = info.backups.iter().map(|b| b.created_utc_ms).collect();
        assert_eq!(timestamps, vec![700, 600, 500, 400, 300]);
    }

    #[test]
    fn core_status_load_and_live_recording_sync_keep_about_state_current() {
        let mut page = ready_page();
        let SettingsEffect::LoadCoreStatus { generation } = page.load_core_status() else {
            panic!("load_core_status emits LoadCoreStatus");
        };
        page.apply_core_status_loaded(
            generation,
            Ok(wire::status::CoreStatusResponse {
                recording: true,
                stop_reason: None,
                database: wire::status::DatabaseState::Ok,
                browser_streams: Vec::new(),
                instance_id: wire::InstanceId("inst".into()),
                core_version: wire::CoreVersion("0.2.0".into()),
            }),
        );
        page.sync_recording_state(false, Some(wire::status::StopReason::Paused));
        let CoreStatusLoadState::Ready(status) = page.core_status() else {
            panic!("core status ready");
        };
        assert!(!status.recording);
        assert_eq!(status.stop_reason, Some(wire::status::StopReason::Paused));
        assert_eq!(status.core_version.0, "0.2.0");

        let today = date(2026, 11, 27);
        page.set_delete_start(date(2026, 11, 25), today);
        page.set_delete_end(date(2026, 11, 26), today);
        page.request_delete_range(today);
        assert!(matches!(
            page.delete_confirm(),
            DeleteRangeConfirm::Pending(_)
        ));
        page.on_logical_date_changed(date(2026, 11, 26));
        assert_eq!(page.delete_confirm(), DeleteRangeConfirm::None);
    }

    #[test]
    fn browser_host_presentation_maps_status_for_every_state() {
        assert_eq!(
            browser_host_presentation(wire::browser_hosts::BrowserHostEntry {
                browser: wire::browser::BrowserKind::Chrome,
                registration: wire::browser_hosts::BrowserHostRegistration::Registered,
                connected: wire::browser_hosts::BrowserHostConnection::Connected,
            }),
            BrowserHostPresentation {
                browser: wire::browser::BrowserKind::Chrome,
                status: BrowserHostDisplayStatus::Connected,
            }
        );
        assert_eq!(
            browser_host_presentation(wire::browser_hosts::BrowserHostEntry {
                browser: wire::browser::BrowserKind::Edge,
                registration: wire::browser_hosts::BrowserHostRegistration::Registered,
                connected: wire::browser_hosts::BrowserHostConnection::Disconnected,
            }),
            BrowserHostPresentation {
                browser: wire::browser::BrowserKind::Edge,
                status: BrowserHostDisplayStatus::NotConnected,
            }
        );
        assert_eq!(
            browser_host_presentation(wire::browser_hosts::BrowserHostEntry {
                browser: wire::browser::BrowserKind::Firefox,
                registration: wire::browser_hosts::BrowserHostRegistration::NeedsRepair,
                connected: wire::browser_hosts::BrowserHostConnection::Disconnected,
            }),
            BrowserHostPresentation {
                browser: wire::browser::BrowserKind::Firefox,
                status: BrowserHostDisplayStatus::NeedsRepair,
            }
        );
        assert_eq!(
            browser_host_presentation(wire::browser_hosts::BrowserHostEntry {
                browser: wire::browser::BrowserKind::Firefox,
                registration: wire::browser_hosts::BrowserHostRegistration::HostMissing,
                connected: wire::browser_hosts::BrowserHostConnection::Disconnected,
            }),
            BrowserHostPresentation {
                browser: wire::browser::BrowserKind::Firefox,
                status: BrowserHostDisplayStatus::HostMissing,
            }
        );
    }

    #[test]
    fn browser_hosts_load_handles_failure_stale_generation_and_live_stream_sync() {
        let mut page = ready_page();
        assert!(matches!(
            page.browser_hosts(),
            BrowserHostsLoadState::Loading
        ));

        let SettingsEffect::LoadBrowserHosts {
            generation: first_gen,
        } = page.load_browser_hosts()
        else {
            panic!("load_browser_hosts emits LoadBrowserHosts");
        };
        page.apply_browser_hosts_loaded(
            first_gen,
            Err(LoadDataError::from(RequestCoreError::Timeout)),
        );
        assert!(matches!(
            page.browser_hosts(),
            BrowserHostsLoadState::Failed(_)
        ));

        let SettingsEffect::LoadBrowserHosts {
            generation: second_gen,
        } = page.load_browser_hosts()
        else {
            panic!("retry load_browser_hosts emits LoadBrowserHosts");
        };
        // Stale reply from first_gen is ignored.
        page.apply_browser_hosts_loaded(
            first_gen,
            Ok(wire::browser_hosts::BrowserHostsStatusResponse { hosts: Vec::new() }),
        );
        assert!(matches!(
            page.browser_hosts(),
            BrowserHostsLoadState::Loading
        ));

        page.apply_browser_hosts_loaded(
            second_gen,
            Ok(wire::browser_hosts::BrowserHostsStatusResponse {
                hosts: vec![
                    wire::browser_hosts::BrowserHostEntry {
                        browser: wire::browser::BrowserKind::Chrome,
                        registration: wire::browser_hosts::BrowserHostRegistration::Registered,
                        connected: wire::browser_hosts::BrowserHostConnection::Connected,
                    },
                    wire::browser_hosts::BrowserHostEntry {
                        browser: wire::browser::BrowserKind::Edge,
                        registration: wire::browser_hosts::BrowserHostRegistration::Registered,
                        connected: wire::browser_hosts::BrowserHostConnection::Disconnected,
                    },
                    wire::browser_hosts::BrowserHostEntry {
                        browser: wire::browser::BrowserKind::Firefox,
                        registration: wire::browser_hosts::BrowserHostRegistration::NeedsRepair,
                        connected: wire::browser_hosts::BrowserHostConnection::Disconnected,
                    },
                ],
            }),
        );

        // Live browser stream updates flip Edge to Connected and Chrome to NotConnected,
        // while keeping Firefox in NeedsRepair.
        page.sync_browser_streams(&[wire::status::BrowserStream {
            browser_stream: wire::status::BrowserStreamId("edge-profile-1".into()),
            browser: wire::browser::BrowserKind::Edge,
        }]);
        let BrowserHostsLoadState::Ready(hosts) = page.browser_hosts() else {
            panic!("browser hosts ready");
        };
        assert_eq!(
            browser_host_presentation(*hosts.first().expect("chrome listed first")).status,
            BrowserHostDisplayStatus::NotConnected
        );
        assert_eq!(
            browser_host_presentation(*hosts.get(1).expect("edge listed second")).status,
            BrowserHostDisplayStatus::Connected
        );
        assert_eq!(
            browser_host_presentation(*hosts.get(2).expect("firefox listed third")).status,
            BrowserHostDisplayStatus::NeedsRepair
        );
    }
}
