//! Data inventory, maintenance operations and date-range deletion.

use quartz_schema as wire;

use super::{RequestState, SettingsEffect, SettingsGeneration};
use crate::request::LoadDataError;

/// Maximum number of recent backups listed in the Data group.
pub(crate) const MAX_VISIBLE_BACKUPS: usize = 5;
/// Maximum number of logical days accepted by a single `data.delete_range` request (03 section 6).
pub(crate) const MAX_DELETE_RANGE_DAYS: usize = wire::query::RANGE_MAX_DAYS;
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

#[derive(Debug)]
pub(super) struct DataSettings {
    data_info: RequestState<DataInfoLoadState>,
    maintenance: DataOpState,
    deletion: DeleteRangeDraft,
}

impl DataSettings {
    #[cfg(feature = "preview")]
    pub(super) fn truncate_backup_rows(&mut self, limit: usize) {
        if let DataInfoLoadState::Ready(data) = &mut self.data_info.state {
            data.backups.truncate(limit);
        }
    }

    pub(super) fn new() -> Self {
        Self {
            data_info: RequestState {
                state: DataInfoLoadState::Loading,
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
        }
    }

    /// Current load state of `data.info`.
    #[must_use]
    pub(super) const fn data_info(&self) -> &DataInfoLoadState {
        &self.data_info.state
    }

    /// Currently active long-running data maintenance operation.
    #[must_use]
    pub(super) const fn data_operation(&self) -> DataOperation {
        self.maintenance.operation
    }

    /// Inline error from the last failed manual backup request.
    #[must_use]
    pub(super) const fn backup_error(&self) -> Option<&LoadDataError> {
        self.maintenance.backup_error.as_ref()
    }

    /// Latest success or failure notice from database compaction.
    #[must_use]
    pub(super) const fn compact_notice(&self) -> &CompactNotice {
        &self.maintenance.compact_notice
    }

    /// Selected inclusive start date for deletion.
    #[must_use]
    pub(super) const fn delete_start(&self) -> Option<wire::topic::LocalDate> {
        self.deletion.start
    }

    /// Selected inclusive end date for deletion.
    #[must_use]
    pub(super) const fn delete_end(&self) -> Option<wire::topic::LocalDate> {
        self.deletion.end
    }

    /// Active inline confirmation block for date-range deletion.
    #[must_use]
    pub(super) const fn delete_confirm(&self) -> DeleteRangeConfirm {
        self.deletion.confirm
    }

    /// Latest success or failure notice from date-range deletion.
    #[must_use]
    pub(super) const fn delete_notice(&self) -> &DeleteNotice {
        &self.deletion.notice
    }

    /// Validates the currently picked start and end dates against `logical_today`.
    ///
    /// # Errors
    /// Returns [`ValidateDeleteRangeError`] when dates are incomplete, reversed, include today or
    /// the future, or exceed [`MAX_DELETE_RANGE_DAYS`].
    pub(super) fn delete_range_validation(
        &self,
        logical_today: wire::topic::LocalDate,
    ) -> Result<ValidatedDeleteRange, ValidateDeleteRangeError> {
        let (Some(start), Some(end)) = (self.deletion.start, self.deletion.end) else {
            return Err(ValidateDeleteRangeError::MissingDates);
        };
        build_delete_range_request(start, end, logical_today)
    }

    /// Requests fresh `data.info` metadata for the Data and About cards.
    #[must_use]
    pub(super) fn load_data_info(&mut self) -> SettingsEffect {
        self.data_info.generation = self.data_info.generation.next();
        if !matches!(self.data_info.state, DataInfoLoadState::Ready(_)) {
            self.data_info.state = DataInfoLoadState::Loading;
        }
        SettingsEffect::LoadDataInfo {
            generation: self.data_info.generation,
        }
    }

    /// Applies the reply from `data.info`, dropping stale generations.
    pub(super) fn apply_data_info_loaded(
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

    /// Revalidates open date-range confirmation if the logical day changes.
    pub(super) fn on_logical_date_changed(&mut self, logical_today: wire::topic::LocalDate) {
        if let DeleteRangeConfirm::Pending(range) = self.deletion.confirm
            && build_delete_range_request(range.start_inclusive, range.end_inclusive, logical_today)
                .is_err()
        {
            self.deletion.confirm = DeleteRangeConfirm::None;
        }
    }

    /// Triggers `data.backup` unless another data maintenance operation is already running.
    #[must_use]
    pub(super) fn start_backup(&mut self) -> SettingsEffect {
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
    pub(super) fn apply_backup_finished(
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
    pub(super) fn start_compact(&mut self) -> SettingsEffect {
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
    pub(super) fn apply_compact_finished(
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
    pub(super) fn set_delete_start(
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
    pub(super) fn set_delete_end(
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
    pub(super) fn request_delete_range(&mut self, logical_today: wire::topic::LocalDate) {
        if self.maintenance.operation.is_busy() {
            return;
        }
        if let Ok(validated) = self.delete_range_validation(logical_today) {
            self.deletion.notice = DeleteNotice::None;
            self.deletion.confirm = DeleteRangeConfirm::Pending(validated);
        }
    }

    /// Dismisses the inline date-range deletion confirmation block.
    pub(super) fn cancel_delete_range(&mut self) {
        self.deletion.confirm = DeleteRangeConfirm::None;
    }

    /// Confirms date-range deletion after inline confirmation and emits `data.delete_range`.
    #[must_use]
    pub(super) fn confirm_delete_range(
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
    pub(super) fn apply_delete_finished(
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
