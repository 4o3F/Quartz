use super::{
    Error, Event, PAYLOAD_VERSION, decode, insert_event, insert_request, last_event_id,
    load_events, object_id, save_receipt,
};
use crate::store::{
    enums::{ProtocolEventKind, ProtocolObjectKind, SqlCode},
    rows::{ProtocolEventsRow, ProtocolObjectsRow, ProtocolRequestsRow},
    schema::{
        availability_intervals, intervals, protocol_events, protocol_objects, protocol_requests,
    },
};
use diesel::{
    ExpressionMethods, NullableExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl,
    SelectableHelper, SqliteConnection,
};
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::{
    ctdp, rsip,
    signal::{ObjectId, RequestId, SignalSource, UtcMillis},
};
use sha2::{Digest, Sha256};

use quartz_domain::{capture::UtcInstant, facts::QueryRange};
use std::collections::BTreeSet;

pub(crate) fn delete_range(
    connection: &mut SqliteConnection,
    range: QueryRange,
    now: UtcInstant,
) -> Result<(), Error> {
    let rows = protocol_events::table
        .filter(protocol_events::at_utc_ms.ge(range.start))
        .filter(protocol_events::at_utc_ms.lt(range.end))
        .filter(protocol_events::kind.ne(SqlCode(ProtocolEventKind::HistoryRedacted)))
        .select(ProtocolEventsRow::as_select())
        .load::<ProtocolEventsRow>(connection)?;

    let ids: BTreeSet<_> = rows.iter().filter_map(|r| r.id).collect();
    let mut objects: BTreeSet<_> = rows.iter().map(|r| r.object_id).collect();
    for row in &rows {
        let policies = match decode::<Event>(&row.payload)? {
            Event::Rsip(
                rsip::Event::PoliciesExtinguished { policies, .. }
                | rsip::Event::PolicySettled {
                    extinguished: policies,
                    ..
                },
            ) => policies,
            _ => Vec::new(),
        };
        for policy in policies {
            objects.insert(object_id(connection, &policy)?);
        }
    }
    let affected = !objects.is_empty();
    if objects.is_empty()
        && let Some(id) = protocol_objects::table
            .select(protocol_objects::id.assume_not_null())
            .first::<i64>(connection)
            .optional()?
    {
        objects.insert(id);
    }
    let requests: BTreeSet<_> = rows.iter().map(|r| r.request_uuid.as_str()).collect();
    let definitions = self::objects(connection)?;
    let receipts = protocol_requests::table
        .select(ProtocolRequestsRow::as_select())
        .load::<ProtocolRequestsRow>(connection)?;
    for row in receipts {
        let mut value: serde_json::Value = serde_json::from_str(&row.receipt)?;
        let mut changed = requests.contains(row.uuid.as_str());
        if let Some(events) = value
            .pointer_mut("/data/event_ids")
            .and_then(|v| v.as_array_mut())
        {
            events.retain(|v| {
                let removed = v.as_i64().is_some_and(|id| ids.contains(&id));
                changed |= removed;
                !removed
            });
        }
        if changed {
            value = serde_json::json!({"version": PAYLOAD_VERSION, "data": {"deleted": true}});
            diesel::update(protocol_requests::table.find(row.uuid))
                .set(protocol_requests::receipt.eq(serde_json::to_string(&value)?))
                .execute(connection)?;
        }
    }
    diesel::delete(
        protocol_events::table
            .filter(protocol_events::at_utc_ms.ge(range.start))
            .filter(protocol_events::at_utc_ms.lt(range.end))
            .filter(protocol_events::kind.ne(SqlCode(ProtocolEventKind::HistoryRedacted))),
    )
    .execute(connection)?;
    let at = now.get().as_millisecond();
    let date = now.get().to_zoned_datetime(jiff::tz::TimeZone::UTC).date();
    let start = at.div_euclid(86_400_000) * 86_400_000;
    for id in objects {
        let object: ObjectId = protocol_objects::table
            .filter(protocol_objects::id.eq(id))
            .select(protocol_objects::uuid)
            .first::<String>(connection)?
            .parse()
            .map_err(|_| Error::InvalidRecord)?;
        let bytes = serde_json::to_vec(&(
            object.as_str(),
            range.start,
            range.end,
            at,
            last_event_id(connection)?,
        ))?;
        let hash = quartz_domain::text::encode_hex(&Sha256::digest(bytes));
        let uuid: RequestId = format!(
            "{}-{}-{}-{}-{}",
            &hash[..8],
            &hash[8..12],
            &hash[12..16],
            &hash[16..20],
            &hash[20..32]
        )
        .parse()
        .map_err(|_| Error::InvalidRecord)?;
        insert_request(connection, &uuid, &hash, UtcMillis::new(at), None)?;
        let event = Event::HistoryRedacted {
            metadata: common::EventMetadata {
                object: object.clone(),
                request_uuid: uuid.clone(),
                source: SignalSource::User,
                signal_at: None,
                configuration_version: definitions
                    .iter()
                    .find(|d| d.definition.object() == &object)
                    .map_or(1, |d| d.revision),
                context: common::Context {
                    at: UtcMillis::new(at),
                    logical_day: common::LogicalDay {
                        date,
                        start: UtcMillis::new(start),
                        end: UtcMillis::new(start.saturating_add(86_400_000)),
                    },
                },
            },
            start: range.start,
            end: range.end,
            affected,
            generation: definitions
                .iter()
                .find(|d| d.definition.object() == &object)
                .map_or(0, |d| d.generation),
        };
        let event_id = insert_event(connection, &event, 0, None)?;
        let receipt = serde_json::json!({"request_uuid": uuid, "event_ids": [event_id], "state_version": event_id});
        save_receipt(connection, &uuid, &receipt)?;
    }
    Ok(())
}

pub(crate) fn contains(connection: &mut SqliteConnection, at: UtcMillis) -> Result<bool, Error> {
    for range in ranges(connection)? {
        let range = range?;
        if range.start <= at.get() && at.get() < range.end {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn ranges(
    connection: &mut SqliteConnection,
) -> Result<impl Iterator<Item = Result<QueryRange, Error>>, Error> {
    let rows = protocol_events::table
        .filter(protocol_events::kind.eq(SqlCode(ProtocolEventKind::HistoryRedacted)))
        .select(protocol_events::payload)
        .load::<String>(connection)?;
    Ok(rows.into_iter().filter_map(|row| {
        let range = || -> Result<Option<QueryRange>, Error> {
            let payload: serde_json::Value = serde_json::from_str(&row)?;
            if payload.get("subject_redaction").and_then(|v| v.as_bool()) == Some(true) {
                return Ok(None);
            }
            match decode(&row)? {
                Event::HistoryRedacted { start, end, .. } => Ok(Some(QueryRange { start, end })),
                _ => Ok(None),
            }
        };
        range().transpose()
    }))
}

pub(crate) fn evidence_exists(
    connection: &mut SqliteConnection,
    evidence: &quartz_domain::selfreg::signal::Evidence,
) -> Result<bool, Error> {
    use quartz_domain::selfreg::signal::Evidence;
    let (first, last, count) = match evidence {
        Evidence::FactRange { first, last } => (
            first.get(),
            last.get(),
            intervals::table
                .filter(intervals::id.ge(first.get()))
                .filter(intervals::id.le(last.get()))
                .count()
                .get_result::<i64>(connection)?,
        ),
        Evidence::AvailabilityRange { first, last } => (
            first.get(),
            last.get(),
            availability_intervals::table
                .filter(availability_intervals::id.ge(first.get()))
                .filter(availability_intervals::id.le(last.get()))
                .count()
                .get_result::<i64>(connection)?,
        ),
        _ => return Ok(true),
    };
    let span = last
        .checked_sub(first)
        .and_then(|value| u64::try_from(value).ok())
        .and_then(|value| value.checked_add(1));
    Ok(span == u64::try_from(count).ok())
}

#[derive(Debug)]
pub enum Definition {
    Chain(ctdp::ChainDefinition),
    Reservation(ctdp::ReservationDefinition),
    Policy(rsip::PolicyDefinition),
}
impl Definition {
    pub fn object(&self) -> &ObjectId {
        match self {
            Self::Chain(d) => &d.id,
            Self::Reservation(d) => &d.id,
            Self::Policy(d) => &d.id,
        }
    }
    pub fn is_reservation(&self) -> bool {
        matches!(self, Self::Reservation(_))
    }
}
#[derive(Debug)]
pub struct StoredDefinition {
    pub definition: Definition,
    pub created: i64,
    pub archived: bool,
    pub revision: u64,
    pub generation: u64,
}
pub(crate) fn objects(connection: &mut SqliteConnection) -> Result<Vec<StoredDefinition>, Error> {
    let mut revisions = std::collections::BTreeMap::<ObjectId, u64>::new();
    let mut generations = std::collections::BTreeMap::<ObjectId, u64>::new();
    for stored in load_events(connection)? {
        let id = stored.event.metadata().object.clone();
        let generation = match &stored.event {
            Event::Ctdp(ctdp::Event::ChainReset { generation, .. })
            | Event::HistoryRedacted { generation, .. } => *generation,
            Event::Rsip(event) => event.metadata().generation,
            _ => 0,
        };
        let current = generations.entry(id.clone()).or_default();
        *current = (*current).max(generation);
        let revision = revisions.entry(id).or_default();
        *revision = (*revision).max(stored.event.configuration_version());
    }
    protocol_objects::table
        .order(protocol_objects::id)
        .select(ProtocolObjectsRow::as_select())
        .load::<ProtocolObjectsRow>(connection)?
        .into_iter()
        .map(|row| {
            let definition = match row.kind {
                ProtocolObjectKind::Chain => Definition::Chain(serde_json::from_str(&row.config)?),
                ProtocolObjectKind::Reservation => {
                    Definition::Reservation(serde_json::from_str(&row.config)?)
                }
                ProtocolObjectKind::Policy => {
                    Definition::Policy(serde_json::from_str(&row.config)?)
                }
            };
            let revision = revisions.get(definition.object()).copied().unwrap_or(1);
            let generation = generations.get(definition.object()).copied().unwrap_or(0);
            Ok(StoredDefinition {
                revision,
                generation,
                definition,
                created: row.created_utc_ms,
                archived: row.archived != 0,
            })
        })
        .collect()
}

pub(crate) fn redact_evidence(
    connection: &mut SqliteConnection,
    range: QueryRange,
) -> Result<(), Error> {
    use diesel::BoolExpressionMethods;
    let rows = protocol_events::table
        .filter(protocol_events::kind.eq(SqlCode(ProtocolEventKind::ViolationSuspected)))
        .filter(protocol_events::evidence_deleted.eq(0))
        .select(ProtocolEventsRow::as_select())
        .load::<ProtocolEventsRow>(connection)?;
    for row in rows {
        let event: Event = decode(&row.payload)?;
        let evidence = match event {
            Event::Ctdp(ctdp::Event::ViolationSuspected { evidence, .. }) => evidence,
            _ => continue,
        };
        let overlaps = match evidence {
            quartz_domain::selfreg::signal::Evidence::FactRange { first, last } => {
                intervals::table
                    .filter(intervals::id.ge(first.get()))
                    .filter(intervals::id.le(last.get()))
                    .filter(intervals::start_utc_ms.lt(range.end))
                    .filter(
                        intervals::end_utc_ms
                            .gt(range.start)
                            .or(intervals::end_utc_ms.is_null()),
                    )
                    .count()
                    .get_result::<i64>(connection)?
                    > 0
            }
            quartz_domain::selfreg::signal::Evidence::AvailabilityRange { first, last } => {
                availability_intervals::table
                    .filter(availability_intervals::id.ge(first.get()))
                    .filter(availability_intervals::id.le(last.get()))
                    .filter(availability_intervals::start_utc_ms.lt(range.end))
                    .filter(
                        availability_intervals::end_utc_ms
                            .gt(range.start)
                            .or(availability_intervals::end_utc_ms.is_null()),
                    )
                    .count()
                    .get_result::<i64>(connection)?
                    > 0
            }
            _ => false,
        };
        if overlaps {
            diesel::update(protocol_events::table.filter(protocol_events::id.eq(row.id)))
                .set(protocol_events::evidence_deleted.eq(1))
                .execute(connection)?;
        }
    }
    Ok(())
}

pub(crate) fn evidence_available(
    connection: &mut SqliteConnection,
    request: &RequestId,
    evidence: &quartz_domain::selfreg::signal::Evidence,
) -> Result<bool, Error> {
    let deleted = diesel::select(diesel::dsl::exists(
        protocol_events::table
            .filter(protocol_events::request_uuid.eq(request.as_str()))
            .filter(protocol_events::evidence_deleted.eq(1))
            .select(protocol_events::evidence_deleted),
    ))
    .get_result::<bool>(connection)?;
    if deleted {
        return Ok(false);
    }
    evidence_exists(connection, evidence)
}

/// Redacts evidence referencing selected facts while retaining protocol state transitions.
pub(crate) fn redact_subject_evidence(
    connection: &mut SqliteConnection,
    facts: &BTreeSet<i64>,
    range: QueryRange,
    now: UtcInstant,
) -> Result<(), Error> {
    let mut affected = std::collections::BTreeMap::new();
    for row in protocol_events::table
        .filter(
            protocol_events::kind.eq_any(
                [
                    ProtocolEventKind::ViolationSuspected,
                    ProtocolEventKind::EvidenceRecorded,
                ]
                .map(SqlCode),
            ),
        )
        .select(ProtocolEventsRow::as_select())
        .load::<ProtocolEventsRow>(connection)?
    {
        let event: Event = decode(&row.payload)?;
        let evidence = match &event {
            Event::Ctdp(ctdp::Event::ViolationSuspected { evidence, .. })
            | Event::Rsip(rsip::Event::EvidenceRecorded { evidence, .. }) => evidence,
            _ => continue,
        };
        let quartz_domain::selfreg::signal::Evidence::FactRange { first, last } = evidence else {
            continue;
        };
        if !facts
            .iter()
            .any(|id| first.get() <= *id && *id <= last.get())
        {
            continue;
        }
        diesel::update(protocol_events::table.filter(protocol_events::id.eq(row.id)))
            .set(protocol_events::evidence_deleted.eq(1))
            .execute(connection)?;
        affected.insert(
            event.metadata().object.clone(),
            event.configuration_version(),
        );
    }
    let definitions = objects(connection)?;
    for (index, (object, configuration_version)) in affected.into_iter().enumerate() {
        let hash = quartz_domain::text::encode_hex(&Sha256::digest(serde_json::to_vec(&(
            object.as_str(),
            range.start,
            range.end,
            now.get().as_millisecond(),
            last_event_id(connection)?,
        ))?));
        let uuid: RequestId = format!(
            "{}-{}-{}-{}-{}",
            &hash[..8],
            &hash[8..12],
            &hash[12..16],
            &hash[16..20],
            &hash[20..32]
        )
        .parse()
        .map_err(|_| Error::InvalidRecord)?;
        let at = now.get().as_millisecond();
        let day_start = at.div_euclid(86_400_000) * 86_400_000;
        let context = common::Context {
            at: UtcMillis::new(at),
            logical_day: common::LogicalDay {
                date: now.get().to_zoned_datetime(jiff::tz::TimeZone::UTC).date(),
                start: UtcMillis::new(day_start),
                end: UtcMillis::new(day_start.saturating_add(86_400_000)),
            },
        };
        let generation = definitions
            .iter()
            .find(|d| d.definition.object() == &object)
            .map_or(0, |d| d.generation);
        insert_request(connection, &uuid, &hash, context.at, None)?;
        let metadata = common::EventMetadata {
            object,
            request_uuid: uuid.clone(),
            source: SignalSource::User,
            signal_at: None,
            configuration_version,
            context,
        };
        let marker = Event::HistoryRedacted {
            metadata,
            start: range.start,
            end: range.end,
            affected: false,
            generation,
        };
        let id = insert_event(connection, &marker, index, None)?;
        let payload = protocol_events::table
            .filter(protocol_events::id.eq(id))
            .select(protocol_events::payload)
            .first::<String>(connection)?;
        let mut payload: serde_json::Value = serde_json::from_str(&payload)?;
        payload["subject_redaction"] = true.into();
        diesel::update(protocol_events::table.filter(protocol_events::id.eq(id)))
            .set(protocol_events::payload.eq(serde_json::to_string(&payload)?))
            .execute(connection)?;
        save_receipt(
            connection,
            &uuid,
            &serde_json::json!({"request_uuid": uuid, "event_ids": [id], "state_version": id}),
        )?;
    }
    Ok(())
}
