//! Facts used in notification copy, read before publishing to the main thread.

use super::{Error, SelfregTx, load_external_source, redaction};
#[cfg(test)]
use crate::store::schema::{applications, intervals, titles};
use crate::store::schema::{domains, web_intervals};
use diesel::{ExpressionMethods, JoinOnDsl, QueryDsl, RunQueryDsl};
#[cfg(test)]
use diesel::{NullableExpressionMethods, SqliteConnection};
use quartz_domain::selfreg::{
    ctdp::PendingViolation,
    signal::{Evidence, Observation as ExternalObservation, SignalSource},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Observation {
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

impl SelfregTx<'_> {
    /// Reads the bounded, redaction-aware evidence used by notifications.
    pub fn notice_read(
        &mut self,
        pending: &PendingViolation,
    ) -> Result<Option<Observation>, Error> {
        let connection = &mut *self.connection;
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
                let rows = web_intervals::table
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
                    .load::<(String, i64, Option<i64>, Option<i64>)>(connection)?;
                Ok(domain_observation(rows, pending.metadata.context.at.get()))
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
    /// Reference query path used to check batch summary equivalence.
    pub fn notice_summary(
        &mut self,
        pending: &PendingViolation,
        task_start: Option<i64>,
        grace_ms: Option<u64>,
    ) -> Result<quartz_protocol::selfreg::FocusEventSummary, Error> {
        let observation = self.notice_read(pending)?;
        summarize(pending, task_start, grace_ms, observation, |start| {
            foreground_summary(self.connection, pending, task_start, start)
        })
    }
}

pub(super) fn domain_observation(
    rows: impl IntoIterator<Item = (String, i64, Option<i64>, Option<i64>)>,
    at: i64,
) -> Option<Observation> {
    let mut observation = None;
    for (host, start, end, confirmed) in rows {
        let Some(end) = end
            .or(confirmed)
            .map(|end| end.min(at))
            .filter(|end| *end > start)
        else {
            continue;
        };
        match &mut observation {
            Some(Observation::Domain {
                host: current,
                end_utc_ms,
                ..
            }) if *current == host && start <= *end_utc_ms => {
                *end_utc_ms = (*end_utc_ms).max(end);
            }
            Some(_) => break,
            None => {
                observation = Some(Observation::Domain {
                    host,
                    start_utc_ms: start,
                    end_utc_ms: end,
                })
            }
        }
    }
    observation
}

type ForegroundRow = (
    Option<String>,
    Option<String>,
    i64,
    Option<i64>,
    Option<i64>,
);
type ForegroundSummary = (
    Option<quartz_protocol::selfreg::FocusEventTrigger>,
    Option<u64>,
);

pub(super) fn summarize(
    pending: &PendingViolation,
    task_start: Option<i64>,
    grace_ms: Option<u64>,
    observation: Option<Observation>,
    foreground: impl FnOnce(&mut i64) -> Result<ForegroundSummary, Error>,
) -> Result<quartz_protocol::selfreg::FocusEventSummary, Error> {
    use quartz_protocol::selfreg::FocusEventTrigger;
    let mut start = pending
        .metadata
        .signal_at
        .unwrap_or(pending.metadata.context.at)
        .get();
    let (trigger, observed_ms) = match observation {
        Some(Observation::Domain {
            host,
            start_utc_ms,
            end_utc_ms,
        }) => {
            start = start_utc_ms.max(task_start.unwrap_or(start_utc_ms));
            (
                Some(FocusEventTrigger::Domain { host }),
                u64::try_from(end_utc_ms.saturating_sub(start)).ok(),
            )
        }
        Some(Observation::External { name, .. }) => {
            let duration = match &pending.evidence {
                Evidence::External {
                    observation: ExternalObservation::Duration(duration),
                } => u64::try_from(duration.as_millis()).ok(),
                _ => None,
            };
            (Some(FocusEventTrigger::External { name }), duration)
        }
        None => foreground(&mut start)?,
    };
    Ok(quartz_protocol::selfreg::FocusEventSummary {
        task_elapsed_minute: task_start
            .and_then(|task_start| u64::try_from(start.checked_sub(task_start)?).ok())
            .map(|elapsed| elapsed / 60_000 + 1),
        trigger,
        observed_ms,
        grace_ms,
    })
}

#[cfg(test)]
fn foreground_summary(
    connection: &mut SqliteConnection,
    pending: &PendingViolation,
    task_start: Option<i64>,
    start: &mut i64,
) -> Result<
    (
        Option<quartz_protocol::selfreg::FocusEventTrigger>,
        Option<u64>,
    ),
    Error,
> {
    if !redaction::evidence_available(
        connection,
        &pending.metadata.request_uuid,
        &pending.evidence,
    )? {
        return Ok((None, None));
    }
    let Evidence::FactRange { first, last } = &pending.evidence else {
        return Ok((None, None));
    };
    let rows = intervals::table
        .left_join(applications::table.on(intervals::app_id.eq(applications::id)))
        .left_join(titles::table.on(intervals::title_id.eq(titles::id)))
        .filter(intervals::id.between(
            i64::try_from(first.get()).map_err(|_| Error::InvalidRecord)?,
            i64::try_from(last.get()).map_err(|_| Error::InvalidRecord)?,
        ))
        .filter(intervals::start_utc_ms.le(pending.metadata.context.at.get()))
        .order(intervals::start_utc_ms)
        .select((
            applications::display_name.nullable(),
            titles::text.nullable(),
            intervals::start_utc_ms,
            intervals::end_utc_ms,
            intervals::confirmed_utc_ms,
        ))
        .load::<(
            Option<String>,
            Option<String>,
            i64,
            Option<i64>,
            Option<i64>,
        )>(connection)?;
    Ok(summarize_foreground(pending, task_start, start, &rows))
}

pub(super) fn summarize_foreground(
    pending: &PendingViolation,
    task_start: Option<i64>,
    start: &mut i64,
    rows: &[ForegroundRow],
) -> ForegroundSummary {
    use quartz_protocol::selfreg::FocusEventTrigger;
    let Some((app, title, first_start, _, _)) = rows.first() else {
        return (None, None);
    };
    *start = (*first_start).max(task_start.unwrap_or(*first_start));
    let duration = rows
        .iter()
        .take_while(|(current_app, current_title, ..)| {
            current_app == app && (app.is_some() || current_title == title)
        })
        .filter_map(|(_, _, from, end, confirmed)| {
            let end = end.or(*confirmed)?.min(pending.metadata.context.at.get());
            u64::try_from(end.saturating_sub((*from).max(*start))).ok()
        })
        .fold(0, u64::saturating_add);
    let trigger = app
        .as_ref()
        .map(|name| FocusEventTrigger::Application { name: name.clone() })
        .or_else(|| {
            title.as_ref().map(|title| FocusEventTrigger::Title {
                title: title.clone(),
            })
        });
    (trigger, (duration > 0).then_some(duration))
}

#[cfg(test)]
mod tests {
    use super::*;
    use diesel::{Connection as _, connection::SimpleConnection as _};
    use quartz_domain::selfreg::common;
    use quartz_domain::selfreg::{
        ctdp,
        signal::{FactId, RequestId, UtcMillis},
    };

    fn pending() -> PendingViolation {
        let request: RequestId = "10000000-0000-0000-0000-000000000001"
            .parse()
            .expect("request");
        PendingViolation {
            id: ctdp::SuspectId::new(request.clone()),
            generation: 0,
            metadata: common::EventMetadata {
                object: "20000000-0000-0000-0000-000000000001"
                    .parse()
                    .expect("chain"),
                request_uuid: request,
                context: common::Context {
                    at: UtcMillis::new(1935000),
                    logical_day: common::LogicalDay {
                        date: "1970-01-01".parse().expect("logical date"),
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
        }
    }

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
        let pending = pending();
        assert_eq!(
            SelfregTx {
                connection: &mut connection
            }
            .notice_read(&pending)
            .expect("observation"),
            Some(Observation::Domain {
                host: "bilibili.com".into(),
                start_utc_ms: 1800000,
                end_utc_ms: 1935000,
            })
        );
        let event_summary = SelfregTx {
            connection: &mut connection,
        }
        .notice_summary(&pending, Some(0), Some(15_000))
        .expect("summary");
        assert_eq!(event_summary.task_elapsed_minute, Some(31));
        assert_eq!(event_summary.observed_ms, Some(135_000));
        assert_eq!(event_summary.grace_ms, Some(15_000));
        assert_eq!(
            event_summary.trigger,
            Some(quartz_protocol::selfreg::FocusEventTrigger::Domain {
                host: "bilibili.com".into()
            })
        );
        connection.batch_execute("INSERT INTO protocol_events VALUES ('10000000-0000-0000-0000-000000000001', '{\"evidence_deleted\":true}');").expect("redaction");
        assert_eq!(
            SelfregTx {
                connection: &mut connection
            }
            .notice_read(&pending)
            .expect("redacted"),
            None
        );
        let redacted = SelfregTx {
            connection: &mut connection,
        }
        .notice_summary(&pending, Some(0), Some(15_000))
        .expect("redacted summary");
        assert!(redacted.trigger.is_none());
        assert!(redacted.observed_ms.is_none());
        connection
            .batch_execute("DELETE FROM protocol_events; DELETE FROM intervals;")
            .expect("delete facts");
        assert_eq!(
            SelfregTx {
                connection: &mut connection
            }
            .notice_read(&pending)
            .expect("missing facts"),
            None
        );
    }
    #[test]
    fn foreground_event_summary_uses_the_observed_application_or_title() {
        let mut connection = SqliteConnection::establish(":memory:").expect("memory database");
        connection.batch_execute(
            "CREATE TABLE protocol_events (request_uuid TEXT, payload TEXT);
             CREATE TABLE intervals (id INTEGER PRIMARY KEY, app_id INTEGER, title_id INTEGER, start_utc_ms INTEGER, end_utc_ms INTEGER, confirmed_utc_ms INTEGER);
             CREATE TABLE applications (id INTEGER PRIMARY KEY, display_name TEXT);
             CREATE TABLE titles (id INTEGER PRIMARY KEY, text TEXT);
             CREATE TABLE domains (id INTEGER PRIMARY KEY, host TEXT);
             CREATE TABLE web_intervals (id INTEGER PRIMARY KEY, interval_id INTEGER, domain_id INTEGER, link_status INTEGER, start_utc_ms INTEGER, end_utc_ms INTEGER, confirmed_utc_ms INTEGER);
             INSERT INTO applications VALUES (1, 'Editor');
             INSERT INTO titles VALUES (1, 'Research');
             INSERT INTO intervals VALUES (1, 1, 1, 1800000, 2000000, NULL);"
        ).expect("foreground facts");
        let pending = pending();
        let observed = SelfregTx {
            connection: &mut connection,
        }
        .notice_summary(&pending, Some(0), Some(15_000))
        .expect("application summary");
        assert_eq!(observed.task_elapsed_minute, Some(31));
        assert_eq!(observed.observed_ms, Some(135_000));
        assert_eq!(
            observed.trigger,
            Some(quartz_protocol::selfreg::FocusEventTrigger::Application {
                name: "Editor".into()
            })
        );
        connection
            .batch_execute("UPDATE intervals SET app_id = NULL")
            .expect("unavailable application");
        let observed = SelfregTx {
            connection: &mut connection,
        }
        .notice_summary(&pending, Some(0), Some(15_000))
        .expect("title summary");
        assert_eq!(
            observed.trigger,
            Some(quartz_protocol::selfreg::FocusEventTrigger::Title {
                title: "Research".into()
            })
        );
        let bounded = SelfregTx {
            connection: &mut connection,
        }
        .notice_summary(&pending, Some(1_900_000), Some(15_000))
        .expect("task bound");
        assert_eq!(bounded.task_elapsed_minute, Some(1));
        assert_eq!(bounded.observed_ms, Some(35_000));
        let missing_start = SelfregTx {
            connection: &mut connection,
        }
        .notice_summary(&pending, None, Some(15_000))
        .expect("missing start");
        assert!(missing_start.task_elapsed_minute.is_none());
    }
    #[test]
    fn event_minute_uses_the_source_timestamp_when_delivery_is_delayed() {
        let mut connection = SqliteConnection::establish(":memory:").expect("memory database");
        connection
            .batch_execute("CREATE TABLE protocol_events (request_uuid TEXT, payload TEXT);")
            .expect("event metadata");
        let mut pending = pending();
        pending.evidence = Evidence::None;
        pending.metadata.signal_at = Some(UtcMillis::new(1_800_000));
        let summary = SelfregTx {
            connection: &mut connection,
        }
        .notice_summary(&pending, Some(0), Some(15_000))
        .expect("source time");
        assert_eq!(summary.task_elapsed_minute, Some(31));
        assert!(summary.trigger.is_none());
    }
}
