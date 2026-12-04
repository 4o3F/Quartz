//! External signal source records and lifecycle.
use super::Error;
use crate::store::schema::{external_sources, protocol_events, protocol_requests};
use diesel::{
    ExpressionMethods, NullableExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl,
    SelectableHelper, SqliteConnection,
};
use quartz_domain::selfreg::signal::SignalSource;

pub(crate) fn external_source_id(
    connection: &mut SqliteConnection,
    source: &SignalSource,
) -> Result<Option<i64>, Error> {
    let SignalSource::External(source) = source else {
        return Ok(None);
    };
    external_sources::table
        .filter(external_sources::uuid.eq(source.as_str()))
        .filter(external_sources::enabled.eq(1))
        .filter(external_sources::deleted_utc_ms.is_null())
        .select(external_sources::id.assume_not_null())
        .first(connection)
        .optional()?
        .map(Some)
        .ok_or(Error::ExternalSource)
}

#[derive(Clone)]
pub struct ExternalSourceRecord {
    pub id: i64,
    pub uuid: String,
    pub name: String,
    pub protected: Option<Vec<u8>>,
    pub generation: i64,
    pub scopes: String,
    pub rate: String,
    pub enabled: bool,
    pub created: i64,
    pub rotated: Option<i64>,
    pub last_seen: Option<i64>,
    pub deleted: Option<i64>,
}
impl std::fmt::Debug for ExternalSourceRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExternalSourceRecord")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}
fn external_record(
    row: crate::store::rows::ExternalSourcesRow,
) -> Result<ExternalSourceRecord, Error> {
    Ok(ExternalSourceRecord {
        id: row.id.ok_or(Error::InvalidRecord)?,
        uuid: row.uuid,
        name: row.name,
        protected: row.secret_protected,
        generation: row.key_generation,
        scopes: row.scopes,
        rate: row.rate_limit,
        enabled: row.enabled == 1,
        created: row.created_utc_ms,
        rotated: row.rotated_utc_ms,
        last_seen: row.last_seen_utc_ms,
        deleted: row.deleted_utc_ms,
    })
}
pub(crate) fn load_external_source(
    connection: &mut SqliteConnection,
    uuid: &str,
) -> Result<Option<ExternalSourceRecord>, Error> {
    external_sources::table
        .filter(external_sources::uuid.eq(uuid))
        .select(crate::store::rows::ExternalSourcesRow::as_select())
        .first(connection)
        .optional()?
        .map(external_record)
        .transpose()
}
pub(crate) fn list_external_sources(
    connection: &mut SqliteConnection,
    after: Option<&str>,
    limit: u32,
) -> Result<Vec<ExternalSourceRecord>, Error> {
    external_sources::table
        .filter(external_sources::deleted_utc_ms.is_null())
        .filter(external_sources::uuid.gt(after.unwrap_or("")))
        .order(external_sources::uuid.asc())
        .limit(i64::from(limit))
        .select(crate::store::rows::ExternalSourcesRow::as_select())
        .load(connection)?
        .into_iter()
        .map(external_record)
        .collect()
}
pub(crate) fn insert_external_source(
    connection: &mut SqliteConnection,
    record: &ExternalSourceRecord,
) -> Result<(), Error> {
    let row = crate::store::rows::ExternalSourcesRow {
        id: None,
        uuid: record.uuid.clone(),
        name: record.name.clone(),
        secret_protected: record.protected.clone(),
        key_generation: record.generation,
        scopes: record.scopes.clone(),
        rate_limit: record.rate.clone(),
        enabled: i32::from(record.enabled),
        created_utc_ms: record.created,
        rotated_utc_ms: record.rotated,
        last_seen_utc_ms: record.last_seen,
        deleted_utc_ms: record.deleted,
    };
    diesel::insert_into(external_sources::table)
        .values(row)
        .execute(connection)?;
    Ok(())
}
pub(crate) fn update_external_source(
    connection: &mut SqliteConnection,
    record: &ExternalSourceRecord,
) -> Result<(), Error> {
    let changed =
        diesel::update(external_sources::table.filter(external_sources::id.eq(record.id)))
            .set((
                external_sources::name.eq(&record.name),
                external_sources::secret_protected.eq(record.protected.as_deref()),
                external_sources::key_generation.eq(record.generation),
                external_sources::scopes.eq(&record.scopes),
                external_sources::rate_limit.eq(&record.rate),
                external_sources::enabled.eq(i32::from(record.enabled)),
                external_sources::rotated_utc_ms.eq(record.rotated),
                external_sources::last_seen_utc_ms.eq(record.last_seen),
                external_sources::deleted_utc_ms.eq(record.deleted),
            ))
            .execute(connection)?;
    if changed != 1 {
        return Err(Error::InvalidRecord);
    }
    if record.deleted.is_some() {
        diesel::update(
            protocol_events::table.filter(protocol_events::external_source_id.eq(record.id)),
        )
        .set(protocol_events::external_source_id.eq(None::<i64>))
        .execute(connection)?;
        diesel::update(
            protocol_requests::table.filter(protocol_requests::external_source_id.eq(record.id)),
        )
        .set(protocol_requests::external_source_id.eq(None::<i64>))
        .execute(connection)?;
    }
    Ok(())
}
pub(crate) fn touch_external_source(
    connection: &mut SqliteConnection,
    id: i64,
    at: i64,
) -> Result<(), Error> {
    let updated = diesel::update(
        external_sources::table
            .filter(external_sources::id.eq(id))
            .filter(external_sources::deleted_utc_ms.is_null())
            .filter(external_sources::enabled.eq(1)),
    )
    .set(external_sources::last_seen_utc_ms.eq(at))
    .execute(connection)?;
    if updated != 1 {
        return Err(Error::ExternalSource);
    }
    Ok(())
}
