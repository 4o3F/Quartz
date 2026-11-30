//! Facts used in notification copy, read before publishing to the main thread.

use super::{Error, load_external_source, redaction};
use crate::store::schema::{domains, web_intervals};
use diesel::{
    ExpressionMethods, JoinOnDsl, OptionalExtension, QueryDsl, RunQueryDsl, SqliteConnection,
};
use quartz_protocols::{
    ctdp::PendingViolation,
    signal::{Evidence, Observation as ExternalObservation, SignalSource},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Observation {
    Domain {
        host: String,
        start_utc_ms: i64,
        end_utc_ms: i64,
    },
    External {
        name: String,
        interrupted: bool,
    },
}

pub(crate) fn read(
    connection: &mut SqliteConnection,
    pending: &PendingViolation,
) -> Result<Option<Observation>, Error> {
    if !redaction::evidence_available(
        connection,
        &pending.metadata.request_uuid,
        &pending.evidence,
    )? {
        return Ok(None);
    }
    match (&pending.evidence, &pending.metadata.source) {
        (Evidence::FactRange { first, last }, SignalSource::Monitor) => {
            let first = i64::try_from(first.get()).map_err(|_| Error::InvalidRecord)?;
            let last = i64::try_from(last.get()).map_err(|_| Error::InvalidRecord)?;
            let row = web_intervals::table
                .inner_join(domains::table.on(web_intervals::domain_id.eq(domains::id)))
                .filter(web_intervals::interval_id.between(first, last))
                .filter(web_intervals::link_status.eq(1))
                .filter(web_intervals::start_utc_ms.le(pending.metadata.context.at.get()))
                .order((web_intervals::start_utc_ms, web_intervals::id))
                .select((
                    domains::host,
                    web_intervals::start_utc_ms,
                    web_intervals::end_utc_ms,
                    web_intervals::confirmed_utc_ms,
                ))
                .first::<(String, i64, Option<i64>, Option<i64>)>(connection)
                .optional()?;
            Ok(row.and_then(|(host, start_utc_ms, end, confirmed)| {
                let end_utc_ms = end.or(confirmed)?.min(pending.metadata.context.at.get());
                (end_utc_ms > start_utc_ms).then_some(Observation::Domain {
                    host,
                    start_utc_ms,
                    end_utc_ms,
                })
            }))
        }
        (Evidence::External { observation }, SignalSource::External(id)) => {
            Ok(load_external_source(connection, id.as_str())?
                .filter(|source| source.deleted.is_none())
                .map(|source| Observation::External {
                    name: source.name,
                    interrupted: *observation == ExternalObservation::Absent,
                }))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use diesel::{Connection as _, connection::SimpleConnection as _};
    use quartz_protocols::{
        ctdp,
        signal::{FactId, RequestId, UtcMillis},
    };

    #[test]
    fn notification_facts_are_bounded_by_the_report_and_deleted_evidence_is_omitted() {
        let mut connection = SqliteConnection::establish(":memory:").expect("memory database");
        connection.batch_execute(
            "CREATE TABLE protocol_events (request_uuid TEXT, payload TEXT);
             CREATE TABLE intervals (id INTEGER PRIMARY KEY);
             CREATE TABLE domains (id INTEGER PRIMARY KEY, host TEXT);
             CREATE TABLE web_intervals (id INTEGER PRIMARY KEY, interval_id INTEGER, domain_id INTEGER, link_status INTEGER, start_utc_ms INTEGER, end_utc_ms INTEGER, confirmed_utc_ms INTEGER);
             INSERT INTO intervals VALUES (1);
             INSERT INTO domains VALUES (1, 'bilibili.com');
             INSERT INTO web_intervals VALUES (1, 1, 1, 1, 1800000, NULL, 2000000);"
        ).expect("facts");
        let request: RequestId = "10000000-0000-0000-0000-000000000001"
            .parse()
            .expect("request");
        let pending = PendingViolation {
            id: ctdp::SuspectId::new(request.clone()),
            generation: 0,
            metadata: ctdp::EventMetadata {
                object: "20000000-0000-0000-0000-000000000001"
                    .parse()
                    .expect("chain"),
                request_uuid: request,
                context: ctdp::Context {
                    at: UtcMillis::new(1935000),
                    logical_day: ctdp::LogicalDay {
                        date: "1970-01-01".into(),
                        start: UtcMillis::new(0),
                        end: UtcMillis::new(86400000),
                    },
                },
                source: SignalSource::Monitor,
                signal_at: None,
                configuration_version: 1,
            },
            evidence: Evidence::FactRange {
                first: FactId::new(1),
                last: FactId::new(1),
            },
            reason: ctdp::SuspicionReason::Reported,
        };
        assert_eq!(
            read(&mut connection, &pending).expect("observation"),
            Some(Observation::Domain {
                host: "bilibili.com".into(),
                start_utc_ms: 1800000,
                end_utc_ms: 1935000,
            })
        );
        connection.batch_execute("INSERT INTO protocol_events VALUES ('10000000-0000-0000-0000-000000000001', '{\"evidence_deleted\":true}');").expect("redaction");
        assert_eq!(read(&mut connection, &pending).expect("redacted"), None);
        connection
            .batch_execute("DELETE FROM protocol_events; DELETE FROM intervals;")
            .expect("delete facts");
        assert_eq!(
            read(&mut connection, &pending).expect("missing facts"),
            None
        );
    }
}
