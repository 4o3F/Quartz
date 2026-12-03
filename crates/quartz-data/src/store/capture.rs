//! Capture write conversion inside a caller-owned immediate transaction.

mod availability;
mod checkpoints;
mod errors;
mod gaps;
mod intervals;
mod recovery;
mod runs;
mod timed;
mod web;
mod windows;
pub use errors::{CaptureColumn, DecodeCaptureRowError, ExecuteCaptureBatchError};
#[cfg(any(windows, test, feature = "test-support"))]
pub use recovery::{CaptureStartup, RecoverCaptureError};
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
mod tests;

use super::{
    enums::DataSource,
    identifiers::{NamedTable, TableName},
    schema::capture_runs,
};
use diesel::SqliteConnection;
use errors::{RowContext, TimeColumns};
use quartz_domain::{
    capture::{CaptureWrite, RowId, RunId, SegmentId, TimeRange, UtcInstant, WindowId, WriteBatch},
    facts::QueryRange,
};
use std::collections::{BTreeMap, BTreeSet};

/// Windows session identity supplied by the platform shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsSessionId(u32);
impl WindowsSessionId {
    pub fn new(value: u32) -> Self {
        Self(value)
    }
}
/// A SQLite primary key, kept distinct from run-local capture identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct DbRowId(i64);
impl DbRowId {
    fn new(value: i64) -> Self {
        Self(value)
    }
    fn get(self) -> i64 {
        self.0
    }
    fn context(self) -> RowContext {
        RowContext::new(Some(self.0))
    }
    fn require_open(
        self,
        table: impl NamedTable,
        affected_rows: usize,
    ) -> Result<(), ExecuteCaptureBatchError> {
        if affected_rows == 1 {
            Ok(())
        } else {
            Err(ExecuteCaptureBatchError::MissingOpenRow {
                table: TableName::of(table),
                row_id: self.get(),
                affected_rows,
            })
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicalKey {
    Segment(SegmentId),
    Window(WindowId),
    Interval(RowId),
    WebInterval(RowId),
    Availability(RowId),
}
impl std::fmt::Display for LogicalKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Segment(id) => write!(formatter, "segment {}", id.get()),
            Self::Window(id) => write!(formatter, "window {}", id.get()),
            Self::Interval(id) => write!(formatter, "interval {}", id.get()),
            Self::WebInterval(id) => write!(formatter, "web interval {}", id.get()),
            Self::Availability(id) => write!(formatter, "availability {}", id.get()),
        }
    }
}
/// Installation and process metadata supplied when opening a capture run.
#[derive(Debug, Clone)]
pub struct RunMetadata {
    pub device_id: String,
    pub win_session_id: WindowsSessionId,
    pub app_version: String,
}
/// Caller-owned mappings with rollback copies of only the runs touched by a transaction.
#[derive(Debug, Clone, Default)]
pub struct CaptureKeys {
    runs: BTreeMap<RunId, RunKeys>,
    original_runs: Option<BTreeMap<RunId, Option<RunKeys>>>,
    monitor_evidence: bool,
}
impl CaptureKeys {
    pub fn enable_monitor_evidence(&mut self) {
        self.monitor_evidence = true;
    }
    pub fn disable_monitor_evidence(&mut self) {
        self.monitor_evidence = false;
        for run in self.runs.values_mut() {
            run.retired_availability.clear();
        }
    }
    pub fn committed_availability(&self, run: RunId, row: RowId) -> Option<i64> {
        if self.original_runs.is_some() {
            return None;
        }
        let run = self.runs.get(&run)?;
        run.availability
            .get(&row)
            .or_else(|| run.retired_availability.get(&row))
            .map(|id| id.get())
    }
}
#[derive(Debug, Clone, Default)]
struct RunKeys {
    segments: BTreeMap<SegmentId, DbRowId>,
    closed_segments: BTreeSet<SegmentId>,
    windows: BTreeMap<WindowId, DbRowId>,
    intervals: BTreeMap<RowId, DbRowId>,
    web_intervals: BTreeMap<RowId, DbRowId>,
    availability: BTreeMap<RowId, DbRowId>,
    retired_availability: BTreeMap<RowId, DbRowId>,
}

/// Borrowed transaction view. No mapping changes survive a failed transaction.
pub struct Capture<'connection> {
    connection: &'connection mut SqliteConnection,
    keys: &'connection mut CaptureKeys,
    metadata: &'connection RunMetadata,
    pub(super) effects: super::versions::TxEffects,
}
impl std::fmt::Debug for Capture<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Capture").finish_non_exhaustive()
    }
}
impl<'connection> Capture<'connection> {
    pub(crate) fn new(
        connection: &'connection mut SqliteConnection,
        keys: &'connection mut CaptureKeys,
        metadata: &'connection RunMetadata,
    ) -> Self {
        Self {
            connection,
            keys,
            metadata,
            effects: super::versions::TxEffects::default(),
        }
    }
    pub fn execute(&mut self, batch: &WriteBatch) -> Result<(), ExecuteCaptureBatchError> {
        self.execute_writes(batch.run, &batch.writes)
    }
    pub fn execute_writes(
        &mut self,
        run: RunId,
        writes: &[CaptureWrite],
    ) -> Result<(), ExecuteCaptureBatchError> {
        for write in writes {
            self.execute_write(run, write)?;
        }
        Ok(())
    }
    fn execute_write(
        &mut self,
        run: RunId,
        write: &CaptureWrite,
    ) -> Result<(), ExecuteCaptureBatchError> {
        match write {
            CaptureWrite::OpenRun { run, at } => self.open_run(*run, *at),
            CaptureWrite::CloseRun { run, at, reason } => self.close_run(*run, *at, *reason),
            CaptureWrite::OpenClockSegment { segment, at } => {
                self.open_clock_segment(run, *segment, *at)
            }
            CaptureWrite::CloseClockSegment {
                segment,
                at,
                reason,
            } => self.close_clock_segment(run, *segment, *at, *reason),
            CaptureWrite::ObserveWindow { instance, at } => self.observe_window(run, instance, *at),
            CaptureWrite::RetireWindow { instance, at } => self.retire_window(run, *instance, *at),
            CaptureWrite::OpenInterval(row) => self.open_interval(run, row),
            CaptureWrite::CloseInterval { id, at, reason } => {
                self.close_interval(run, *id, *at, *reason)
            }
            CaptureWrite::OpenWebInterval(row) => self.open_web_interval(run, row),
            CaptureWrite::CloseWebInterval { id, at, reason } => {
                self.close_web_interval(run, *id, *at, *reason)
            }
            CaptureWrite::OpenAvailability(row) => self.open_availability(run, row),
            CaptureWrite::CloseAvailability { id, at, reason } => {
                self.close_availability(run, *id, *at, *reason)
            }
            CaptureWrite::Checkpoint(point) => self.checkpoint(point),
            CaptureWrite::SettlePersistedRows { run, segment, at } => {
                self.settle_persisted(*run, *segment, *at)
            }
            CaptureWrite::SetDeadline { owner, at } => self.set_deadline(*owner, *at),
            CaptureWrite::SetTimedState(state) => self.set_timed_state(state),
            CaptureWrite::ClearTimedPolicy(kind) => self.clear_timed_policy(*kind),
            CaptureWrite::ClearDeadline { owner } => self.clear_deadline(*owner),
            CaptureWrite::RecordGap(gap) => self.record_gap(run, gap),
        }
    }
    fn bump_days(
        &mut self,
        source: DataSource,
        range: TimeRange,
    ) -> Result<(), ExecuteCaptureBatchError> {
        let invalid_time = |source| ExecuteCaptureBatchError::InvalidationTime { source };
        range
            .end
            .mono
            .duration_since(range.start.mono)
            .map_err(invalid_time)?;
        self.bump_utc_days(source, range.start.utc, range.end.utc)
    }
    fn bump_utc_days(
        &mut self,
        source: DataSource,
        start: UtcInstant,
        end: UtcInstant,
    ) -> Result<(), ExecuteCaptureBatchError> {
        let invalid_time = |source| ExecuteCaptureBatchError::InvalidationTime { source };
        let start_ms = i64::try_from(start).map_err(invalid_time)?;
        let end_ms = i64::try_from(end).map_err(invalid_time)?;
        end.duration_since(start).map_err(invalid_time)?;
        self.effects
            .bump_days(
                self.connection,
                source,
                QueryRange {
                    start: start_ms,
                    end: end_ms,
                },
            )
            .map_err(ExecuteCaptureBatchError::from)
    }
    fn run_keys(&mut self, run: RunId) -> &mut RunKeys {
        self.keys.record(run);
        self.keys.runs.entry(run).or_default()
    }
    fn segment(&mut self, run: RunId, key: SegmentId) -> Result<DbRowId, ExecuteCaptureBatchError> {
        self.run_keys(run)
            .segments
            .get(&key)
            .copied()
            .ok_or(ExecuteCaptureBatchError::MissingKey {
                run,
                key: LogicalKey::Segment(key),
            })
    }
    fn window(&mut self, run: RunId, key: WindowId) -> Result<DbRowId, ExecuteCaptureBatchError> {
        self.run_keys(run)
            .windows
            .get(&key)
            .copied()
            .ok_or(ExecuteCaptureBatchError::MissingKey {
                run,
                key: LogicalKey::Window(key),
            })
    }
    fn interval(&mut self, run: RunId, key: RowId) -> Result<DbRowId, ExecuteCaptureBatchError> {
        self.run_keys(run).intervals.get(&key).copied().ok_or(
            ExecuteCaptureBatchError::MissingKey {
                run,
                key: LogicalKey::Interval(key),
            },
        )
    }
    fn web_interval(
        &mut self,
        run: RunId,
        key: RowId,
    ) -> Result<DbRowId, ExecuteCaptureBatchError> {
        self.run_keys(run).web_intervals.get(&key).copied().ok_or(
            ExecuteCaptureBatchError::MissingKey {
                run,
                key: LogicalKey::WebInterval(key),
            },
        )
    }
    fn availability(
        &mut self,
        run: RunId,
        key: RowId,
    ) -> Result<DbRowId, ExecuteCaptureBatchError> {
        self.run_keys(run).availability.get(&key).copied().ok_or(
            ExecuteCaptureBatchError::MissingKey {
                run,
                key: LogicalKey::Availability(key),
            },
        )
    }
    fn run_id(run: RunId) -> Result<DbRowId, ExecuteCaptureBatchError> {
        CaptureColumn::new(capture_runs::id)
            .integer(run.get())
            .map(DbRowId::new)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn timestamp(
        utc: i64,
        mono: i64,
    ) -> Result<quartz_domain::capture::Timestamp, DecodeCaptureRowError> {
        RowContext::new(None).point(
            utc,
            mono,
            TimeColumns::new(
                super::schema::intervals::start_utc_ms,
                super::schema::intervals::start_mono_ms,
            ),
        )
    }
}

impl CaptureKeys {
    #[cfg(any(test, feature = "test-support"))]
    pub fn window_count(&self) -> usize {
        self.runs.values().map(|run| run.windows.len()).sum()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn segment_count(&self) -> usize {
        self.runs.values().map(|run| run.segments.len()).sum()
    }

    /// Retires committed closed mappings only after all buffered references have expired.
    pub fn retire_segments(&mut self, oldest: Option<SegmentId>) {
        for run in self.runs.values_mut() {
            run.closed_segments.retain(|segment| {
                if oldest.is_none_or(|oldest| *segment < oldest) {
                    run.segments.remove(segment);
                    false
                } else {
                    true
                }
            });
        }
    }
    pub(super) fn begin(&mut self) {
        self.original_runs = Some(BTreeMap::new());
    }
    fn record(&mut self, run: RunId) {
        if let Some(originals) = &mut self.original_runs {
            originals
                .entry(run)
                .or_insert_with(|| self.runs.get(&run).cloned());
        }
    }
    pub(super) fn finish(&mut self, outcome: KeyTransaction) {
        if let Some(originals) = self.original_runs.take()
            && outcome == KeyTransaction::Rollback
        {
            for (run, original) in originals {
                match original {
                    Some(keys) => {
                        self.runs.insert(run, keys);
                    }
                    None => {
                        self.runs.remove(&run);
                    }
                }
            }
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyTransaction {
    Commit,
    Rollback,
}
