//! Bounded typed snapshot reads for the query pipeline; Diesel stays in storage.

use super::{
    ReadOnlyStore, Store,
    enums::{self, IntegerCode},
    query_error::ReadQueryError,
    rows::{
        AvailabilityIntervalsRow, CaptureGapsRow, ClockSegmentsRow, QueryAnnotationRow,
        QueryApplicationRow, QueryForegroundRow,
    },
    schema::{
        annotations, applications, availability_intervals, capture_gaps, capture_runs,
        clock_segments, intervals, titles, window_instances,
    },
    versions::QuerySettings,
};
use quartz_domain::{
    capture::{GapReason, StopReason, limits::UTC_DAY_MS},
    facts::{
        ApplicationId, ApplicationRef, Availability, CaptureLevel, ClockSegment, ClockSegmentId,
        FactId, FactSpan, Foreground, ForegroundKind, QueryRange,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

mod facts;
mod input;
mod saved_annotations;
mod web;
pub use input::{InputRow, QueryAnnotation, WebInterval};
pub(crate) use saved_annotations::AnnotationScan;
use web::WebScanCursor;

/// Bounds each SQLite fact scan before the database loop services pending writes.
pub(crate) const READ_BATCH_ROWS: usize = 1024;
/// Reuses ordinary daily dictionaries without retaining an oversized day allocation.
const RETAINED_TEXT_ENTRIES: usize = 2048;
/// Reuses application metadata across days until this count is exceeded.
const MAX_RETAINED_APPLICATIONS: usize = 128;
use diesel::{
    BoolExpressionMethods, ExpressionMethods, NullableExpressionMethods, QueryDsl, RunQueryDsl,
    SelectableHelper,
    connection::{AnsiTransactionManager, TransactionManager},
};
impl ReadOnlyStore {
    pub(super) fn connect_query(path: &std::path::Path) -> Result<Self, super::OpenStoreError> {
        use diesel::connection::SimpleConnection as _;
        let mut reader = Self::connect(path)?;
        reader
            .connection
            .batch_execute("PRAGMA cache_size = -8192;")
            .map_err(|source| super::OpenStoreError::Configure { source })?;
        Ok(reader)
    }
    pub fn snapshot(self) -> ReadSnapshot {
        ReadSnapshot {
            reader: Some(self),
            transaction: SnapshotTransaction::Pending,
            cursor: ScanCursor::initial(),
            web_cursor: WebScanCursor::initial(),
            applications: BTreeMap::new(),
            titles: TextDictionary::default(),
            window_classes: TextDictionary::default(),
            domains: TextDictionary::default(),
            clocks: BTreeSet::new(),
        }
    }
}
impl Store {
    pub fn take_query_reader(&mut self) -> Option<ReadOnlyStore> {
        self.reader.take()
    }
    pub fn return_query_reader(&mut self, reader: ReadOnlyStore) {
        self.reader = Some(reader);
    }
    pub(crate) fn reopen_query_reader(&mut self) -> Result<(), ReadQueryError> {
        self.reader = Some(
            ReadOnlyStore::connect_query(&self.path)
                .map_err(|source| ReadQueryError::Reopen { source })?,
        );
        Ok(())
    }
}
/// Owns the read transaction across DB-loop turns, rolling it back on every exit path.
pub struct ReadSnapshot {
    reader: Option<ReadOnlyStore>,
    transaction: SnapshotTransaction,
    cursor: ScanCursor,
    web_cursor: WebScanCursor,
    applications: BTreeMap<ApplicationId, Arc<ApplicationRef>>,
    clocks: BTreeSet<ClockSegmentId>,
    titles: TextDictionary,
    window_classes: TextDictionary,
    domains: TextDictionary,
}
impl std::fmt::Debug for ReadSnapshot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReadSnapshot")
            .field("cursor", &self.cursor)
            .finish_non_exhaustive()
    }
}
impl Drop for ReadSnapshot {
    fn drop(&mut self) {
        if self.transaction == SnapshotTransaction::Started
            && let Some(reader) = &mut self.reader
            && let Err(error) = AnsiTransactionManager::rollback_transaction(&mut reader.connection)
        {
            tracing::error!(%error, "could not roll back query snapshot");
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SnapshotTransaction {
    Pending,
    Started,
}
#[derive(Debug, Clone, Copy)]
pub(super) struct StartCursor<Id> {
    start_utc_ms: i64,
    id: Id,
}
impl<Id> StartCursor<Id> {
    fn initial(id: Id) -> Self {
        Self {
            start_utc_ms: i64::MIN,
            id,
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub(super) struct StoredRunId(i64);
#[derive(Debug, Clone, Copy)]
pub(super) struct AvailabilityCursor {
    run: StoredRunId,
    reason: Option<enums::AvailabilityReason>,
}
#[derive(Debug, Clone, Copy)]
pub(super) enum ScanCursor {
    Runs(StartCursor<FactId>),
    TimedPolicies,
    Clock(StartCursor<ClockSegmentId>),
    ForegroundClosed(StartCursor<FactId>),
    ForegroundOpen(StoredRunId),
    AvailabilityClosed(StartCursor<FactId>),
    AvailabilityOpen(AvailabilityCursor),
    Gaps(StartCursor<FactId>),
    Annotations(StartCursor<FactId>),
    Done,
}
impl ScanCursor {
    pub(super) fn initial() -> Self {
        Self::Runs(StartCursor::initial(FactId::from(i64::MIN)))
    }

    fn next(self) -> Self {
        match self {
            Self::Runs(_) => Self::Clock(StartCursor::initial(ClockSegmentId(i64::MIN))),
            Self::TimedPolicies => Self::Done,
            Self::Clock(_) => {
                Self::ForegroundClosed(StartCursor::initial(FactId::from(i64::from(i32::MIN))))
            }
            Self::ForegroundClosed(_) => Self::ForegroundOpen(StoredRunId(i64::from(i32::MIN))),
            Self::ForegroundOpen(_) => {
                Self::AvailabilityClosed(StartCursor::initial(FactId::from(i64::from(i32::MIN))))
            }
            Self::AvailabilityClosed(_) => Self::AvailabilityOpen(AvailabilityCursor {
                run: StoredRunId(i64::MIN),
                reason: None,
            }),
            Self::AvailabilityOpen(_) => {
                Self::Gaps(StartCursor::initial(FactId::from(i64::from(i32::MIN))))
            }
            Self::Gaps(_) => Self::Annotations(StartCursor::initial(FactId::from(i64::MIN))),
            Self::Annotations(_) => Self::TimedPolicies,
            Self::Done => Self::Done,
        }
    }
}
/// Text dictionaries share values within a logical day, including missing rows.
#[derive(Default)]
struct TextDictionary(HashMap<i64, Option<Arc<str>>>);
impl TextDictionary {
    fn load(
        &mut self,
        ids: impl Iterator<Item = i64>,
        connection: &mut diesel::SqliteConnection,
        mut read: impl FnMut(
            &mut diesel::SqliteConnection,
            &[i64],
        ) -> diesel::QueryResult<Vec<(Option<i64>, Option<String>)>>,
    ) -> diesel::QueryResult<()> {
        let missing: BTreeSet<_> = ids.filter(|id| !self.0.contains_key(id)).collect();
        let missing: Vec<_> = missing.into_iter().collect();
        for chunk in missing.chunks(READ_BATCH_ROWS) {
            let rows = read(connection, chunk)?;
            for &id in chunk {
                self.0.insert(id, None);
            }
            for (id, text) in rows {
                if let Some(id) = id {
                    self.0.insert(id, text.map(Arc::from));
                }
            }
        }
        Ok(())
    }
    fn get(&self, id: Option<i64>) -> Option<Arc<str>> {
        self.0.get(&id?).cloned().flatten()
    }
}

/// Eight predicates share one prepared statement; padding repeats an existing ID.
const APPLICATION_LOOKUP_ARITY: usize = 8;

struct ApplicationLookup {
    ids: [ApplicationId; APPLICATION_LOOKUP_ARITY],
}
impl ApplicationLookup {
    fn new(ids: &[ApplicationId]) -> Self {
        let first = *ids.first().expect("application lookup chunks are nonempty");
        let mut bound = [first; APPLICATION_LOOKUP_ARITY];
        bound[..ids.len()].copy_from_slice(ids);
        Self { ids: bound }
    }
    fn load(
        &self,
        connection: &mut diesel::SqliteConnection,
    ) -> diesel::QueryResult<Vec<QueryApplicationRow>> {
        applications::table
            .filter(
                applications::id
                    .eq(self.ids[0].0)
                    .or(applications::id.eq(self.ids[1].0))
                    .or(applications::id.eq(self.ids[2].0))
                    .or(applications::id.eq(self.ids[3].0))
                    .or(applications::id.eq(self.ids[4].0))
                    .or(applications::id.eq(self.ids[5].0))
                    .or(applications::id.eq(self.ids[6].0))
                    .or(applications::id.eq(self.ids[7].0)),
            )
            .select(QueryApplicationRow::as_select())
            .load(connection)
    }
}

/// Clock lookups use the same padded width across all snapshot batches.
const CLOCK_LOOKUP_ARITY: usize = 8;

struct ClockLookup {
    ids: [ClockSegmentId; CLOCK_LOOKUP_ARITY],
}
impl ClockLookup {
    fn new(ids: &[ClockSegmentId]) -> Self {
        let first = *ids.first().expect("clock lookup chunks are nonempty");
        let mut bound = [first; CLOCK_LOOKUP_ARITY];
        bound[..ids.len()].copy_from_slice(ids);
        Self { ids: bound }
    }
    fn load(
        &self,
        connection: &mut diesel::SqliteConnection,
    ) -> diesel::QueryResult<Vec<ClockSegmentsRow>> {
        clock_segments::table
            .filter(
                clock_segments::id
                    .eq(self.ids[0].0)
                    .or(clock_segments::id.eq(self.ids[1].0))
                    .or(clock_segments::id.eq(self.ids[2].0))
                    .or(clock_segments::id.eq(self.ids[3].0))
                    .or(clock_segments::id.eq(self.ids[4].0))
                    .or(clock_segments::id.eq(self.ids[5].0))
                    .or(clock_segments::id.eq(self.ids[6].0))
                    .or(clock_segments::id.eq(self.ids[7].0)),
            )
            .select(ClockSegmentsRow::as_select())
            .load(connection)
    }
}

impl ReadSnapshot {
    fn read_applications(&mut self, rows: &[QueryForegroundRow]) -> Result<(), ReadQueryError> {
        let missing: BTreeSet<ApplicationId> = rows
            .iter()
            .filter_map(|row| row.app_id.map(ApplicationId))
            .filter(|id| !self.applications.contains_key(id))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let missing: Vec<_> = missing.into_iter().collect();
        for chunk in missing.chunks(APPLICATION_LOOKUP_ARITY) {
            let rows = ApplicationLookup::new(chunk).load(self.connection())?;
            for row in rows {
                let id = ApplicationId(row.id.ok_or(ReadQueryError::InvalidFacts)?);
                self.applications.insert(
                    id,
                    Arc::new(ApplicationRef {
                        id,
                        identity_key: row.identity_key,
                        exe_name: row.exe_name,
                        display_name: row.display_name,
                        aumid: row.aumid,
                    }),
                );
            }
        }
        Ok(())
    }
    pub(crate) fn connection(&mut self) -> &mut diesel::SqliteConnection {
        &mut self
            .reader
            .as_mut()
            .expect("live snapshot reader")
            .connection
    }
    pub(crate) fn first_day_of_week(
        &mut self,
    ) -> Result<quartz_protocol::settings::FirstDayOfWeekSetting, ReadQueryError> {
        Ok(super::settings::Settings::new(self.connection()).first_day_of_week()?)
    }
    pub(crate) fn settings(&mut self) -> Result<QuerySettings, ReadQueryError> {
        self.reader
            .as_mut()
            .expect("live snapshot reader")
            .query_settings()
    }
    pub fn begin(&mut self) -> Result<(), ReadQueryError> {
        AnsiTransactionManager::begin_transaction(self.connection())?;
        self.transaction = SnapshotTransaction::Started;
        // This SELECT pins the WAL snapshot before settings, versions, or facts are read.
        let _ = capture_runs::table
            .select(capture_runs::id)
            .limit(1)
            .load::<Option<i64>>(self.connection())?;
        Ok(())
    }
    pub fn finish(mut self) -> Result<ReadOnlyStore, ReadQueryError> {
        if self.transaction == SnapshotTransaction::Started {
            self.transaction = SnapshotTransaction::Pending;
            AnsiTransactionManager::rollback_transaction(self.connection())?;
        }
        Ok(self
            .reader
            .take()
            .expect("finished snapshot returns reader"))
    }
    /// Restarts the bounded scans within the same snapshot for the next logical day.
    pub(crate) fn restart_scan(&mut self) {
        self.cursor = ScanCursor::initial();
        self.web_cursor = WebScanCursor::initial();
        self.clocks.clear();
        if self.applications.len() > MAX_RETAINED_APPLICATIONS {
            self.applications.clear();
        }
        self.titles.0.clear();
        self.window_classes.0.clear();
        self.domains.0.clear();
        self.titles.0.shrink_to(RETAINED_TEXT_ENTRIES);
        self.window_classes.0.shrink_to(RETAINED_TEXT_ENTRIES);
        self.domains.0.shrink_to(RETAINED_TEXT_ENTRIES);
    }
    /// Every SQL fact scan returns at most READ_BATCH_ROWS rows before yielding to writes.
    pub fn read_batch(
        &mut self,
        range: QueryRange,
    ) -> Result<Option<Vec<InputRow>>, ReadQueryError> {
        let connection = &mut self
            .reader
            .as_mut()
            .expect("live snapshot reader")
            .connection;
        let result = match self.cursor {
            ScanCursor::Runs(_) | ScanCursor::TimedPolicies => Vec::new(),
            ScanCursor::Clock(cursor) => {
                Self::decode_clock(self.cursor.load_clock(connection, range, cursor)?)?
            }
            ScanCursor::ForegroundClosed(cursor) => {
                let rows = self
                    .cursor
                    .load_foreground_closed(connection, range, cursor)?;
                self.decode_foreground(rows)?
            }
            ScanCursor::ForegroundOpen(cursor) => {
                let rows = self
                    .cursor
                    .load_foreground_open(connection, range, cursor)?;
                self.decode_foreground(rows)?
            }
            ScanCursor::AvailabilityClosed(cursor) => {
                let rows = self
                    .cursor
                    .load_availability_closed(connection, range, cursor)?;
                self.decode_availability(rows)?
            }
            ScanCursor::AvailabilityOpen(cursor) => {
                let rows = self
                    .cursor
                    .load_availability_open(connection, range, cursor)?;
                self.decode_availability(rows)?
            }
            ScanCursor::Gaps(cursor) => {
                Self::decode_gaps(self.cursor.load_gaps(connection, range, cursor)?)?
            }
            ScanCursor::Annotations(cursor) => self.read_annotations(range, cursor)?,
            ScanCursor::Done => return Ok(None),
        };
        if result.len() < READ_BATCH_ROWS {
            self.cursor = self.cursor.next();
        }
        self.load_owning_clocks(result).map(Some)
    }
    /// Facts can extend beyond their clock's monotonic coverage during suspension.
    fn load_owning_clocks(&mut self, rows: Vec<InputRow>) -> Result<Vec<InputRow>, ReadQueryError> {
        for row in &rows {
            if let InputRow::Clock(clock) = row {
                self.clocks.insert(clock.id);
            }
        }
        let missing: BTreeSet<_> = rows
            .iter()
            .filter_map(InputRow::span)
            .map(|span| span.segment)
            .filter(|id| !self.clocks.contains(id))
            .collect();
        if missing.is_empty() {
            return Ok(rows);
        }
        let missing: Vec<_> = missing.into_iter().collect();
        let mut stored = Vec::with_capacity(missing.len());
        for chunk in missing.chunks(CLOCK_LOOKUP_ARITY) {
            stored.extend(ClockLookup::new(chunk).load(self.connection())?);
        }
        if stored.len() != missing.len() {
            return Err(ReadQueryError::InvalidFacts);
        }
        let mut result = Self::decode_clock(stored)?;
        self.clocks.extend(missing);
        result.extend(rows);
        Ok(result)
    }
    pub(crate) fn read_fact_batch(
        &mut self,
        range: QueryRange,
    ) -> Result<Option<Vec<super::facts::Fact>>, ReadQueryError> {
        Ok(self.cursor.read_facts(
            &mut self
                .reader
                .as_mut()
                .expect("live snapshot reader")
                .connection,
            range,
        )?)
    }
    fn read_annotations(
        &mut self,
        range: QueryRange,
        cursor: StartCursor<FactId>,
    ) -> Result<Vec<InputRow>, ReadQueryError> {
        let rows = annotations::table
            .filter(annotations::start_utc_ms.lt(range.end))
            .filter(annotations::end_utc_ms.gt(range.start))
            .filter(
                annotations::start_utc_ms
                    .gt(cursor.start_utc_ms)
                    .or(annotations::start_utc_ms
                        .eq(cursor.start_utc_ms)
                        .and(annotations::id.gt(cursor.id.get()))),
            )
            .order(annotations::start_utc_ms)
            .then_order_by(annotations::id)
            .limit(i64::try_from(READ_BATCH_ROWS).expect("batch limit fits i64"))
            .select(QueryAnnotationRow::as_select())
            .load::<QueryAnnotationRow>(self.connection())?;
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            if row.end_utc_ms <= row.start_utc_ms
                || (row.kind == enums::AnnotationKind::CategoryOverride
                    && row.category_id.is_none())
            {
                return Err(ReadQueryError::InvalidFacts);
            }
            self.cursor = ScanCursor::Annotations(StartCursor {
                start_utc_ms: row.start_utc_ms,
                id: FactId::from(row.id.ok_or(ReadQueryError::InvalidFacts)?),
            });
            result.push(InputRow::Annotation(QueryAnnotation {
                id: quartz_protocol::annotations::AnnotationId(
                    row.uuid.parse().map_err(|_| ReadQueryError::InvalidFacts)?,
                ),
                kind: row.kind.into(),
                range: QueryRange {
                    start: row.start_utc_ms,
                    end: row.end_utc_ms,
                },
                category: row.category_id.map(quartz_domain::categories::CategoryId),
            }));
        }
        Ok(result)
    }
    fn decode_clock(rows: Vec<ClockSegmentsRow>) -> Result<Vec<InputRow>, ReadQueryError> {
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let end_utc_ms = Self::endpoint(row.end_utc_ms, row.confirmed_utc_ms)?;
            let end_mono_ms = Self::endpoint(row.end_mono_ms, row.confirmed_mono_ms)?;
            let id = row.id.ok_or(ReadQueryError::InvalidFacts)?;
            result.push(InputRow::Clock(ClockSegment {
                id: ClockSegmentId(id),
                start_utc_ms: row.start_utc_ms,
                end_utc_ms,
                start_mono_ms: row.start_mono_ms,
                end_mono_ms,
            }));
        }

        Ok(result)
    }

    fn decode_foreground(
        &mut self,
        rows: Vec<QueryForegroundRow>,
    ) -> Result<Vec<InputRow>, ReadQueryError> {
        self.read_applications(&rows)?;
        let connection = &mut self
            .reader
            .as_mut()
            .expect("live snapshot reader")
            .connection;
        self.titles.load(
            rows.iter().filter_map(|row| row.title_id),
            connection,
            |connection, ids| {
                titles::table
                    .filter(titles::id.eq_any(ids))
                    .select((titles::id, titles::text.nullable()))
                    .load(connection)
            },
        )?;
        self.window_classes.load(
            rows.iter().filter_map(|row| row.window_instance_id),
            connection,
            |connection, ids| {
                window_instances::table
                    .filter(window_instances::id.eq_any(ids))
                    .select((window_instances::id, window_instances::window_class))
                    .load(connection)
            },
        )?;
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let id = row.id.ok_or(ReadQueryError::InvalidFacts)?;
            let level: CaptureLevel = row.capture_level.into();
            let app_id = row.app_id;
            let app = app_id.and_then(|id| self.applications.get(&ApplicationId(id)).cloned());
            let foreground = Foreground::new(
                FactSpan {
                    id: FactId::from(id),
                    segment: ClockSegmentId(row.clock_segment_id),
                    start_utc_ms: row.start_utc_ms,
                    end_utc_ms: Self::endpoint(row.end_utc_ms, row.confirmed_utc_ms)?,
                    start_mono_ms: row.start_mono_ms,
                    end_mono_ms: Self::endpoint(row.end_mono_ms, row.confirmed_mono_ms)?,
                },
                match row.kind {
                    enums::IntervalKind::Window => ForegroundKind::Window,
                    enums::IntervalKind::NoForeground => ForegroundKind::NoForeground,
                },
                level,
                quartz_domain::facts::ForegroundContent {
                    window_instance: row
                        .window_instance_id
                        .map(quartz_domain::facts::WindowInstanceId),
                    window_class: self.window_classes.get(row.window_instance_id),
                    app,
                    title: self.titles.get(row.title_id),
                    title_id: row.title_id.map(quartz_domain::facts::TitleId),
                },
            );
            if app_id.is_some()
                && foreground.visible_app().is_none()
                && foreground.capture_level() != CaptureLevel::Excluded
            {
                return Err(ReadQueryError::InvalidFacts);
            }
            result.push(InputRow::Foreground(foreground));
        }

        Ok(result)
    }

    fn decode_availability(
        &mut self,
        rows: Vec<AvailabilityIntervalsRow>,
    ) -> Result<Vec<InputRow>, ReadQueryError> {
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let id = row.id.ok_or(ReadQueryError::InvalidFacts)?;
            let state = match row.reason {
                enums::AvailabilityReason::Idle => Availability::Idle,
                enums::AvailabilityReason::Locked => Availability::Stopped(StopReason::Locked),
                enums::AvailabilityReason::Disconnected => {
                    Availability::Stopped(StopReason::Disconnected)
                }
                enums::AvailabilityReason::Suspended => {
                    Availability::Stopped(StopReason::Suspended)
                }
                enums::AvailabilityReason::Paused => Availability::Stopped(StopReason::Paused),
            };
            result.push(InputRow::Availability {
                span: FactSpan {
                    id: FactId::from(id),
                    segment: ClockSegmentId(row.clock_segment_id),
                    start_utc_ms: row.start_utc_ms,
                    end_utc_ms: Self::endpoint(row.end_utc_ms, row.confirmed_utc_ms)?,
                    start_mono_ms: row.start_mono_ms,
                    end_mono_ms: Self::endpoint(row.end_mono_ms, row.confirmed_mono_ms)?,
                },
                state,
            });
        }

        Ok(result)
    }

    fn decode_gaps(rows: Vec<CaptureGapsRow>) -> Result<Vec<InputRow>, ReadQueryError> {
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let id = row.id.ok_or(ReadQueryError::InvalidFacts)?;
            result.push(InputRow::Gap {
                span: FactSpan {
                    id: FactId::from(id),
                    segment: ClockSegmentId(row.clock_segment_id),
                    start_utc_ms: row.start_utc_ms,
                    end_utc_ms: row.end_utc_ms,
                    start_mono_ms: row.start_mono_ms,
                    end_mono_ms: row.end_mono_ms,
                },
                reason: match row.reason {
                    enums::GapReason::EventOverload => GapReason::EventOverload,
                    enums::GapReason::WriteQueueOverload => GapReason::WriteQueueOverload,
                    enums::GapReason::DatabaseError => GapReason::DatabaseError,
                },
            });
        }

        Ok(result)
    }

    fn endpoint(end: Option<i64>, confirmed: Option<i64>) -> Result<i64, ReadQueryError> {
        match (end, confirmed) {
            (Some(end), None) => Ok(end),
            (None, Some(confirmed)) => Ok(confirmed),
            _ => Err(ReadQueryError::InvalidFacts),
        }
    }
}

impl ScanCursor {
    fn load_clock(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: StartCursor<ClockSegmentId>,
    ) -> Result<Vec<ClockSegmentsRow>, super::facts::ReadFactsError> {
        let limit = i64::try_from(READ_BATCH_ROWS).expect("batch limit fits i64");
        let after_start = cursor.start_utc_ms;
        let after_id = cursor.id.0;

        let rows = clock_segments::table
            .filter(clock_segments::start_utc_ms.lt(range.end))
            .filter(
                clock_segments::end_utc_ms
                    .gt(range.start)
                    .or(clock_segments::confirmed_utc_ms.gt(range.start)),
            )
            .filter(
                clock_segments::start_utc_ms
                    .gt(after_start)
                    .or(clock_segments::start_utc_ms
                        .eq(after_start)
                        .and(clock_segments::id.gt(after_id))),
            )
            .order((clock_segments::start_utc_ms, clock_segments::id))
            .limit(limit)
            .select(ClockSegmentsRow::as_select())
            .load::<ClockSegmentsRow>(connection)?;
        if let Some(row) = rows.last() {
            *self = Self::Clock(StartCursor {
                start_utc_ms: row.start_utc_ms,
                id: ClockSegmentId(row.id.ok_or(super::facts::ReadFactsError::MissingId {
                    kind: super::facts::FactKind::ClockSegment,
                })?),
            });
        }
        Ok(rows)
    }
    fn load_foreground_closed(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: StartCursor<FactId>,
    ) -> Result<Vec<QueryForegroundRow>, super::facts::ReadFactsError> {
        let limit = i64::try_from(READ_BATCH_ROWS).expect("batch limit fits i64");
        let after_start = cursor.start_utc_ms;
        let after_id = cursor.id.get();

        let rows = intervals::table
            .filter(
                intervals::start_utc_ms.ge(range.start.saturating_sub(UTC_DAY_MS).max(after_start)),
            )
            .filter(intervals::end_utc_ms.gt(range.start))
            .filter(
                intervals::start_utc_ms
                    .gt(after_start)
                    .or(intervals::start_utc_ms
                        .eq(after_start)
                        .and(intervals::id.gt(after_id))),
            )
            .order((intervals::start_utc_ms, intervals::id))
            .filter(intervals::start_utc_ms.lt(range.end))
            .limit(limit)
            .select(QueryForegroundRow::as_select())
            .load::<QueryForegroundRow>(connection)?;
        if let Some(row) = rows.last() {
            *self = ScanCursor::ForegroundClosed(StartCursor {
                start_utc_ms: row.start_utc_ms,
                id: FactId::from(row.id.ok_or(super::facts::ReadFactsError::MissingId {
                    kind: super::facts::FactKind::Foreground,
                })?),
            });
        }
        Ok(rows)
    }
    fn load_foreground_open(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: StoredRunId,
    ) -> Result<Vec<QueryForegroundRow>, super::facts::ReadFactsError> {
        let limit = i64::try_from(READ_BATCH_ROWS).expect("batch limit fits i64");
        let after_id = cursor.0;

        let rows = intervals::table
            .filter(intervals::end_utc_ms.is_null())
            .filter(intervals::confirmed_utc_ms.gt(range.start))
            .filter(intervals::run_id.gt(after_id))
            .order(intervals::run_id)
            .filter(intervals::start_utc_ms.lt(range.end))
            .limit(limit)
            .select(QueryForegroundRow::as_select())
            .load::<QueryForegroundRow>(connection)?;
        if let Some(row) = rows.last() {
            *self = ScanCursor::ForegroundOpen(StoredRunId(row.run_id));
        }
        Ok(rows)
    }
    fn load_availability_closed(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: StartCursor<FactId>,
    ) -> Result<Vec<AvailabilityIntervalsRow>, super::facts::ReadFactsError> {
        let limit = i64::try_from(READ_BATCH_ROWS).expect("batch limit fits i64");
        let after_start = cursor.start_utc_ms;
        let after_id = cursor.id.get();

        let rows = availability_intervals::table
            .filter(
                availability_intervals::start_utc_ms
                    .ge(range.start.saturating_sub(UTC_DAY_MS).max(after_start)),
            )
            .filter(availability_intervals::end_utc_ms.gt(range.start))
            .filter(
                availability_intervals::start_utc_ms.gt(after_start).or(
                    availability_intervals::start_utc_ms
                        .eq(after_start)
                        .and(availability_intervals::id.gt(after_id)),
                ),
            )
            .order((
                availability_intervals::start_utc_ms,
                availability_intervals::id,
            ))
            .filter(availability_intervals::start_utc_ms.lt(range.end))
            .limit(limit)
            .select(AvailabilityIntervalsRow::as_select())
            .load::<AvailabilityIntervalsRow>(connection)?;
        if let Some(row) = rows.last() {
            *self = ScanCursor::AvailabilityClosed(StartCursor {
                start_utc_ms: row.start_utc_ms,
                id: FactId::from(row.id.ok_or(super::facts::ReadFactsError::MissingId {
                    kind: super::facts::FactKind::Availability,
                })?),
            });
        }
        Ok(rows)
    }
    fn load_availability_open(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: AvailabilityCursor,
    ) -> Result<Vec<AvailabilityIntervalsRow>, super::facts::ReadFactsError> {
        let limit = i64::try_from(READ_BATCH_ROWS).expect("batch limit fits i64");
        let after_start = cursor.run.0;
        let after_id = cursor.reason.map_or(i32::MIN, IntegerCode::code);

        let rows = availability_intervals::table
            .filter(availability_intervals::end_utc_ms.is_null())
            .filter(availability_intervals::confirmed_utc_ms.gt(range.start))
            .filter(
                availability_intervals::run_id
                    .gt(after_start)
                    .or(availability_intervals::run_id
                        .eq(after_start)
                        .and(availability_intervals::reason.gt(after_id))),
            )
            .order((
                availability_intervals::run_id,
                availability_intervals::reason,
            ))
            .filter(availability_intervals::start_utc_ms.lt(range.end))
            .limit(limit)
            .select(AvailabilityIntervalsRow::as_select())
            .load::<AvailabilityIntervalsRow>(connection)?;
        if let Some(row) = rows.last() {
            *self = ScanCursor::AvailabilityOpen(AvailabilityCursor {
                run: StoredRunId(row.run_id),
                reason: Some(row.reason),
            });
        }
        Ok(rows)
    }
    fn load_gaps(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: StartCursor<FactId>,
    ) -> Result<Vec<CaptureGapsRow>, super::facts::ReadFactsError> {
        let limit = i64::try_from(READ_BATCH_ROWS).expect("batch limit fits i64");
        let after_start = cursor.start_utc_ms;
        let after_id = cursor.id.get();

        let rows = capture_gaps::table
            .filter(capture_gaps::start_utc_ms.lt(range.end))
            .filter(capture_gaps::end_utc_ms.gt(range.start))
            .filter(
                capture_gaps::start_utc_ms
                    .gt(after_start)
                    .or(capture_gaps::start_utc_ms
                        .eq(after_start)
                        .and(capture_gaps::id.gt(after_id))),
            )
            .order((capture_gaps::start_utc_ms, capture_gaps::id))
            .limit(limit)
            .select(CaptureGapsRow::as_select())
            .load::<CaptureGapsRow>(connection)?;
        if let Some(row) = rows.last() {
            *self = Self::Gaps(StartCursor {
                start_utc_ms: row.start_utc_ms,
                id: FactId::from(row.id.ok_or(super::facts::ReadFactsError::MissingId {
                    kind: super::facts::FactKind::CaptureGap,
                })?),
            });
        }
        Ok(rows)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
mod tests;

/// Executable and optional package identity used by the icon worker.
#[derive(Debug, diesel::Queryable)]
pub struct IconSource {
    pub exe_path: Option<String>,
    pub aumid: Option<String>,
}
impl ReadOnlyStore {
    /// Keeps the icon worker's resident SQLite page cache below the query-reader budget.
    pub fn open_icons(path: &std::path::Path) -> Result<Self, super::OpenStoreError> {
        use diesel::connection::SimpleConnection as _;
        let mut store = Self::open_facts(path)?;
        store
            .connection
            .batch_execute("PRAGMA cache_size = -128; PRAGMA shrink_memory;")
            .map_err(|source| super::OpenStoreError::Configure { source })?;
        Ok(store)
    }
    pub fn icon_source(&mut self, id: i64) -> Result<Option<IconSource>, diesel::result::Error> {
        use diesel::{OptionalExtension as _, RunQueryDsl as _};
        applications::table
            .filter(applications::id.eq(id))
            .select((applications::exe_path, applications::aumid))
            .first(&mut self.connection)
            .optional()
    }
}
