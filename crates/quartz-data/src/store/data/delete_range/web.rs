//! Browser row clipping before foreground deletion.

use super::SubjectFacts;
use super::{DeleteRangeError, record_affected};
use crate::store::{
    WriteTx, annotations::clipping::Remainders, enums::DataSource, rows::WebIntervalsRow,
    schema::web_intervals, versions::UtcDay,
};

use diesel::{
    BoolExpressionMethods, ExpressionMethods, NullableExpressionMethods, QueryDsl, RunQueryDsl,
    SelectableHelper,
};

use quartz_domain::facts::QueryRange;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn delete_web_intervals(
    tx: &mut WriteTx<'_>,
    range: QueryRange,
    affected: &mut BTreeMap<DataSource, BTreeSet<UtcDay>>,
    subject: Option<&SubjectFacts>,
) -> Result<(), DeleteRangeError> {
    let closed_rows = web_intervals::table
        .filter(web_intervals::end_utc_ms.is_not_null())
        .filter(web_intervals::start_utc_ms.lt(range.end))
        .filter(
            web_intervals::end_utc_ms
                .gt(range.start)
                .or(web_intervals::end_utc_ms
                    .eq(web_intervals::start_utc_ms.nullable())
                    .and(web_intervals::start_utc_ms.ge(range.start))),
        )
        .order(web_intervals::id)
        .select(WebIntervalsRow::as_select())
        .load::<WebIntervalsRow>(tx.connection)?;
    for row in closed_rows.into_iter().filter(|row| {
        subject.is_none_or(|subject| subject.web.contains(&row.id.unwrap_or_default()))
    }) {
        let row_id = row.id.ok_or(DeleteRangeError::InvalidStoredRow {
            table: "web_intervals",
        })?;
        let old_end = row.end_utc_ms.ok_or(DeleteRangeError::InvalidStoredRow {
            table: "web_intervals",
        })?;
        if old_end < row.start_utc_ms {
            return Err(DeleteRangeError::InvalidStoredRow {
                table: "web_intervals",
            });
        }
        let old_range = QueryRange {
            start: row.start_utc_ms,
            end: old_end,
        };
        record_affected(affected, DataSource::Web, old_range);
        let remainders = Remainders::subtract(old_range, range);
        match (remainders.left, remainders.right) {
            (None, None) => {
                diesel::delete(web_intervals::table.filter(web_intervals::id.eq(row_id)))
                    .execute(tx.connection)?;
            }
            (Some(left), None) => {
                diesel::update(web_intervals::table.filter(web_intervals::id.eq(row_id)))
                    .set(web_intervals::end_utc_ms.eq(Some(left.end)))
                    .execute(tx.connection)?;
            }
            (None, Some(right)) => {
                diesel::update(web_intervals::table.filter(web_intervals::id.eq(row_id)))
                    .set(web_intervals::start_utc_ms.eq(right.start))
                    .execute(tx.connection)?;
            }
            (Some(left), Some(right)) => {
                diesel::update(web_intervals::table.filter(web_intervals::id.eq(row_id)))
                    .set(web_intervals::end_utc_ms.eq(Some(left.end)))
                    .execute(tx.connection)?;
                let mut right_row = row;
                right_row.id = None;
                right_row.start_utc_ms = right.start;
                right_row.end_utc_ms = Some(right.end);
                right_row.confirmed_utc_ms = None;
                diesel::insert_into(web_intervals::table)
                    .values(&right_row)
                    .execute(tx.connection)?;
            }
        }
    }

    let open_rows = web_intervals::table
        .filter(web_intervals::end_utc_ms.is_null())
        .filter(web_intervals::start_utc_ms.lt(range.end))
        .filter(
            web_intervals::confirmed_utc_ms
                .gt(range.start)
                .or(web_intervals::confirmed_utc_ms
                    .eq(web_intervals::start_utc_ms.nullable())
                    .and(web_intervals::start_utc_ms.ge(range.start))),
        )
        .order(web_intervals::id)
        .select(WebIntervalsRow::as_select())
        .load::<WebIntervalsRow>(tx.connection)?;
    for row in open_rows.into_iter().filter(|row| {
        subject.is_none_or(|subject| subject.web.contains(&row.id.unwrap_or_default()))
    }) {
        let row_id = row.id.ok_or(DeleteRangeError::InvalidStoredRow {
            table: "web_intervals",
        })?;
        let old_conf = row
            .confirmed_utc_ms
            .ok_or(DeleteRangeError::InvalidStoredRow {
                table: "web_intervals",
            })?;
        record_affected(
            affected,
            DataSource::Web,
            QueryRange {
                start: row.start_utc_ms,
                end: old_conf.max(range.end),
            },
        );
        if row.start_utc_ms < range.start {
            let mut left_row = row.clone();
            left_row.id = None;
            left_row.start_utc_ms = row.start_utc_ms;
            left_row.end_utc_ms = Some(range.start);
            left_row.confirmed_utc_ms = None;
            left_row.end_reason = Some(crate::store::capture::web_end_reason_code(
                quartz_domain::capture::WebEndReason::PolicyChanged,
            ));
            diesel::insert_into(web_intervals::table)
                .values(&left_row)
                .execute(tx.connection)?;
        }
        diesel::update(web_intervals::table.filter(web_intervals::id.eq(row_id)))
            .set((
                web_intervals::start_utc_ms.eq(range.end),
                web_intervals::confirmed_utc_ms.eq(Some(old_conf.max(range.end))),
            ))
            .execute(tx.connection)?;
    }
    Ok(())
}
