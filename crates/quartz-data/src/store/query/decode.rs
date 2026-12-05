use super::{InputRow, ReadQueryError, ReadSnapshot};
use crate::store::{
    enums,
    rows::{AvailabilityIntervalsRow, CaptureGapsRow, ClockSegmentsRow, QueryForegroundRow},
    schema::{titles, window_instances},
};
use diesel::{ExpressionMethods, NullableExpressionMethods, QueryDsl, RunQueryDsl};
use quartz_domain::{
    capture::{GapReason, StopReason},
    facts::{
        ApplicationId, Availability, CaptureLevel, ClockSegment, ClockSegmentId, FactId, FactSpan,
        Foreground, ForegroundKind,
    },
};

impl ReadSnapshot {
    pub(super) fn decode_clock(
        rows: Vec<ClockSegmentsRow>,
    ) -> Result<Vec<InputRow>, ReadQueryError> {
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

    pub(super) fn decode_foreground(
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
            let level: CaptureLevel = row.capture_level;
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

    pub(super) fn decode_availability(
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

    pub(super) fn decode_gaps(rows: Vec<CaptureGapsRow>) -> Result<Vec<InputRow>, ReadQueryError> {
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
