//! Atomic range deletion and subject-specific fact redaction.

use crate::store::enums::IntegerCode as _;
use crate::store::{
    Store, WriteTx,
    enums::{DataSource, TitleStatus},
    raw::ConnectionSql,
    rows::{IntervalsRow, WebIntervalsRow},
    schema::{intervals, web_intervals},
    versions::{BumpVersionError, UtcDay, UtcDays},
};
use diesel::{
    BoolExpressionMethods, ExpressionMethods, NullableExpressionMethods, QueryDsl, RunQueryDsl,
    SelectableHelper,
};
use quartz_domain::{capture::UtcInstant, facts::QueryRange};
use snafu::{ResultExt, Snafu};
use std::collections::{BTreeMap, BTreeSet};
mod annotations;
mod availability;
mod clipping;
mod foreground;
mod gaps;
mod web;
use annotations::delete_annotations;
use availability::delete_availability_intervals;
use foreground::delete_intervals;
use gaps::delete_capture_gaps;
use web::delete_web_intervals;

#[derive(Debug, Snafu)]
#[snafu(module(delete_range_error))]
pub enum DeleteRangeError {
    #[snafu(display("delete range must be non-empty"))]
    EmptyRange,
    #[snafu(display("could not redact protocol history"))]
    Selfreg {
        source: crate::store::selfreg::Error,
    },
    #[snafu(display("stored row in {table} violated time or identity invariants"))]
    InvalidStoredRow { table: &'static str },
    #[snafu(display("stored annotation UUID is invalid: {source}"))]
    InvalidAnnotationUuid {
        source: quartz_types::ParseUuidError,
    },
    #[snafu(display("could not delete range from database: {source}"))]
    Database { source: diesel::result::Error },
    #[snafu(display("could not bump data day versions: {source}"))]
    Version { source: BumpVersionError },
    #[snafu(display("could not truncate WAL after range deletion: {source}"))]
    Checkpoint { source: diesel::result::Error },
}

impl From<diesel::result::Error> for DeleteRangeError {
    fn from(source: diesel::result::Error) -> Self {
        Self::Database { source }
    }
}

impl From<BumpVersionError> for DeleteRangeError {
    fn from(source: BumpVersionError) -> Self {
        Self::Version { source }
    }
}

/// Active foreground duration removed by a deletion transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeleteRangeSummary {
    /// Active foreground window milliseconds removed from `intervals`.
    pub deleted_ms: i64,
}

impl Store {
    /// Atomically deletes and clips all fact tables across `[range.start, range.end)` UTC,
    /// removes unreferenced titles/domains, bumps affected day versions, and truncates the WAL.
    pub fn delete_range(
        &mut self,
        range: QueryRange,
        now: UtcInstant,
    ) -> Result<DeleteRangeSummary, DeleteRangeError> {
        if range.start >= range.end {
            return Err(DeleteRangeError::EmptyRange);
        }
        let summary = self.write(|tx| delete_range_in_tx(tx, range, now))?;
        let truncated = ConnectionSql::new(&mut self.writer)
            .checkpoint()
            .context(delete_range_error::CheckpointSnafu)?;
        if !truncated {
            tracing::warn!("WAL truncation after delete_range was blocked by an active reader");
        }
        Ok(summary)
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteSubject {
    App { exe: String },
    Domain { domain: String },
}

#[derive(Debug, Default)]
struct SubjectFacts {
    intervals: BTreeSet<i64>,
    web: BTreeSet<i64>,
    evidence: BTreeSet<i64>,
}

impl Store {
    /// Clips only matching app or domain facts and invalidates their derived data.
    pub fn delete_subject(
        &mut self,
        range: QueryRange,
        now: UtcInstant,
        subject: &DeleteSubject,
    ) -> Result<DeleteRangeSummary, DeleteRangeError> {
        if range.start >= range.end {
            return Err(DeleteRangeError::EmptyRange);
        }
        self.write(|tx| {
            use crate::store::schema::{applications, domains};
            let mut facts = SubjectFacts::default();
            let mut affected = BTreeMap::new();
            match subject {
                DeleteSubject::App { exe } => {
                    let apps = applications::table
                        .filter(applications::exe_name.eq(exe))
                        .select(applications::id.assume_not_null())
                        .load::<i64>(tx.connection)?;
                    facts.intervals = intervals::table
                        .filter(intervals::app_id.eq_any(apps))
                        .filter(intervals::start_utc_ms.lt(range.end))
                        .filter(
                            intervals::end_utc_ms
                                .gt(range.start)
                                .or(intervals::end_utc_ms.is_null()),
                        )
                        .select(intervals::id.assume_not_null())
                        .load::<i64>(tx.connection)?
                        .into_iter()
                        .collect();
                    facts.evidence = facts.intervals.clone();
                    facts.web = web_intervals::table
                        .filter(web_intervals::interval_id.eq_any(&facts.intervals))
                        .select(web_intervals::id.assume_not_null())
                        .load::<i64>(tx.connection)?
                        .into_iter()
                        .collect();
                }
                DeleteSubject::Domain { domain } => {
                    let domains = domains::table
                        .filter(domains::host.eq(domain))
                        .select(domains::id.assume_not_null())
                        .load::<i64>(tx.connection)?;
                    let rows = web_intervals::table
                        .filter(web_intervals::domain_id.eq_any(domains))
                        .filter(web_intervals::start_utc_ms.lt(range.end))
                        .filter(
                            web_intervals::end_utc_ms
                                .gt(range.start)
                                .or(web_intervals::end_utc_ms
                                    .is_null()
                                    .and(web_intervals::confirmed_utc_ms.gt(range.start))),
                        )
                        .select(WebIntervalsRow::as_select())
                        .load::<WebIntervalsRow>(tx.connection)?;
                    for row in rows {
                        if let Some(id) = row.id {
                            facts.web.insert(id);
                        }
                        facts.evidence.insert(row.interval_id);
                    }
                    let foreground = intervals::table
                        .filter(intervals::id.eq_any(&facts.evidence))
                        .filter(intervals::start_utc_ms.lt(range.end))
                        .filter(
                            intervals::end_utc_ms
                                .gt(range.start)
                                .or(intervals::end_utc_ms
                                    .is_null()
                                    .and(intervals::confirmed_utc_ms.gt(range.start))),
                        )
                        .filter(intervals::title_id.is_not_null())
                        .select(IntervalsRow::as_select())
                        .load::<IntervalsRow>(tx.connection)?;
                    for row in foreground {
                        let id = row
                            .id
                            .ok_or(DeleteRangeError::InvalidStoredRow { table: "intervals" })?;
                        let end = row
                            .end_utc_ms
                            .or(row.confirmed_utc_ms)
                            .ok_or(DeleteRangeError::InvalidStoredRow { table: "intervals" })?;
                        if end < row.start_utc_ms {
                            return Err(DeleteRangeError::InvalidStoredRow { table: "intervals" });
                        }
                        diesel::update(intervals::table.filter(intervals::id.eq(id)))
                            .set((
                                intervals::title_id.eq(None::<i64>),
                                intervals::title_status.eq(TitleStatus::Purged.code()),
                            ))
                            .execute(tx.connection)?;
                        record_affected(
                            &mut affected,
                            DataSource::Intervals,
                            QueryRange {
                                start: row.start_utc_ms,
                                end,
                            },
                        );
                    }
                }
            }
            crate::store::selfreg::redaction::redact_subject_evidence(
                tx.connection,
                &facts.evidence,
                range,
                now,
            )
            .map_err(|source| DeleteRangeError::Selfreg { source })?;
            delete_web_intervals(tx, range, &mut affected, Some(&facts))?;
            let deleted_ms = delete_intervals(tx, range, &mut affected, Some(&facts))?;
            ConnectionSql::new(tx.connection).delete_unreferenced_titles()?;
            ConnectionSql::new(tx.connection).delete_unreferenced_domains()?;
            for (source, days) in affected {
                for day in days {
                    tx.effects.bump_day(tx.connection, source, day)?;
                }
            }
            Ok(DeleteRangeSummary { deleted_ms })
        })
    }
}

fn delete_range_in_tx(
    tx: &mut WriteTx<'_>,
    range: QueryRange,
    now: UtcInstant,
) -> Result<DeleteRangeSummary, DeleteRangeError> {
    crate::store::selfreg::redaction::redact_evidence(tx.connection, range)
        .map_err(|source| DeleteRangeError::Selfreg { source })?;
    let mut affected: BTreeMap<DataSource, BTreeSet<UtcDay>> = BTreeMap::new();
    // Clip web_intervals before intervals because web_intervals.interval_id references intervals(id).
    delete_web_intervals(tx, range, &mut affected, None)?;
    let deleted_ms = delete_intervals(tx, range, &mut affected, None)?;
    delete_availability_intervals(tx, range, &mut affected)?;
    delete_capture_gaps(tx, range, &mut affected)?;
    delete_annotations(tx, range, now, &mut affected)?;
    crate::store::selfreg::redaction::delete_range(tx.connection, range, now)
        .map_err(|source| DeleteRangeError::Selfreg { source })?;
    let removed_titles = ConnectionSql::new(tx.connection).delete_unreferenced_titles()?;
    let removed_domains = ConnectionSql::new(tx.connection).delete_unreferenced_domains()?;
    for (source, days) in affected {
        for day in days {
            tx.effects.bump_day(tx.connection, source, day)?;
        }
    }
    tracing::debug!(
        start_utc_ms = range.start,
        end_utc_ms = range.end,
        deleted_ms,
        removed_titles,
        removed_domains,
        "deleted date range"
    );
    Ok(DeleteRangeSummary { deleted_ms })
}

pub(super) fn record_affected(
    affected: &mut BTreeMap<DataSource, BTreeSet<UtcDay>>,
    source: DataSource,
    row_range: QueryRange,
) {
    let ordered = QueryRange {
        start: row_range.start,
        end: row_range.end.max(row_range.start),
    };
    let days = UtcDays::covering(ordered);
    let entry = affected.entry(source).or_default();
    for day in days.start().0..=days.end().0 {
        entry.insert(UtcDay(day));
    }
}
