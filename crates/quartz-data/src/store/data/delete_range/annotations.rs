//! Annotation clipping with deterministic split identities.

use super::delete_range_error;
use super::{DeleteRangeError, record_affected};
use crate::store::{
    WriteTx,
    annotations::clipping::{DeleteSplitIdentity, Remainders},
    enums::DataSource,
    rows::AnnotationsRow,
    schema::annotations,
    versions::UtcDay,
};

use diesel::{ExpressionMethods, QueryDsl, RunQueryDsl, SelectableHelper};
use quartz_domain::capture::UtcInstant;
use quartz_domain::facts::QueryRange;
use quartz_protocol::annotations::AnnotationId;
use snafu::ResultExt;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn delete_annotations(
    tx: &mut WriteTx<'_>,
    range: QueryRange,
    now: UtcInstant,
    affected: &mut BTreeMap<DataSource, BTreeSet<UtcDay>>,
) -> Result<(), DeleteRangeError> {
    let now_ms = now.get().as_millisecond();
    let rows = annotations::table
        .filter(annotations::start_utc_ms.lt(range.end))
        .filter(annotations::end_utc_ms.gt(range.start))
        .order(annotations::id)
        .select(AnnotationsRow::as_select())
        .load::<AnnotationsRow>(tx.connection)?;
    for row in rows {
        let row_id = row.id.ok_or(DeleteRangeError::InvalidStoredRow {
            table: "annotations",
        })?;
        if row.end_utc_ms <= row.start_utc_ms {
            return Err(DeleteRangeError::InvalidStoredRow {
                table: "annotations",
            });
        }
        let old_range = QueryRange {
            start: row.start_utc_ms,
            end: row.end_utc_ms,
        };
        record_affected(affected, DataSource::Annotations, old_range);
        let remainders = Remainders::subtract(old_range, range);
        match (remainders.left, remainders.right) {
            (None, None) => {
                diesel::delete(annotations::table.filter(annotations::id.eq(row_id)))
                    .execute(tx.connection)?;
            }
            (Some(left), None) => {
                diesel::update(annotations::table.filter(annotations::id.eq(row_id)))
                    .set((
                        annotations::end_utc_ms.eq(left.end),
                        annotations::updated_utc_ms.eq(now_ms),
                    ))
                    .execute(tx.connection)?;
            }
            (None, Some(right)) => {
                diesel::update(annotations::table.filter(annotations::id.eq(row_id)))
                    .set((
                        annotations::start_utc_ms.eq(right.start),
                        annotations::updated_utc_ms.eq(now_ms),
                    ))
                    .execute(tx.connection)?;
            }
            (Some(left), Some(right)) => {
                let old_uuid = AnnotationId(
                    row.uuid
                        .parse()
                        .context(delete_range_error::InvalidAnnotationUuidSnafu)?,
                );
                let right_uuid = DeleteSplitIdentity {
                    old: &old_uuid,
                    old_range,
                    deleted_range: range,
                }
                .derive();
                diesel::update(annotations::table.filter(annotations::id.eq(row_id)))
                    .set((
                        annotations::end_utc_ms.eq(left.end),
                        annotations::updated_utc_ms.eq(now_ms),
                    ))
                    .execute(tx.connection)?;
                let mut right_row = row;
                right_row.id = None;
                right_row.uuid = right_uuid.0.to_string();
                right_row.start_utc_ms = right.start;
                right_row.end_utc_ms = right.end;
                right_row.created_utc_ms = now_ms;
                right_row.updated_utc_ms = now_ms;
                diesel::insert_into(annotations::table)
                    .values(&right_row)
                    .execute(tx.connection)?;
            }
        }
    }
    Ok(())
}
