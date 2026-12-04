//! Capture gap clipping over deleted ranges.

use super::clipping::interpolate_mono;
use super::{DeleteRangeError, record_affected};
use crate::store::{
    WriteTx, annotations::clipping::Remainders, enums::DataSource, rows::CaptureGapsRow,
    schema::capture_gaps, versions::UtcDay,
};

use diesel::BoolExpressionMethods;
use diesel::{ExpressionMethods, QueryDsl, RunQueryDsl, SelectableHelper};
use quartz_domain::facts::QueryRange;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn delete_capture_gaps(
    tx: &mut WriteTx<'_>,
    range: QueryRange,
    affected: &mut BTreeMap<DataSource, BTreeSet<UtcDay>>,
) -> Result<(), DeleteRangeError> {
    let rows = capture_gaps::table
        .filter(capture_gaps::start_utc_ms.lt(range.end))
        .filter(
            capture_gaps::end_utc_ms
                .gt(range.start)
                .or(capture_gaps::end_utc_ms
                    .eq(capture_gaps::start_utc_ms)
                    .and(capture_gaps::start_utc_ms.ge(range.start))),
        )
        .order(capture_gaps::id)
        .select(CaptureGapsRow::as_select())
        .load::<CaptureGapsRow>(tx.connection)?;
    for row in rows {
        let row_id = row.id.ok_or(DeleteRangeError::InvalidStoredRow {
            table: "capture_gaps",
        })?;
        if row.end_utc_ms < row.start_utc_ms || row.end_mono_ms < row.start_mono_ms {
            return Err(DeleteRangeError::InvalidStoredRow {
                table: "capture_gaps",
            });
        }
        let old_range = QueryRange {
            start: row.start_utc_ms,
            end: row.end_utc_ms,
        };
        record_affected(affected, DataSource::Gaps, old_range);
        let remainders = Remainders::subtract(old_range, range);
        match (remainders.left, remainders.right) {
            (None, None) => {
                diesel::delete(capture_gaps::table.filter(capture_gaps::id.eq(row_id)))
                    .execute(tx.connection)?;
            }
            (Some(left), None) => {
                let left_end_mono = interpolate_mono(
                    row.start_utc_ms,
                    row.end_utc_ms,
                    row.start_mono_ms,
                    row.end_mono_ms,
                    left.end,
                );
                diesel::update(capture_gaps::table.filter(capture_gaps::id.eq(row_id)))
                    .set((
                        capture_gaps::end_utc_ms.eq(left.end),
                        capture_gaps::end_mono_ms.eq(left_end_mono),
                    ))
                    .execute(tx.connection)?;
            }
            (None, Some(right)) => {
                let right_start_mono = interpolate_mono(
                    row.start_utc_ms,
                    row.end_utc_ms,
                    row.start_mono_ms,
                    row.end_mono_ms,
                    right.start,
                );
                diesel::update(capture_gaps::table.filter(capture_gaps::id.eq(row_id)))
                    .set((
                        capture_gaps::start_utc_ms.eq(right.start),
                        capture_gaps::start_mono_ms.eq(right_start_mono),
                    ))
                    .execute(tx.connection)?;
            }
            (Some(left), Some(right)) => {
                let left_end_mono = interpolate_mono(
                    row.start_utc_ms,
                    row.end_utc_ms,
                    row.start_mono_ms,
                    row.end_mono_ms,
                    left.end,
                );
                let right_start_mono = interpolate_mono(
                    row.start_utc_ms,
                    row.end_utc_ms,
                    row.start_mono_ms,
                    row.end_mono_ms,
                    right.start,
                );
                diesel::update(capture_gaps::table.filter(capture_gaps::id.eq(row_id)))
                    .set((
                        capture_gaps::end_utc_ms.eq(left.end),
                        capture_gaps::end_mono_ms.eq(left_end_mono),
                    ))
                    .execute(tx.connection)?;
                let mut right_row = row;
                right_row.id = None;
                right_row.start_utc_ms = right.start;
                right_row.start_mono_ms = right_start_mono;
                right_row.end_utc_ms = right.end;
                diesel::insert_into(capture_gaps::table)
                    .values(&right_row)
                    .execute(tx.connection)?;
            }
        }
    }
    Ok(())
}
