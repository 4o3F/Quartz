//! Idempotent request receipts.
use super::{Error, encode};
use crate::store::rows::ProtocolRequestsRow;
use crate::store::schema::protocol_requests;
use diesel::{
    ExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl, SelectableHelper, SqliteConnection,
};
use quartz_domain::selfreg::signal::{RequestId, UtcMillis};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRequest {
    pub deleted: bool,
    pub hash: String,
    pub receipt: String,
}

pub(crate) fn request(
    connection: &mut SqliteConnection,
    uuid: &RequestId,
) -> Result<Option<StoredRequest>, Error> {
    Ok(protocol_requests::table
        .find(uuid.as_str())
        .select(ProtocolRequestsRow::as_select())
        .first(connection)
        .optional()?
        .map(|row| StoredRequest {
            deleted: serde_json::from_str::<serde_json::Value>(&row.receipt)
                .ok()
                .and_then(|v| v.pointer("/data/deleted").and_then(|v| v.as_bool()))
                .unwrap_or(false),
            hash: row.request_hash,
            receipt: row.receipt,
        }))
}

pub(crate) fn insert_request(
    connection: &mut SqliteConnection,
    uuid: &RequestId,
    hash: &str,
    at: UtcMillis,
    source: Option<i64>,
) -> Result<(), Error> {
    let row = ProtocolRequestsRow {
        uuid: uuid.to_string(),
        request_hash: hash.to_owned(),
        receipt: encode(&())?,
        created_utc_ms: at.get(),
        external_source_id: source,
    };
    diesel::insert_into(protocol_requests::table)
        .values(row)
        .execute(connection)?;
    Ok(())
}

pub(crate) fn save_receipt<T: Serialize>(
    connection: &mut SqliteConnection,
    uuid: &RequestId,
    receipt: &T,
) -> Result<(), Error> {
    diesel::update(protocol_requests::table.find(uuid.as_str()))
        .set(protocol_requests::receipt.eq(encode(receipt)?))
        .execute(connection)?;
    Ok(())
}
