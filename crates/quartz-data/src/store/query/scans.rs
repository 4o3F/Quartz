use super::{
    AvailabilityCursor, InputRow, QueryAnnotation, READ_BATCH_ROWS, ReadQueryError, ReadSnapshot,
    ScanCursor, StartCursor, StoredRunId,
};
use crate::store::{
    enums::{self, IntegerCode},
    rows::{
        AvailabilityIntervalsRow, CaptureGapsRow, ClockSegmentsRow, QueryAnnotationRow,
        QueryForegroundRow,
    },
    schema::{annotations, availability_intervals, capture_gaps, clock_segments, intervals},
};
use diesel::{BoolExpressionMethods, ExpressionMethods, QueryDsl, RunQueryDsl, SelectableHelper};
use quartz_domain::{
    capture::limits::UTC_DAY_MS,
    facts::{ClockSegmentId, FactId, QueryRange},
};

impl ScanCursor {
    pub(super) fn load_clock(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: StartCursor<ClockSegmentId>,
    ) -> Result<Vec<ClockSegmentsRow>, crate::store::facts::ReadFactsError> {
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
                id: ClockSegmentId(row.id.ok_or(
                    crate::store::facts::ReadFactsError::MissingId {
                        kind: crate::store::facts::FactKind::ClockSegment,
                    },
                )?),
            });
        }
        Ok(rows)
    }
    pub(super) fn load_foreground_closed(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: StartCursor<FactId>,
    ) -> Result<Vec<QueryForegroundRow>, crate::store::facts::ReadFactsError> {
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
                id: FactId::from(
                    row.id
                        .ok_or(crate::store::facts::ReadFactsError::MissingId {
                            kind: crate::store::facts::FactKind::Foreground,
                        })?,
                ),
            });
        }
        Ok(rows)
    }
    pub(super) fn load_foreground_open(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: StoredRunId,
    ) -> Result<Vec<QueryForegroundRow>, crate::store::facts::ReadFactsError> {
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
    pub(super) fn load_availability_closed(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: StartCursor<FactId>,
    ) -> Result<Vec<AvailabilityIntervalsRow>, crate::store::facts::ReadFactsError> {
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
                id: FactId::from(
                    row.id
                        .ok_or(crate::store::facts::ReadFactsError::MissingId {
                            kind: crate::store::facts::FactKind::Availability,
                        })?,
                ),
            });
        }
        Ok(rows)
    }
    pub(super) fn load_availability_open(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: AvailabilityCursor,
    ) -> Result<Vec<AvailabilityIntervalsRow>, crate::store::facts::ReadFactsError> {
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
    pub(super) fn load_gaps(
        &mut self,
        connection: &mut diesel::SqliteConnection,
        range: QueryRange,
        cursor: StartCursor<FactId>,
    ) -> Result<Vec<CaptureGapsRow>, crate::store::facts::ReadFactsError> {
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
                id: FactId::from(
                    row.id
                        .ok_or(crate::store::facts::ReadFactsError::MissingId {
                            kind: crate::store::facts::FactKind::CaptureGap,
                        })?,
                ),
            });
        }
        Ok(rows)
    }
}

impl ReadSnapshot {
    pub(super) fn read_annotations(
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
                id: quartz_schema::annotations::AnnotationId(
                    row.uuid.parse().map_err(|_| ReadQueryError::InvalidFacts)?,
                ),
                kind: row.kind,
                range: QueryRange {
                    start: row.start_utc_ms,
                    end: row.end_utc_ms,
                },
                category: row.category_id.map(quartz_domain::categories::CategoryId),
            }));
        }
        Ok(result)
    }
}
