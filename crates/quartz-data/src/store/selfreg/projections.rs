//! Persisted protocol object projections.
use super::Error;
use crate::store::enums::ProtocolObjectKind;
use crate::store::rows::ProtocolObjectsRow;
use crate::store::schema::protocol_objects;
use diesel::{
    ExpressionMethods, NullableExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl,
    SqliteConnection,
};
use quartz_domain::selfreg::signal::{ObjectId, UtcMillis};
use quartz_domain::selfreg::{ctdp, rsip};

pub(crate) fn object_id(connection: &mut SqliteConnection, uuid: &ObjectId) -> Result<i64, Error> {
    Ok(protocol_objects::table
        .filter(protocol_objects::uuid.eq(uuid.as_str()))
        .select(protocol_objects::id.assume_not_null())
        .first(connection)?)
}

pub(crate) fn save_objects(
    connection: &mut SqliteConnection,
    ctdp: &ctdp::State,
    rsip: &rsip::State,
    at: UtcMillis,
    excluded: &std::collections::BTreeSet<ObjectId>,
) -> Result<(), Error> {
    for chain in ctdp.chains().values() {
        if excluded.contains(&chain.definition.id) {
            continue;
        }
        save_object(
            connection,
            &chain.definition.id,
            ProtocolObjectKind::Chain,
            &chain.definition.name,
            &serde_json::to_string(&chain.definition)?,
            None,
            (chain.status, at),
        )?;
    }
    for reservation in ctdp.reservations().values() {
        if excluded.contains(&reservation.definition.id) {
            continue;
        }
        let parent = object_id(connection, &reservation.definition.target_chain)?;
        let name = format!(
            "{} reservation",
            ctdp.chains()[&reservation.definition.target_chain]
                .definition
                .name
        );
        save_object(
            connection,
            &reservation.definition.id,
            ProtocolObjectKind::Reservation,
            &name,
            &serde_json::to_string(&reservation.definition)?,
            Some(parent),
            (reservation.status, at),
        )?;
    }
    for policy in rsip
        .tree()
        .into_iter()
        .map(|entry| entry.policy)
        .chain(rsip.library())
        .chain(rsip.policies().values().filter(|p| p.member_of.is_some()))
    {
        if excluded.contains(&policy.definition.id) {
            continue;
        }
        let parent = match &policy.placement {
            rsip::Placement::Lit {
                parent: Some(parent),
            } => Some(object_id(connection, parent)?),
            _ => None,
        };
        save_object(
            connection,
            &policy.definition.id,
            ProtocolObjectKind::Policy,
            &policy.definition.name,
            &serde_json::to_string(&policy.definition)?,
            parent,
            (
                match policy.status {
                    rsip::PolicyStatus::Active => ctdp::DefinitionStatus::Active,
                    rsip::PolicyStatus::Archived => ctdp::DefinitionStatus::Archived,
                },
                at,
            ),
        )?;
    }
    Ok(())
}

fn save_object(
    connection: &mut SqliteConnection,
    uuid: &ObjectId,
    kind: ProtocolObjectKind,
    name: &str,
    config: &str,
    parent_id: Option<i64>,
    status: (ctdp::DefinitionStatus, UtcMillis),
) -> Result<(), Error> {
    let existing = protocol_objects::table
        .filter(protocol_objects::uuid.eq(uuid.as_str()))
        .select(protocol_objects::kind)
        .first::<ProtocolObjectKind>(connection)
        .optional()?;
    if existing.is_some_and(|existing| existing != kind) {
        return Err(Error::InvalidRecord);
    }
    let row = ProtocolObjectsRow {
        id: None,
        uuid: uuid.to_string(),
        kind,
        name: name.to_owned(),
        config: config.to_owned(),
        parent_id,
        created_utc_ms: status.1.get(),
        archived: i32::from(status.0 == ctdp::DefinitionStatus::Archived),
    };
    diesel::insert_into(protocol_objects::table)
        .values(&row)
        .on_conflict(protocol_objects::uuid)
        .do_update()
        .set((
            protocol_objects::name.eq(&row.name),
            protocol_objects::config.eq(&row.config),
            protocol_objects::parent_id.eq(row.parent_id),
            protocol_objects::archived.eq(row.archived),
        ))
        .execute(connection)?;
    Ok(())
}
