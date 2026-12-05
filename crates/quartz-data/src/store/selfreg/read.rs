//! Transactional, set-based inputs for self-regulation responses.
mod evidence;
use super::{
    Error, Event, ExternalSourceRecord, HistoryEvent, HistoryProtocol, TransactionError, decode,
    notice,
};
use crate::store::{
    enums::{ProtocolEventKind, ProtocolObjectKind, SqlCode},
    rows::ProtocolEventsRow,
    schema::{external_sources, protocol_events, protocol_objects},
};
use diesel::{
    Connection as _, ExpressionMethods, NullableExpressionMethods, QueryDsl, RunQueryDsl,
    SelectableHelper, SqliteConnection,
    sql_types::{BigInt, Integer, Nullable, Text},
};
use quartz_domain::selfreg::{
    ctdp,
    notice::Observation,
    signal::{Evidence, ObjectId, RequestId, SignalSource},
};
use std::collections::BTreeMap;

/// Read-only self-regulation operations on a borrowed connection.
pub struct SelfregRead<'a> {
    pub(super) connection: &'a mut SqliteConnection,
}
impl std::fmt::Debug for SelfregRead<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelfregRead").finish_non_exhaustive()
    }
}
/// Failure acquiring or completing a storage read, or executing its caller's operation.
#[derive(Debug, snafu::Snafu)]
pub enum SelfregReadError<E> {
    #[snafu(display("query reader is busy"))]
    Unavailable,
    #[snafu(display("could not complete storage read"))]
    Storage,
    #[snafu(display("read operation failed"))]
    Operation { error: E },
}
impl super::super::ReadOnlyStore {
    /// Keeps all database lookups for one response in a committed SQLite snapshot.
    pub fn selfreg_read<T, E>(
        &mut self,
        execute: impl FnOnce(&mut SelfregRead<'_>) -> Result<T, E>,
    ) -> Result<T, SelfregReadError<E>> {
        self.connection
            .transaction(|connection| {
                execute(&mut SelfregRead { connection }).map_err(TransactionError::Operation)
            })
            .map_err(|error| match error {
                TransactionError::Operation(error) => SelfregReadError::Operation { error },
                TransactionError::Storage(_) => SelfregReadError::Storage,
            })
    }
}
impl super::super::Store {
    /// Uses the shared query reader and replaces it if transaction cleanup fails.
    pub fn read_selfreg<T, E>(
        &mut self,
        execute: impl FnOnce(&mut SelfregRead<'_>) -> Result<T, E>,
    ) -> Result<T, SelfregReadError<E>> {
        use diesel::connection::{AnsiTransactionManager, TransactionManager};
        let mut reader = self
            .take_query_reader()
            .ok_or(SelfregReadError::Unavailable)?;
        let result = reader.selfreg_read(execute);
        if AnsiTransactionManager::is_broken_transaction_manager(&mut reader.connection) {
            drop(reader);
            self.reopen_query_reader()
                .map_err(|_| SelfregReadError::Storage)?;
        } else {
            self.return_query_reader(reader);
        }
        result
    }
}
impl SelfregRead<'_> {
    pub fn load_external_source(
        &mut self,
        uuid: &str,
    ) -> Result<Option<ExternalSourceRecord>, Error> {
        super::load_external_source(self.connection, uuid)
    }
    pub fn suspect_target(&mut self, id: i64) -> Result<ctdp::JudgmentTarget, Error> {
        super::suspect_target(self.connection, id)
    }
    pub fn last_event_id(&mut self) -> Result<i64, Error> {
        super::last_event_id(self.connection)
    }
    pub fn history_page(
        &mut self,
        protocol: HistoryProtocol,
        object: Option<&str>,
        after: Option<i64>,
        limit: u32,
    ) -> Result<Vec<HistoryEvent>, Error> {
        history_page(self.connection, protocol, object, after, limit)
    }
    pub fn list_external_sources(
        &mut self,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<ExternalSourceRecord>, Error> {
        super::list_external_sources(self.connection, after, limit)
    }
}

/// A pending violation and the task bounds used in its notification summary.
pub struct PendingInput<'a> {
    pub pending: &'a ctdp::PendingViolation,
    pub task_start: Option<i64>,
    pub grace_ms: Option<u64>,
}
impl std::fmt::Debug for PendingInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingInput").finish_non_exhaustive()
    }
}
/// Stored inputs for one pending violation, without further database lookups.
pub struct PendingView {
    pub event_id: i64,
    pub available: bool,
    pub summary: quartz_schema::selfreg::FocusEventSummary,
}
impl std::fmt::Debug for PendingView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingView")
            .field("event_id", &self.event_id)
            .field("available", &self.available)
            .finish_non_exhaustive()
    }
}
/// Lookup maps shared by every chain in one response.
pub struct FocusInputs {
    pub reservations: BTreeMap<ObjectId, String>,
    pub pending: BTreeMap<(ObjectId, RequestId), PendingView>,
}
impl std::fmt::Debug for FocusInputs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FocusInputs").finish_non_exhaustive()
    }
}
#[derive(diesel::QueryableByName)]
struct EventRow {
    #[diesel(sql_type = Text)]
    object: String,
    #[diesel(sql_type = BigInt)]
    id: i64,
    #[diesel(sql_type = Text)]
    request: String,
    #[diesel(sql_type = Integer)]
    #[diesel(deserialize_as = SqlCode<ProtocolEventKind>)]
    kind: ProtocolEventKind,
    #[diesel(sql_type = Text)]
    payload: String,
}
#[derive(diesel::QueryableByName)]
struct FactRow {
    #[diesel(sql_type = BigInt)]
    item: i64,
    #[diesel(sql_type = Nullable<Text>)]
    app: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    title: Option<String>,
    #[diesel(sql_type = BigInt)]
    start: i64,
    #[diesel(sql_type = Nullable<BigInt>)]
    end: Option<i64>,
    #[diesel(sql_type = Nullable<BigInt>)]
    confirmed: Option<i64>,
}
#[derive(diesel::QueryableByName)]
struct WebRow {
    #[diesel(sql_type = BigInt)]
    item: i64,
    #[diesel(sql_type = Text)]
    host: String,
    #[diesel(sql_type = BigInt)]
    start: i64,
    #[diesel(sql_type = Nullable<BigInt>)]
    end: Option<i64>,
    #[diesel(sql_type = Nullable<BigInt>)]
    confirmed: Option<i64>,
}
#[derive(diesel::QueryableByName)]
struct CountRow {
    #[diesel(sql_type = BigInt)]
    item: i64,
    #[diesel(sql_type = BigInt)]
    count: i64,
}
#[derive(diesel::QueryableByName)]
struct SourceRow {
    #[diesel(sql_type = Text)]
    uuid: String,
    #[diesel(sql_type = Text)]
    name: String,
}
impl SelfregRead<'_> {
    /// Checks all history evidence in one set-based statement.
    pub fn evidence_availability(
        &mut self,
        evidence: &[(RequestId, Evidence)],
    ) -> Result<Vec<bool>, Error> {
        #[derive(diesel::QueryableByName)]
        struct AvailabilityRow {
            #[diesel(sql_type = BigInt)]
            item: i64,
            #[diesel(sql_type = BigInt)]
            deleted: i64,
            #[diesel(sql_type = BigInt)]
            count: i64,
        }
        let inputs: Vec<_> = evidence
            .iter()
            .map(|(request, evidence)| {
                let (kind, first, last) = match evidence {
                    Evidence::FactRange { first, last } => ("fact", first.get(), last.get()),
                    Evidence::AvailabilityRange { first, last } => {
                        ("availability", first.get(), last.get())
                    }
                    _ => ("other", 0, 0),
                };
                Ok(
                    serde_json::json!({"request": request.as_str(), "kind": kind,
                "first": first,
                "last": last}),
                )
            })
            .collect::<Result<_, Error>>()?;
        let rows = diesel::sql_query(
            "WITH inputs AS (SELECT CAST(key AS INTEGER) AS item, value FROM json_each(?)),
            deleted AS (
                SELECT p.item, MAX(CASE WHEN json_type(e.payload, '$.evidence_deleted') = 'true' THEN 1 ELSE 0 END) AS deleted
                FROM inputs p LEFT JOIN protocol_events e ON e.request_uuid = json_extract(p.value, '$.request') GROUP BY p.item
            ), counts AS (
                SELECT p.item, COUNT(i.id) AS count FROM inputs p
                LEFT JOIN intervals i ON i.id BETWEEN json_extract(p.value, '$.first') AND json_extract(p.value, '$.last')
                WHERE json_extract(p.value, '$.kind') = 'fact' GROUP BY p.item
                UNION ALL
                SELECT p.item, COUNT(i.id) AS count FROM inputs p
                LEFT JOIN availability_intervals i ON i.id BETWEEN json_extract(p.value, '$.first') AND json_extract(p.value, '$.last')
                WHERE json_extract(p.value, '$.kind') = 'availability' GROUP BY p.item
            ) SELECT p.item, d.deleted, COALESCE(c.count, 0) AS count
            FROM inputs p JOIN deleted d ON d.item = p.item LEFT JOIN counts c ON c.item = p.item ORDER BY p.item"
        ).bind::<Text, _>(serde_json::to_string(&inputs)?).load::<AvailabilityRow>(self.connection)?;
        rows.into_iter()
            .map(|row| {
                let index = usize::try_from(row.item).map_err(|_| Error::InvalidRecord)?;
                let (_, value) = evidence.get(index).ok_or(Error::InvalidRecord)?;
                Ok(row.deleted == 0
                    && match value {
                        Evidence::FactRange { first, last }
                        | Evidence::AvailabilityRange { first, last } => {
                            last.get()
                                .checked_sub(first.get())
                                .and_then(|v| v.checked_add(1))
                                == Some(row.count)
                        }
                        _ => true,
                    })
            })
            .collect()
    }
    /// Loads any number of chains and pending items in five SELECT statements.
    pub fn focus_inputs(
        &mut self,
        objects: &[&ObjectId],
        pending: &[PendingInput<'_>],
    ) -> Result<FocusInputs, Error> {
        let descriptors: Vec<_> = pending
            .iter()
            .map(|input| {
                let p = input.pending;
                let (kind, first, last) = match &p.evidence {
                    Evidence::FactRange { first, last } => ("fact", first.get(), last.get()),
                    Evidence::AvailabilityRange { first, last } => {
                        ("availability", first.get(), last.get())
                    }
                    _ => ("other", 0, 0),
                };
                Ok(
                    serde_json::json!({"request": p.metadata.request_uuid.as_str(), "kind": kind,
                "first": first,
                "last": last,
                "at": p.metadata.context.at.get()}),
                )
            })
            .collect::<Result<_, Error>>()?;
        let inputs = serde_json::to_string(&descriptors)?;
        let objects = serde_json::to_string(&objects)?;
        let events = diesel::sql_query(
            "SELECT o.uuid AS object, e.id, e.request_uuid AS request, e.kind, e.payload
            FROM protocol_events e
            JOIN protocol_objects o ON o.id = e.object_id
            WHERE e.id IN (
                SELECT MAX(r.id) FROM protocol_events r
                JOIN protocol_objects ro ON ro.id = r.object_id
                WHERE ro.uuid IN (SELECT value FROM json_each(?)) AND r.kind = ?
                GROUP BY r.object_id
            ) OR e.request_uuid IN (SELECT json_extract(value, '$.request') FROM json_each(?))
            ORDER BY e.id",
        )
        .bind::<Text, _>(objects)
        .bind::<Integer, _>(i32::from(ProtocolEventKind::ReservationMade))
        .bind::<Text, _>(&inputs)
        .load::<EventRow>(self.connection)?;
        let facts = diesel::sql_query(
            "SELECT CAST(p.key AS INTEGER) AS item, a.display_name AS app, t.text AS title, i.start_utc_ms AS start, i.end_utc_ms AS end, i.confirmed_utc_ms AS confirmed
            FROM json_each(?) p
            JOIN intervals i ON json_extract(p.value, '$.kind') = 'fact' AND i.id BETWEEN json_extract(p.value, '$.first') AND json_extract(p.value, '$.last')
            LEFT JOIN applications a ON a.id = i.app_id
            LEFT JOIN titles t ON t.id = i.title_id
            ORDER BY p.key, i.start_utc_ms",
        )
            .bind::<Text, _>(&inputs).load::<FactRow>(self.connection)?;
        let counts = diesel::sql_query(
            "SELECT CAST(p.key AS INTEGER) AS item, COUNT(i.id) AS count
            FROM json_each(?) p
            LEFT JOIN availability_intervals i ON i.id BETWEEN json_extract(p.value, '$.first') AND json_extract(p.value, '$.last')
            WHERE json_extract(p.value, '$.kind') = 'availability'
            GROUP BY p.key",
        )
            .bind::<Text, _>(&inputs).load::<CountRow>(self.connection)?;
        let web = diesel::sql_query(
            "SELECT CAST(p.key AS INTEGER) AS item, d.host, w.start_utc_ms AS start, w.end_utc_ms AS end, w.confirmed_utc_ms AS confirmed
            FROM json_each(?) p
            JOIN web_intervals w ON json_extract(p.value, '$.kind') = 'fact' AND w.interval_id BETWEEN json_extract(p.value, '$.first') AND json_extract(p.value, '$.last')
            JOIN domains d ON d.id = w.domain_id
            WHERE w.link_status = 1 AND w.start_utc_ms <= json_extract(p.value, '$.at')
            ORDER BY p.key, w.start_utc_ms, w.id",
        )
            .bind::<Text, _>(&inputs).load::<WebRow>(self.connection)?;
        let source_ids: Vec<_> = pending
            .iter()
            .filter_map(|p| match &p.pending.metadata.source {
                SignalSource::External(id) => Some(id.as_str()),
                _ => None,
            })
            .collect();
        let sources = diesel::sql_query(
            "SELECT uuid, name
            FROM external_sources
            WHERE deleted_utc_ms IS NULL AND uuid IN (SELECT value
            FROM json_each(?))",
        )
        .bind::<Text, _>(serde_json::to_string(&source_ids)?)
        .load::<SourceRow>(self.connection)?;
        let mut reservations = BTreeMap::new();
        let mut suspects = BTreeMap::new();
        let mut deleted = std::collections::BTreeSet::new();
        for e in events {
            if serde_json::from_str::<serde_json::Value>(&e.payload)?
                .get("evidence_deleted")
                .and_then(|v| v.as_bool())
                == Some(true)
            {
                deleted.insert(e.request.clone());
            }
            let object: ObjectId = e.object.parse().map_err(|_| Error::InvalidRecord)?;
            if e.kind == ProtocolEventKind::ReservationMade {
                reservations.insert(object, e.request);
            } else if [
                ProtocolEventKind::ViolationSuspected,
                ProtocolEventKind::ReservationExpired,
                ProtocolEventKind::SessionAbandoned,
            ]
            .contains(&e.kind)
            {
                suspects.entry((object, e.request)).or_insert(e.id);
            }
        }
        let mut fact_groups: BTreeMap<i64, Vec<_>> = BTreeMap::new();
        for row in facts {
            fact_groups.entry(row.item).or_default().push(row);
        }
        let mut web_groups: BTreeMap<i64, Vec<_>> = BTreeMap::new();
        for row in web {
            web_groups.entry(row.item).or_default().push(row);
        }
        let counts: BTreeMap<_, _> = counts.into_iter().map(|r| (r.item, r.count)).collect();
        let sources: BTreeMap<_, _> = sources.into_iter().map(|r| (r.uuid, r.name)).collect();
        let mut views = BTreeMap::new();
        for (index, input) in pending.iter().enumerate() {
            let p = input.pending;
            let index = i64::try_from(index).map_err(|_| Error::InvalidRecord)?;
            let facts = fact_groups.remove(&index).unwrap_or_default();
            let count = match &p.evidence {
                Evidence::FactRange { .. } => i64::try_from(facts.len()).ok(),
                Evidence::AvailabilityRange { .. } => counts.get(&index).copied(),
                _ => None,
            };
            let available = !deleted.contains(p.metadata.request_uuid.as_str())
                && match &p.evidence {
                    Evidence::FactRange { first, last }
                    | Evidence::AvailabilityRange { first, last } => {
                        last.get()
                            .checked_sub(first.get())
                            .and_then(|v| v.checked_add(1))
                            == count
                    }
                    _ => true,
                };
            let observation = if !available {
                None
            } else {
                match (&p.evidence, &p.metadata.source) {
                    (Evidence::FactRange { .. }, SignalSource::Monitor) => {
                        notice::domain_observation(
                            web_groups
                                .remove(&index)
                                .unwrap_or_default()
                                .into_iter()
                                .map(|row| (row.host, row.start, row.end, row.confirmed)),
                            p.metadata.context.at.get(),
                        )
                    }
                    (Evidence::External { observation }, SignalSource::External(id)) => {
                        sources.get(id.as_str()).map(|name| Observation::External {
                            name: name.clone(),
                            interrupted: *observation
                                == quartz_domain::selfreg::signal::Observation::Absent,
                        })
                    }
                    _ => None,
                }
            };
            let rows: Vec<_> = facts
                .into_iter()
                .filter(|r| r.start <= p.metadata.context.at.get())
                .map(|r| (r.app, r.title, r.start, r.end, r.confirmed))
                .collect();
            let summary =
                notice::summarize(p, input.task_start, input.grace_ms, observation, |start| {
                    Ok(notice::summarize_foreground(
                        p,
                        input.task_start,
                        start,
                        if available { &rows } else { &[] },
                    ))
                })?;
            let event_id = suspects
                .get(&(p.metadata.object.clone(), p.id.as_str().to_owned()))
                .copied()
                .ok_or(Error::InvalidRecord)?;
            views.insert(
                (p.metadata.object.clone(), p.metadata.request_uuid.clone()),
                PendingView {
                    event_id,
                    available,
                    summary,
                },
            );
        }
        Ok(FocusInputs {
            reservations,
            pending: views,
        })
    }
}

fn history_page(
    connection: &mut SqliteConnection,
    protocol: HistoryProtocol,
    object: Option<&str>,
    after: Option<i64>,
    limit: u32,
) -> Result<Vec<HistoryEvent>, Error> {
    let mut query = protocol_events::table
        .inner_join(protocol_objects::table)
        .filter(protocol_events::id.gt(after.unwrap_or(0)))
        .into_boxed();
    query = match protocol {
        HistoryProtocol::Focus => query.filter(
            protocol_objects::kind
                .eq_any([ProtocolObjectKind::Chain, ProtocolObjectKind::Reservation]),
        ),
        HistoryProtocol::Policy => {
            query.filter(protocol_objects::kind.eq(ProtocolObjectKind::Policy))
        }
    };
    if let Some(object) = object {
        query = query.filter(protocol_objects::uuid.eq(object));
    }
    let rows = query
        .order(protocol_events::id.asc())
        .limit(i64::from(limit))
        .select(ProtocolEventsRow::as_select())
        .load::<ProtocolEventsRow>(connection)?;
    let objects: Vec<_> = rows.iter().map(|r| r.object_id).collect();
    let last = rows.last().and_then(|r| r.id).unwrap_or(0);
    let generations = protocol_events::table
        .filter(protocol_events::object_id.eq_any(&objects))
        .filter(protocol_events::id.le(last))
        .filter(
            protocol_events::kind.eq_any(
                [
                    ProtocolEventKind::ChainReset,
                    ProtocolEventKind::HistoryRedacted,
                ]
                .map(SqlCode),
            ),
        )
        .order(protocol_events::id.asc())
        .select((
            protocol_events::object_id,
            protocol_events::id.assume_not_null(),
            protocol_events::payload,
        ))
        .load::<(i64, i64, String)>(connection)?;
    let mut resets: BTreeMap<i64, Vec<(i64, u64)>> = BTreeMap::new();
    for (object, id, payload) in generations {
        if let Event::Ctdp(ctdp::Event::ChainReset { generation, .. })
        | Event::HistoryRedacted { generation, .. } = decode(&payload)?
        {
            resets.entry(object).or_default().push((id, generation));
        }
    }
    let source_ids: Vec<_> = rows.iter().filter_map(|r| r.external_source_id).collect();
    let sources: BTreeMap<_, _> = external_sources::table
        .filter(external_sources::id.eq_any(source_ids))
        .filter(external_sources::deleted_utc_ms.is_null())
        .select((
            external_sources::id.assume_not_null(),
            external_sources::uuid,
        ))
        .load::<(i64, String)>(connection)?
        .into_iter()
        .collect();
    rows.into_iter()
        .map(|row| {
            let id = row.id.ok_or(Error::InvalidRecord)?;
            let event: Event = decode(&row.payload)?;
            if event.kind() != row.kind {
                return Err(Error::InvalidRecord);
            }
            let generation = match &event {
                Event::Rsip(event) => event.metadata().generation,
                Event::HistoryRedacted { generation, .. } => *generation,
                Event::Ctdp(_) => resets
                    .get(&row.object_id)
                    .into_iter()
                    .flatten()
                    .filter(|(reset_id, _)| *reset_id <= id)
                    .map(|(_, generation)| *generation)
                    .max()
                    .unwrap_or(0),
            };
            let source_uuid = row
                .external_source_id
                .and_then(|id| sources.get(&id).cloned());
            let kind = <&str>::from(row.kind).to_owned();
            Ok(HistoryEvent {
                id,
                event,
                kind,
                generation,
                source_uuid,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::SelfregTx;
    use super::*;
    use diesel::connection::SimpleConnection;
    use quartz_domain::selfreg::{
        common,
        signal::{FactId, Observation, UtcMillis},
    };
    use std::time::Duration;

    #[test]
    fn selfreg_batch_summaries_match_existing_evidence_and_redaction_rules() {
        let mut connection = SqliteConnection::establish(":memory:").expect("memory database");
        connection.batch_execute("CREATE TABLE protocol_objects (id INTEGER PRIMARY KEY, uuid TEXT);
            CREATE TABLE protocol_events (id INTEGER PRIMARY KEY, object_id INTEGER, request_uuid TEXT, kind INTEGER, payload TEXT);
            CREATE TABLE applications (id INTEGER PRIMARY KEY, display_name TEXT);
            CREATE TABLE titles (id INTEGER PRIMARY KEY, text TEXT);
            CREATE TABLE intervals (id INTEGER PRIMARY KEY, app_id INTEGER, title_id INTEGER, start_utc_ms INTEGER, end_utc_ms INTEGER, confirmed_utc_ms INTEGER);
            CREATE TABLE availability_intervals (id INTEGER PRIMARY KEY);
            CREATE TABLE domains (id INTEGER PRIMARY KEY, host TEXT);
            CREATE TABLE web_intervals (id INTEGER PRIMARY KEY, interval_id INTEGER, domain_id INTEGER, link_status INTEGER, start_utc_ms INTEGER, end_utc_ms INTEGER, confirmed_utc_ms INTEGER);
            CREATE TABLE external_sources (id INTEGER PRIMARY KEY, uuid TEXT, name TEXT, secret_protected BLOB, key_generation INTEGER, scopes TEXT, rate_limit TEXT, enabled INTEGER, created_utc_ms INTEGER, rotated_utc_ms INTEGER, last_seen_utc_ms INTEGER, deleted_utc_ms INTEGER);
            INSERT INTO applications VALUES (1, 'Editor');
            INSERT INTO titles VALUES (1, 'Research');
            INSERT INTO intervals VALUES (1, 1, 1, 0, 1000, 1000), (2, 1, 1, 1000, NULL, 2500);
            INSERT INTO availability_intervals VALUES (1), (2);
            INSERT INTO domains VALUES (1, 'example.com');
            INSERT INTO web_intervals VALUES (1, 1, 1, 1, 0, 800, 800), (2, 2, 1, 1, 800, NULL, 2500);
            INSERT INTO protocol_objects VALUES (1, '20000000-0000-0000-0000-000000000001');
            INSERT INTO external_sources VALUES (1, '30000000-0000-0000-0000-000000000001', 'Timer', NULL, 1, '{}', '{}', 1, 0, NULL, NULL, NULL);")
            .expect("fixture");
        let external = "30000000-0000-0000-0000-000000000001"
            .parse()
            .expect("source");
        let variants = [
            (Evidence::None, SignalSource::User),
            (
                Evidence::FactRange {
                    first: FactId::new(1),
                    last: FactId::new(2),
                },
                SignalSource::Monitor,
            ),
            (
                Evidence::FactRange {
                    first: FactId::new(1),
                    last: FactId::new(2),
                },
                SignalSource::User,
            ),
            (
                Evidence::AvailabilityRange {
                    first: FactId::new(1),
                    last: FactId::new(2),
                },
                SignalSource::Monitor,
            ),
            (
                Evidence::External {
                    observation: Observation::Duration(Duration::from_millis(1200)),
                },
                SignalSource::External(external),
            ),
            (
                Evidence::FactRange {
                    first: FactId::new(1),
                    last: FactId::new(3),
                },
                SignalSource::Monitor,
            ),
            (
                Evidence::FactRange {
                    first: FactId::new(1),
                    last: FactId::new(2),
                },
                SignalSource::Monitor,
            ),
        ];
        let object: ObjectId = "20000000-0000-0000-0000-000000000001"
            .parse()
            .expect("object");
        let mut pending = Vec::new();
        for (index, (evidence, source)) in variants.into_iter().enumerate() {
            let request: RequestId = format!("10000000-0000-0000-0000-{:012x}", index + 1)
                .parse()
                .expect("request");
            let payload = if index == 6 {
                r#"{"evidence_deleted":true}"#
            } else {
                "{}"
            };
            diesel::sql_query("INSERT INTO protocol_events (object_id, request_uuid, kind, payload) VALUES (1, ?, ?, ?)")
                .bind::<Text, _>(request.as_str()).bind::<Integer, _>(i32::from(ProtocolEventKind::ViolationSuspected)).bind::<Text, _>(payload).execute(&mut connection).expect("suspect");
            pending.push(ctdp::PendingViolation {
                id: ctdp::SuspectId::new(request.clone()),
                generation: 0,
                metadata: common::EventMetadata {
                    object: object.clone(),
                    request_uuid: request,
                    source,
                    signal_at: None,
                    configuration_version: 1,
                    context: common::Context {
                        at: UtcMillis::new(2000),
                        logical_day: common::LogicalDay {
                            date: "1970-01-01".parse().expect("day"),
                            start: UtcMillis::new(0),
                            end: UtcMillis::new(86400000),
                        },
                    },
                },
                evidence,
                reason: ctdp::SuspicionReason::Reported,
            });
        }
        let inputs: Vec<_> = pending
            .iter()
            .map(|pending| PendingInput {
                pending,
                task_start: Some(100),
                grace_ms: Some(15000),
            })
            .collect();
        let batch = SelfregRead {
            connection: &mut connection,
        }
        .focus_inputs(&[&object], &inputs)
        .expect("batch inputs");
        let evidence_inputs: Vec<_> = pending
            .iter()
            .map(|p| (p.metadata.request_uuid.clone(), p.evidence.clone()))
            .collect();
        let history_availability = SelfregRead {
            connection: &mut connection,
        }
        .evidence_availability(&evidence_inputs)
        .expect("history availability");
        for (p, history_available) in pending.iter().zip(history_availability) {
            let view = &batch.pending[&(object.clone(), p.metadata.request_uuid.clone())];
            assert_eq!(
                history_available, view.available,
                "history and focus evidence agree"
            );
            let mut writer = SelfregTx {
                connection: &mut connection,
            };
            assert_eq!(
                view.available,
                writer
                    .redaction_evidence_available(&p.metadata.request_uuid, &p.evidence)
                    .expect("availability")
            );
            assert_eq!(
                view.summary,
                writer
                    .notice_summary(p, Some(100), Some(15000))
                    .expect("existing summary")
            );
            assert_eq!(
                view.event_id,
                writer
                    .suspect_event_id(&object, p.id.as_str())
                    .expect("event id")
            );
        }
    }
}
