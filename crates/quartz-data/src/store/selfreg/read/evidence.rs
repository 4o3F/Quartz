//! Set-based adjudication duration and source lookups on the self-regulation reader.
use super::{BigInt, Error, Nullable, SelfregRead, SignalSource, external_sources};
use diesel::{ExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl};
use quartz_protocol::{
    self as wire,
    selfreg::{FocusEvidence, FocusEvidenceSource, SelfregEvidenceView},
};

#[derive(diesel::QueryableByName)]
struct Totals {
    #[diesel(sql_type = BigInt)]
    count: i64,
    #[diesel(sql_type = BigInt)]
    duration: i64,
    #[diesel(sql_type = Nullable<BigInt>)]
    start: Option<i64>,
    #[diesel(sql_type = Nullable<BigInt>)]
    end: Option<i64>,
}
impl SelfregRead<'_> {
    /// Aggregates the selected fact IDs with the daily raw-fact overlap rules.
    pub fn adjudication_evidence(
        &mut self,
        pending: &wire::selfreg::FocusPendingSuspect,
        source: &SignalSource,
        day: crate::query::input::QueryRange,
    ) -> Result<(FocusEvidence, Option<(i64, i64)>), Error> {
        let source = match source {
            SignalSource::Monitor => FocusEvidenceSource::Monitor,
            SignalSource::External(id) => {
                let name = external_sources::table
                    .filter(external_sources::uuid.eq(id.as_str()))
                    .filter(external_sources::deleted_utc_ms.is_null())
                    .select(external_sources::name)
                    .first::<String>(self.connection)
                    .optional()?;
                FocusEvidenceSource::External { name }
            }
            _ => FocusEvidenceSource::User,
        };
        let mut evidence = FocusEvidence {
            title: None,
            document: None,
            application_identity: None,
            category: None,
            application: None,
            domain: None,
            duration_ms: 0,
            source,
            deleted: matches!(pending.evidence, SelfregEvidenceView::Deleted),
            incomplete: false,
        };
        let mut bounds = None;
        match &pending.evidence {
            SelfregEvidenceView::Facts {
                fact_kind,
                first,
                last,
            } => {
                let table = match fact_kind {
                    wire::selfreg::SelfregFactKind::Foreground => "intervals",
                    wire::selfreg::SelfregFactKind::Availability => "availability_intervals",
                };
                // Both table names are fixed above; all request values remain bound parameters.
                let sql = format!(
                    "WITH spans AS (
                    SELECT start_utc_ms AS start, COALESCE(end_utc_ms, confirmed_utc_ms) AS end
                    FROM {table} WHERE id BETWEEN ? AND ? AND start_utc_ms < ?
                    AND ((end_utc_ms IS NOT NULL AND end_utc_ms > ? AND start_utc_ms >= ?)
                        OR (end_utc_ms IS NULL AND confirmed_utc_ms > ?))
                ) SELECT COUNT(*) AS count, COALESCE(SUM(end - start), 0) AS duration,
                    MIN(start) AS start, MAX(end) AS end FROM spans WHERE end > start"
                );
                let totals = diesel::sql_query(sql)
                    .bind::<BigInt, _>(first.get())
                    .bind::<BigInt, _>(last.get())
                    .bind::<BigInt, _>(day.end)
                    .bind::<BigInt, _>(day.start)
                    .bind::<BigInt, _>(day.start.saturating_sub(86_400_000))
                    .bind::<BigInt, _>(day.start)
                    .get_result::<Totals>(self.connection)?;
                evidence.deleted = totals.count == 0;
                evidence.incomplete = Some(totals.count)
                    != last
                        .get()
                        .checked_sub(first.get())
                        .and_then(|n| n.checked_add(1));
                evidence.duration_ms =
                    u64::try_from(totals.duration).map_err(|_| Error::InvalidRecord)?;
                if *fact_kind == wire::selfreg::SelfregFactKind::Foreground {
                    bounds = totals.start.zip(totals.end);
                }
            }
            SelfregEvidenceView::External {
                observation: wire::selfreg::ExternalObservationView::Duration { duration_ms },
                ..
            } => evidence.duration_ms = *duration_ms,
            _ => {}
        }
        Ok((evidence, bounds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use diesel::{Connection, SqliteConnection, connection::SimpleConnection};

    fn pending(evidence: SelfregEvidenceView) -> wire::selfreg::FocusPendingSuspect {
        wire::selfreg::FocusPendingSuspect {
            summary: None,
            target: wire::selfreg::FocusSuspectRefView {
                object: "00000000-0000-4000-8000-000000000001"
                    .parse()
                    .expect("object"),
                generation: wire::selfreg::ChainGeneration(2),
                event_id: wire::selfreg::SelfregEventId(7),
            },
            evidence,
            at: 100,
        }
    }
    #[test]
    fn selfreg_adjudication_totals_preserve_raw_endpoints_gaps_and_sources() {
        let mut connection = SqliteConnection::establish(":memory:").expect("database");
        connection.batch_execute("CREATE TABLE intervals (id INTEGER PRIMARY KEY, start_utc_ms INTEGER, end_utc_ms INTEGER, confirmed_utc_ms INTEGER);
            CREATE TABLE availability_intervals (id INTEGER PRIMARY KEY, start_utc_ms INTEGER, end_utc_ms INTEGER, confirmed_utc_ms INTEGER);
            CREATE TABLE external_sources (uuid TEXT, name TEXT, deleted_utc_ms INTEGER);
            INSERT INTO intervals VALUES (1,-100,100,NULL),(2,100,NULL,400),(3,400,400,NULL),(4,500,700,NULL),(5,-90000000,50,NULL);
            INSERT INTO availability_intervals VALUES (1,0,200,NULL),(2,200,NULL,450);
            INSERT INTO external_sources VALUES ('30000000-0000-0000-0000-000000000001','Timer',NULL);")
            .expect("fixture");
        let mut read = SelfregRead {
            connection: &mut connection,
        };
        let day = crate::query::input::QueryRange { start: 0, end: 600 };
        for (kind, first, last, duration, deleted, incomplete, bounds) in [
            (
                wire::selfreg::SelfregFactKind::Foreground,
                1,
                2,
                500,
                false,
                false,
                Some((-100, 400)),
            ),
            (
                wire::selfreg::SelfregFactKind::Foreground,
                1,
                4,
                700,
                false,
                true,
                Some((-100, 700)),
            ),
            (
                wire::selfreg::SelfregFactKind::Foreground,
                8,
                9,
                0,
                true,
                true,
                None,
            ),
            (
                wire::selfreg::SelfregFactKind::Foreground,
                5,
                5,
                0,
                true,
                true,
                None,
            ),
            (
                wire::selfreg::SelfregFactKind::Availability,
                1,
                2,
                450,
                false,
                false,
                None,
            ),
        ] {
            let (result, actual_bounds) = read
                .adjudication_evidence(
                    &pending(SelfregEvidenceView::Facts {
                        fact_kind: kind,
                        first: quartz_domain::facts::FactId(first),
                        last: quartz_domain::facts::FactId(last),
                    }),
                    &SignalSource::Monitor,
                    day,
                )
                .expect("aggregate");
            assert_eq!(
                (
                    result.duration_ms,
                    result.deleted,
                    result.incomplete,
                    actual_bounds
                ),
                (duration, deleted, incomplete, bounds)
            );
            assert_eq!(result.source, FocusEvidenceSource::Monitor);
        }
        for (value, expected_duration, expected_deleted) in [
            (SelfregEvidenceView::None, 0, false),
            (SelfregEvidenceView::Deleted, 0, true),
            (
                SelfregEvidenceView::External {
                    source_id: "30000000-0000-0000-0000-000000000001"
                        .parse()
                        .expect("source"),
                    observation: wire::selfreg::ExternalObservationView::Duration {
                        duration_ms: 1200,
                    },
                },
                1200,
                false,
            ),
        ] {
            let (result, bounds) = read
                .adjudication_evidence(
                    &pending(value),
                    &SignalSource::External(
                        "30000000-0000-0000-0000-000000000001"
                            .parse()
                            .expect("source"),
                    ),
                    day,
                )
                .expect("external");
            assert_eq!(
                (
                    result.duration_ms,
                    result.deleted,
                    result.incomplete,
                    bounds
                ),
                (expected_duration, expected_deleted, false, None)
            );
            assert_eq!(
                result.source,
                FocusEvidenceSource::External {
                    name: Some("Timer".into())
                }
            );
            assert!(!format!("{result:?}").contains("Timer"));
        }
        diesel::sql_query("UPDATE external_sources SET deleted_utc_ms = 1")
            .execute(read.connection)
            .expect("delete source");
        let (result, _) = read
            .adjudication_evidence(
                &pending(SelfregEvidenceView::Deleted),
                &SignalSource::External(
                    "30000000-0000-0000-0000-000000000001"
                        .parse()
                        .expect("source"),
                ),
                day,
            )
            .expect("deleted source");
        assert_eq!(result.source, FocusEvidenceSource::External { name: None });
    }
}
