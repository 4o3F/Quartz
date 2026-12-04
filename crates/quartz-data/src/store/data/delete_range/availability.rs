//! Availability row clipping with idle recovery bounds.

use super::clipping::{self, interpolate_mono, utc_day_chunks};
use super::{DeleteRangeError, record_affected};
use crate::store::{
    WriteTx,
    annotations::clipping::Remainders,
    enums::{AvailabilityEndReason, AvailabilityReason, DataSource},
    rows::AvailabilityIntervalsRow,
    schema::availability_intervals,
    versions::UtcDay,
};

use diesel::{
    BoolExpressionMethods, ExpressionMethods, NullableExpressionMethods, QueryDsl, RunQueryDsl,
    SelectableHelper,
};

use quartz_domain::facts::QueryRange;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn delete_availability_intervals(
    tx: &mut WriteTx<'_>,
    range: QueryRange,
    affected: &mut BTreeMap<DataSource, BTreeSet<UtcDay>>,
) -> Result<(), DeleteRangeError> {
    let closed_rows = availability_intervals::table
        .filter(availability_intervals::end_utc_ms.is_not_null())
        .filter(availability_intervals::start_utc_ms.lt(range.end))
        .filter(
            availability_intervals::end_utc_ms.gt(range.start).or(
                availability_intervals::end_utc_ms
                    .eq(availability_intervals::start_utc_ms.nullable())
                    .and(availability_intervals::start_utc_ms.ge(range.start)),
            ),
        )
        .order(availability_intervals::id)
        .select(AvailabilityIntervalsRow::as_select())
        .load::<AvailabilityIntervalsRow>(tx.connection)?;
    for row in closed_rows {
        clip_closed_row(tx, row, range, affected)?;
    }
    let open_rows = availability_intervals::table
        .filter(availability_intervals::end_utc_ms.is_null())
        .filter(availability_intervals::start_utc_ms.lt(range.end))
        .filter(
            availability_intervals::confirmed_utc_ms.gt(range.start).or(
                availability_intervals::confirmed_utc_ms
                    .eq(availability_intervals::start_utc_ms.nullable())
                    .and(availability_intervals::start_utc_ms.ge(range.start)),
            ),
        )
        .order(availability_intervals::id)
        .select(AvailabilityIntervalsRow::as_select())
        .load::<AvailabilityIntervalsRow>(tx.connection)?;
    for row in open_rows {
        clip_open_row(tx, row, range, affected)?;
    }
    Ok(())
}

fn clip_closed_row(
    tx: &mut WriteTx<'_>,
    row: AvailabilityIntervalsRow,
    range: QueryRange,
    affected: &mut BTreeMap<DataSource, BTreeSet<UtcDay>>,
) -> Result<(), DeleteRangeError> {
    let row_id = row.id.ok_or(DeleteRangeError::InvalidStoredRow {
        table: "availability_intervals",
    })?;
    let old_end_utc = row.end_utc_ms.ok_or(DeleteRangeError::InvalidStoredRow {
        table: "availability_intervals",
    })?;
    let old_end_mono = row.end_mono_ms.ok_or(DeleteRangeError::InvalidStoredRow {
        table: "availability_intervals",
    })?;
    if old_end_utc < row.start_utc_ms || old_end_mono < row.start_mono_ms {
        return Err(DeleteRangeError::InvalidStoredRow {
            table: "availability_intervals",
        });
    }
    let old_range = QueryRange {
        start: row.start_utc_ms,
        end: old_end_utc,
    };
    record_affected(affected, DataSource::Availability, old_range);
    let remainders = Remainders::subtract(old_range, range);
    match (remainders.left, remainders.right) {
        (None, None) => {
            diesel::delete(
                availability_intervals::table.filter(availability_intervals::id.eq(row_id)),
            )
            .execute(tx.connection)?;
        }
        (Some(left), None) => {
            let left_end_mono = interpolate_mono(
                row.start_utc_ms,
                old_end_utc,
                row.start_mono_ms,
                old_end_mono,
                left.end,
            );
            diesel::update(
                availability_intervals::table.filter(availability_intervals::id.eq(row_id)),
            )
            .set((
                availability_intervals::end_utc_ms.eq(Some(left.end)),
                availability_intervals::end_mono_ms.eq(Some(left_end_mono)),
            ))
            .execute(tx.connection)?;
        }
        (None, Some(right)) => {
            let right_start_mono = interpolate_mono(
                row.start_utc_ms,
                old_end_utc,
                row.start_mono_ms,
                old_end_mono,
                right.start,
            );
            diesel::update(
                availability_intervals::table.filter(availability_intervals::id.eq(row_id)),
            )
            .set((
                availability_intervals::start_utc_ms.eq(right.start),
                availability_intervals::start_mono_ms.eq(right_start_mono),
            ))
            .execute(tx.connection)?;
        }
        (Some(left), Some(right)) => {
            let left_end_mono = interpolate_mono(
                row.start_utc_ms,
                old_end_utc,
                row.start_mono_ms,
                old_end_mono,
                left.end,
            );
            let right_start_mono = interpolate_mono(
                row.start_utc_ms,
                old_end_utc,
                row.start_mono_ms,
                old_end_mono,
                right.start,
            );
            diesel::update(
                availability_intervals::table.filter(availability_intervals::id.eq(row_id)),
            )
            .set((
                availability_intervals::end_utc_ms.eq(Some(left.end)),
                availability_intervals::end_mono_ms.eq(Some(left_end_mono)),
            ))
            .execute(tx.connection)?;
            let mut right_row = row;
            right_row.id = None;
            right_row.start_utc_ms = right.start;
            right_row.start_mono_ms = right_start_mono;
            right_row.end_utc_ms = Some(right.end);
            right_row.end_mono_ms = Some(old_end_mono);
            right_row.confirmed_utc_ms = None;
            right_row.confirmed_mono_ms = None;
            diesel::insert_into(availability_intervals::table)
                .values(&right_row)
                .execute(tx.connection)?;
        }
    }
    Ok(())
}

fn clip_open_row(
    tx: &mut WriteTx<'_>,
    row: AvailabilityIntervalsRow,
    range: QueryRange,
    affected: &mut BTreeMap<DataSource, BTreeSet<UtcDay>>,
) -> Result<(), DeleteRangeError> {
    let row_id = row.id.ok_or(DeleteRangeError::InvalidStoredRow {
        table: "availability_intervals",
    })?;
    let old_conf_utc = row
        .confirmed_utc_ms
        .ok_or(DeleteRangeError::InvalidStoredRow {
            table: "availability_intervals",
        })?;
    let old_conf_mono = row
        .confirmed_mono_ms
        .ok_or(DeleteRangeError::InvalidStoredRow {
            table: "availability_intervals",
        })?;
    if old_conf_utc < row.start_utc_ms || old_conf_mono < row.start_mono_ms {
        return Err(DeleteRangeError::InvalidStoredRow {
            table: "availability_intervals",
        });
    }
    record_affected(
        affected,
        DataSource::Availability,
        QueryRange {
            start: row.start_utc_ms,
            end: old_conf_utc.max(range.end),
        },
    );
    if row.start_utc_ms < range.start {
        let chunks = utc_day_chunks(QueryRange {
            start: row.start_utc_ms,
            end: range.start,
        });
        let last_index = chunks.len().saturating_sub(1);
        for (index, chunk) in chunks.into_iter().enumerate() {
            let chunk_start_mono = if chunk.start == row.start_utc_ms {
                row.start_mono_ms
            } else {
                interpolate_mono(
                    row.start_utc_ms,
                    old_conf_utc,
                    row.start_mono_ms,
                    old_conf_mono,
                    chunk.start,
                )
            };
            let chunk_end_mono = interpolate_mono(
                row.start_utc_ms,
                old_conf_utc,
                row.start_mono_ms,
                old_conf_mono,
                chunk.end,
            );
            let end_reason = if index == last_index {
                AvailabilityEndReason::PolicyChanged
            } else {
                AvailabilityEndReason::MidnightSplit
            };
            let mut left_row = row.clone();
            left_row.id = None;
            left_row.start_utc_ms = chunk.start;
            left_row.start_mono_ms = chunk_start_mono;
            left_row.end_utc_ms = Some(chunk.end);
            left_row.end_mono_ms = Some(chunk_end_mono);
            left_row.confirmed_utc_ms = None;
            left_row.confirmed_mono_ms = None;
            left_row.end_reason = Some(end_reason);
            left_row.exception = None;
            diesel::insert_into(availability_intervals::table)
                .values(&left_row)
                .execute(tx.connection)?;
        }
    }
    let clipping::OpenTail {
        start_mono: new_start_mono,
        confirmed_utc: new_conf_utc,
        confirmed_mono: new_conf_mono,
    } = clipping::OpenTail::clip(
        QueryRange {
            start: row.start_utc_ms,
            end: old_conf_utc,
        },
        QueryRange {
            start: row.start_mono_ms,
            end: old_conf_mono,
        },
        range.end,
    );
    if row.reason == AvailabilityReason::Idle {
        // Preserve crash-recovery invariants on open Idle rows:
        // last_input <= start (with start - last_input <= start_mono) and detected >= start.
        let new_detected = row.detected_utc_ms.map(|detected| detected.max(range.end));
        let new_last_input = row.last_input_utc_ms.map(|last_input| {
            range
                .end
                .min(last_input.max(range.end.saturating_sub(new_start_mono)))
        });
        diesel::update(availability_intervals::table.filter(availability_intervals::id.eq(row_id)))
            .set((
                availability_intervals::start_utc_ms.eq(range.end),
                availability_intervals::start_mono_ms.eq(new_start_mono),
                availability_intervals::confirmed_utc_ms.eq(Some(new_conf_utc)),
                availability_intervals::confirmed_mono_ms.eq(Some(new_conf_mono)),
                availability_intervals::last_input_utc_ms.eq(new_last_input),
                availability_intervals::detected_utc_ms.eq(new_detected),
            ))
            .execute(tx.connection)?;
    } else {
        diesel::update(availability_intervals::table.filter(availability_intervals::id.eq(row_id)))
            .set((
                availability_intervals::start_utc_ms.eq(range.end),
                availability_intervals::start_mono_ms.eq(new_start_mono),
                availability_intervals::confirmed_utc_ms.eq(Some(new_conf_utc)),
                availability_intervals::confirmed_mono_ms.eq(Some(new_conf_mono)),
            ))
            .execute(tx.connection)?;
    }
    Ok(())
}
