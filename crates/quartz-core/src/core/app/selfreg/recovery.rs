use super::*;
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::signal::UtcMillis;
use quartz_domain::{capture::UtcInstant, selfreg::rsip};
use quartz_protocol::Uuid;
use std::collections::BTreeSet;
use storage::redaction::{Definition, StoredDefinition};

fn context(at: i64) -> Result<common::Context, Error> {
    let stamp = UtcInstant::try_from(at).map_err(|_| Error::Storage {
        source: storage::Error::InvalidRecord,
    })?;
    let start = at.div_euclid(86_400_000) * 86_400_000;
    Ok(common::Context {
        at: UtcMillis::new(at),
        logical_day: common::LogicalDay {
            date: stamp
                .get()
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .date(),
            start: UtcMillis::new(start),
            end: UtcMillis::new(start.saturating_add(86_400_000)),
        },
    })
}
fn bootstrap(snapshot: &mut Snapshot, row: &StoredDefinition) -> Result<(), Error> {
    let ctx = context(row.created)?;
    let request = RequestId::from(Uuid::from(row.definition.object().clone()));
    match &row.definition {
        Definition::Reservation(definition) => snapshot
            .ctdp
            .restore_reservation_definition(
                definition.clone(),
                1,
                0,
                ctdp::DefinitionStatus::Active,
            )
            .map_err(|source| Error::Ctdp { source })?,
        Definition::Chain(definition) => {
            let events = ctdp::decide(
                &snapshot.ctdp,
                &ctdp::Command::User(ctdp::UserCommand {
                    request_uuid: request,
                    action: ctdp::UserAction::CreateChain(definition.clone()),
                }),
                &ctx,
            )
            .map_err(|source| Error::Ctdp { source })?;
            for event in events {
                snapshot.ctdp =
                    ctdp::apply(&snapshot.ctdp, &event).map_err(|source| Error::Ctdp { source })?;
            }
        }
        Definition::Policy(definition) => {
            let events = rsip::decide(
                &snapshot.rsip,
                &rsip::Command::User(rsip::UserCommand {
                    base_version: snapshot.rsip.version(),
                    request_uuid: request,
                    action: rsip::UserAction::Create(definition.clone()),
                }),
                &common::Context {
                    at: ctx.at,
                    logical_day: common::LogicalDay {
                        date: ctx.logical_day.date,
                        start: ctx.logical_day.start,
                        end: ctx.logical_day.end,
                    },
                },
            )
            .map_err(|source| Error::Rsip { source })?;
            for event in events {
                snapshot.rsip =
                    rsip::apply(&snapshot.rsip, &event).map_err(|source| Error::Rsip { source })?;
            }
        }
    }
    Ok(())
}
pub(super) fn replay(
    connection: &mut storage::SelfregTx<'_>,
    mut events: Vec<storage::StoredEvent>,
) -> Result<Snapshot, Error> {
    events.sort_by_key(|e| e.id);
    let partial = events
        .iter()
        .any(|e| matches!(e.event, Event::HistoryRedacted { affected: true, .. }));
    let mut snapshot = Snapshot {
        replay_version: REPLAY_VERSION,
        ..Default::default()
    };
    let created: BTreeSet<_> = events
        .iter()
        .filter_map(|e| match &e.event {
            Event::Ctdp(
                ctdp::Event::ChainCreated { metadata, .. }
                | ctdp::Event::ReservationCreated { metadata, .. },
            ) => Some(metadata.object.clone()),
            Event::Rsip(
                rsip::Event::PolicyCreated { metadata, .. }
                | rsip::Event::PolicyGroupCreated { metadata, .. },
            ) => Some(metadata.common.object.clone()),
            _ => None,
        })
        .collect();
    let rows = if partial {
        connection.redaction_objects()?
    } else {
        Vec::new()
    };
    for row in rows.iter().filter(|r| !r.definition.is_reservation()) {
        let object = row.definition.object().clone();
        if !created.contains(&object) {
            bootstrap(&mut snapshot, row)?;
            snapshot.incomplete.insert(object);
        }
    }
    let mut reservations = BTreeSet::new();
    for stored in events {
        let object = stored.event.metadata().object.clone();
        if partial {
            for row in rows
                .iter()
                .filter(|r| r.definition.is_reservation() && r.definition.object() == &object)
            {
                if !created.contains(&object) && !reservations.contains(&object) {
                    bootstrap(&mut snapshot, row)?;
                    reservations.insert(object.clone());
                    snapshot.incomplete.insert(object.clone());
                }
            }
        }
        let event = match stored.event {
            Event::Rsip(event) if partial => {
                let mut value = serde_json::to_value(event)?;
                value["metadata"]["state_version"] =
                    serde_json::json!(snapshot.rsip.version().saturating_add(1));
                Event::Rsip(serde_json::from_value(value)?)
            }
            event => event,
        };
        match snapshot.apply(&[event]) {
            Ok(updated) => snapshot = updated,
            Err(_) if partial => {
                snapshot.incomplete.insert(object);
            }
            Err(error) => return Err(error),
        }
        snapshot.last_event_id = stored.id;
    }
    for row in rows.iter().filter(|r| r.definition.is_reservation()) {
        let object = row.definition.object().clone();
        if !created.contains(&object) && !reservations.contains(&object) {
            bootstrap(&mut snapshot, row)?;
            snapshot.incomplete.insert(object);
        }
    }
    for row in &rows {
        let status = if row.archived {
            ctdp::DefinitionStatus::Archived
        } else {
            ctdp::DefinitionStatus::Active
        };
        match &row.definition {
            Definition::Chain(definition) => snapshot
                .ctdp
                .restore_chain_definition(definition.clone(), row.revision, row.generation, status)
                .map_err(|source| Error::Ctdp { source })?,
            Definition::Reservation(definition) => snapshot
                .ctdp
                .restore_reservation_definition(
                    definition.clone(),
                    row.revision,
                    row.generation,
                    status,
                )
                .map_err(|source| Error::Ctdp { source })?,
            Definition::Policy(definition) => snapshot
                .rsip
                .restore_definition(
                    definition.clone(),
                    row.revision,
                    row.generation,
                    if row.archived {
                        rsip::PolicyStatus::Archived
                    } else {
                        rsip::PolicyStatus::Active
                    },
                )
                .map_err(|source| Error::Rsip { source })?,
        }
    }
    Ok(snapshot)
}
