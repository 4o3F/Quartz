//! Foreground row clipping with browser reference reassignment.

use super::{DeleteRangeError, record_affected};
use super::{
    SubjectFacts,
    clipping::{self, interpolate_mono, utc_day_chunks},
};
use crate::store::{
    WriteTx,
    annotations::clipping::Remainders,
    enums::{CaptureLevel, DataSource, IntervalEndReason, IntervalKind},
    rows::{IntervalsRow, WebIntervalsRow},
    schema::{intervals, web_intervals},
    versions::UtcDay,
};

use diesel::{
    BoolExpressionMethods, ExpressionMethods, NullableExpressionMethods, QueryDsl, RunQueryDsl,
    SelectableHelper,
};

use quartz_domain::facts::QueryRange;
use std::collections::{BTreeMap, BTreeSet};

fn removed_foreground_ms(
    row: &IntervalsRow,
    old_end_utc: i64,
    old_end_mono: i64,
    range: QueryRange,
) -> i64 {
    if row.kind != IntervalKind::Window || row.capture_level == CaptureLevel::Excluded {
        return 0;
    }
    let cut_start_utc = row.start_utc_ms.max(range.start);
    let cut_end_utc = old_end_utc.min(range.end);
    if cut_end_utc <= cut_start_utc {
        return 0;
    }
    let cut_start_mono = if cut_start_utc == row.start_utc_ms {
        row.start_mono_ms
    } else {
        interpolate_mono(
            row.start_utc_ms,
            old_end_utc,
            row.start_mono_ms,
            old_end_mono,
            cut_start_utc,
        )
    };
    let cut_end_mono = if cut_end_utc == old_end_utc {
        old_end_mono
    } else {
        interpolate_mono(
            row.start_utc_ms,
            old_end_utc,
            row.start_mono_ms,
            old_end_mono,
            cut_end_utc,
        )
    };
    cut_end_mono.saturating_sub(cut_start_mono).max(0)
}

pub(super) fn delete_intervals(
    tx: &mut WriteTx<'_>,
    range: QueryRange,
    affected: &mut BTreeMap<DataSource, BTreeSet<UtcDay>>,
    subject: Option<&SubjectFacts>,
) -> Result<i64, DeleteRangeError> {
    let mut deleted_ms: i64 = 0;

    let closed_rows = intervals::table
        .filter(intervals::end_utc_ms.is_not_null())
        .filter(intervals::start_utc_ms.lt(range.end))
        .filter(
            intervals::end_utc_ms
                .gt(range.start)
                .or(intervals::end_utc_ms
                    .eq(intervals::start_utc_ms.nullable())
                    .and(intervals::start_utc_ms.ge(range.start))),
        )
        .order(intervals::id)
        .select(IntervalsRow::as_select())
        .load::<IntervalsRow>(tx.connection)?;
    for row in closed_rows.into_iter().filter(|row| {
        subject.is_none_or(|subject| subject.intervals.contains(&row.id.unwrap_or_default()))
    }) {
        deleted_ms = deleted_ms.saturating_add(clip_closed_row(tx, row, range, affected)?);
    }
    let open_rows = intervals::table
        .filter(intervals::end_utc_ms.is_null())
        .filter(intervals::start_utc_ms.lt(range.end))
        .filter(
            intervals::confirmed_utc_ms
                .gt(range.start)
                .or(intervals::confirmed_utc_ms
                    .eq(intervals::start_utc_ms.nullable())
                    .and(intervals::start_utc_ms.ge(range.start))),
        )
        .order(intervals::id)
        .select(IntervalsRow::as_select())
        .load::<IntervalsRow>(tx.connection)?;
    for row in open_rows.into_iter().filter(|row| {
        subject.is_none_or(|subject| subject.intervals.contains(&row.id.unwrap_or_default()))
    }) {
        deleted_ms = deleted_ms.saturating_add(clip_open_row(tx, row, range, affected)?);
    }
    Ok(deleted_ms)
}

fn clip_closed_row(
    tx: &mut WriteTx<'_>,
    row: IntervalsRow,
    range: QueryRange,
    affected: &mut BTreeMap<DataSource, BTreeSet<UtcDay>>,
) -> Result<i64, DeleteRangeError> {
    let row_id = row
        .id
        .ok_or(DeleteRangeError::InvalidStoredRow { table: "intervals" })?;
    let old_end_utc = row
        .end_utc_ms
        .ok_or(DeleteRangeError::InvalidStoredRow { table: "intervals" })?;
    let old_end_mono = row
        .end_mono_ms
        .ok_or(DeleteRangeError::InvalidStoredRow { table: "intervals" })?;
    if old_end_utc < row.start_utc_ms || old_end_mono < row.start_mono_ms {
        return Err(DeleteRangeError::InvalidStoredRow { table: "intervals" });
    }
    let old_range = QueryRange {
        start: row.start_utc_ms,
        end: old_end_utc,
    };
    record_affected(affected, DataSource::Intervals, old_range);
    let deleted_ms = removed_foreground_ms(&row, old_end_utc, old_end_mono, range);
    let remainders = Remainders::subtract(old_range, range);
    match (remainders.left, remainders.right) {
        (None, None) => {
            // Defensively remove any residual web_intervals rows still referencing this interval.
            let residual_web = web_intervals::table
                .filter(web_intervals::interval_id.eq(row_id))
                .select(WebIntervalsRow::as_select())
                .load::<WebIntervalsRow>(tx.connection)?;
            for web in residual_web {
                let web_end = web
                    .end_utc_ms
                    .or(web.confirmed_utc_ms)
                    .unwrap_or(web.start_utc_ms);
                record_affected(
                    affected,
                    DataSource::Web,
                    QueryRange {
                        start: web.start_utc_ms,
                        end: web_end,
                    },
                );
            }
            diesel::delete(web_intervals::table.filter(web_intervals::interval_id.eq(row_id)))
                .execute(tx.connection)?;
            diesel::delete(intervals::table.filter(intervals::id.eq(row_id)))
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
            let duration = left_end_mono - row.start_mono_ms;
            diesel::update(intervals::table.filter(intervals::id.eq(row_id)))
                .set((
                    intervals::end_utc_ms.eq(Some(left.end)),
                    intervals::end_mono_ms.eq(Some(left_end_mono)),
                    intervals::duration_ms.eq(Some(duration)),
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
            let duration = old_end_mono - right_start_mono;
            diesel::update(intervals::table.filter(intervals::id.eq(row_id)))
                .set((
                    intervals::start_utc_ms.eq(right.start),
                    intervals::start_mono_ms.eq(right_start_mono),
                    intervals::duration_ms.eq(Some(duration)),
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
            diesel::update(intervals::table.filter(intervals::id.eq(row_id)))
                .set((
                    intervals::end_utc_ms.eq(Some(left.end)),
                    intervals::end_mono_ms.eq(Some(left_end_mono)),
                    intervals::duration_ms.eq(Some(left_end_mono - row.start_mono_ms)),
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
            right_row.duration_ms = Some(old_end_mono - right_start_mono);
            let right_id = diesel::insert_into(intervals::table)
                .values(&right_row)
                .returning(intervals::id.assume_not_null())
                .get_result::<i64>(tx.connection)?;
            diesel::update(
                web_intervals::table
                    .filter(web_intervals::interval_id.eq(row_id))
                    .filter(web_intervals::start_utc_ms.ge(right.start)),
            )
            .set(web_intervals::interval_id.eq(right_id))
            .execute(tx.connection)?;
        }
    }
    Ok(deleted_ms)
}

fn clip_open_row(
    tx: &mut WriteTx<'_>,
    row: IntervalsRow,
    range: QueryRange,
    affected: &mut BTreeMap<DataSource, BTreeSet<UtcDay>>,
) -> Result<i64, DeleteRangeError> {
    let row_id = row
        .id
        .ok_or(DeleteRangeError::InvalidStoredRow { table: "intervals" })?;
    let old_conf_utc = row
        .confirmed_utc_ms
        .ok_or(DeleteRangeError::InvalidStoredRow { table: "intervals" })?;
    let old_conf_mono = row
        .confirmed_mono_ms
        .ok_or(DeleteRangeError::InvalidStoredRow { table: "intervals" })?;
    if old_conf_utc < row.start_utc_ms || old_conf_mono < row.start_mono_ms {
        return Err(DeleteRangeError::InvalidStoredRow { table: "intervals" });
    }
    record_affected(
        affected,
        DataSource::Intervals,
        QueryRange {
            start: row.start_utc_ms,
            end: old_conf_utc.max(range.end),
        },
    );
    let deleted_ms = removed_foreground_ms(&row, old_conf_utc, old_conf_mono, range);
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
                IntervalEndReason::PolicyChanged
            } else {
                IntervalEndReason::MidnightSplit
            };
            let mut left_row = row.clone();
            left_row.id = None;
            left_row.start_utc_ms = chunk.start;
            left_row.start_mono_ms = chunk_start_mono;
            left_row.end_utc_ms = Some(chunk.end);
            left_row.end_mono_ms = Some(chunk_end_mono);
            left_row.confirmed_utc_ms = None;
            left_row.confirmed_mono_ms = None;
            left_row.duration_ms = Some(chunk_end_mono - chunk_start_mono);
            left_row.end_reason = Some(end_reason);
            let left_id = diesel::insert_into(intervals::table)
                .values(&left_row)
                .returning(intervals::id.assume_not_null())
                .get_result::<i64>(tx.connection)?;
            if index == 0 {
                diesel::update(
                    web_intervals::table
                        .filter(web_intervals::interval_id.eq(row_id))
                        .filter(web_intervals::start_utc_ms.lt(chunk.end)),
                )
                .set(web_intervals::interval_id.eq(left_id))
                .execute(tx.connection)?;
            } else {
                diesel::update(
                    web_intervals::table
                        .filter(web_intervals::interval_id.eq(row_id))
                        .filter(web_intervals::start_utc_ms.ge(chunk.start))
                        .filter(web_intervals::start_utc_ms.lt(chunk.end)),
                )
                .set(web_intervals::interval_id.eq(left_id))
                .execute(tx.connection)?;
            }
        }
    }
    // Keep the open row's ID and open status so active CaptureKeys stay valid.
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
    diesel::update(intervals::table.filter(intervals::id.eq(row_id)))
        .set((
            intervals::start_utc_ms.eq(range.end),
            intervals::start_mono_ms.eq(new_start_mono),
            intervals::confirmed_utc_ms.eq(Some(new_conf_utc)),
            intervals::confirmed_mono_ms.eq(Some(new_conf_mono)),
        ))
        .execute(tx.connection)?;
    Ok(deleted_ms)
}
