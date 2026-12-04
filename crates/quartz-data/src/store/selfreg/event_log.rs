//! Typed event metadata and append-only event storage.
use super::{Error, decode, encode, object_id};
use crate::store::enums::{ProtocolEventKind, ProtocolEventSource};
use crate::store::rows::ProtocolEventsRow;
use crate::store::schema::{protocol_events, protocol_objects};
use diesel::{
    ExpressionMethods, NullableExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl,
    SelectableHelper, SqliteConnection,
};
use quartz_domain::selfreg::signal::{ObjectId, RequestId, SignalSource, UtcMillis};
use quartz_domain::selfreg::{common, ctdp, rsip};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "protocol", content = "event", rename_all = "snake_case")]
pub enum Event {
    Ctdp(ctdp::Event),
    Rsip(rsip::Event),
    HistoryRedacted {
        metadata: common::EventMetadata,
        start: i64,
        end: i64,
        affected: bool,
        generation: u64,
    },
}

#[derive(Debug)]
pub struct Metadata<'event> {
    pub object: &'event ObjectId,
    pub request_uuid: &'event RequestId,
    pub source: &'event SignalSource,
    pub at: UtcMillis,
    pub logical_date: &'event jiff::civil::Date,
}
impl Event {
    pub fn metadata(&self) -> Metadata<'_> {
        match self {
            Self::Ctdp(event) => {
                let metadata = event.metadata();
                Metadata {
                    object: &metadata.object,
                    request_uuid: &metadata.request_uuid,
                    source: &metadata.source,
                    at: metadata.context.at,
                    logical_date: &metadata.context.logical_day.date,
                }
            }
            Self::HistoryRedacted { metadata, .. } => Metadata {
                object: &metadata.object,
                request_uuid: &metadata.request_uuid,
                source: &metadata.source,
                at: metadata.context.at,
                logical_date: &metadata.context.logical_day.date,
            },
            Self::Rsip(event) => {
                let metadata = event.metadata();
                Metadata {
                    object: &metadata.common.object,
                    request_uuid: &metadata.common.request_uuid,
                    source: &metadata.common.source,
                    at: metadata.common.context.at,
                    logical_date: match event {
                        rsip::Event::EvidenceRecorded { day: Some(day), .. }
                        | rsip::Event::PolicyGroupMemberFailed { day, .. }
                        | rsip::Event::PolicyStrengthReset { day, .. }
                        | rsip::Event::PolicySettled { day, .. }
                        | rsip::Event::SettlementDeferred { day, .. } => &day.date,
                        _ => &metadata.common.context.logical_day.date,
                    },
                }
            }
        }
    }
    pub(super) fn kind(&self) -> ProtocolEventKind {
        use ProtocolEventKind as K;
        match self {
            Self::HistoryRedacted { .. } => K::HistoryRedacted,
            Self::Ctdp(event) => match event {
                ctdp::Event::ChainCreated { .. } => K::ChainCreated,
                ctdp::Event::ChainUpdated { .. } => K::ChainUpdated,
                ctdp::Event::ChainArchived { .. } => K::ChainArchived,
                ctdp::Event::ReservationCreated { .. } => K::ReservationCreated,
                ctdp::Event::ReservationUpdated { .. } => K::ReservationUpdated,
                ctdp::Event::ReservationArchived { .. } => K::ReservationArchived,
                ctdp::Event::SessionStarted { .. } => K::SessionStarted,
                ctdp::Event::SessionCompleted { .. } => K::SessionCompleted,
                ctdp::Event::SessionAbandoned { .. } => K::SessionAbandoned,
                ctdp::Event::ReservationMade { .. } => K::ReservationMade,
                ctdp::Event::ReservationAdvanced { .. } => K::ReservationAdvanced,
                ctdp::Event::ReservationFulfilled { .. } => K::ReservationFulfilled,
                ctdp::Event::ReservationExpired { .. } => K::ReservationExpired,
                ctdp::Event::ViolationSuspected { .. } => K::ViolationSuspected,
                ctdp::Event::JudgedFail { .. } => K::JudgedFail,
                ctdp::Event::JudgedAllow { .. } => K::JudgedAllow,
                ctdp::Event::ChainReset { .. } => K::ChainReset,
            },
            Self::Rsip(event) => match event {
                rsip::Event::PolicyGroupCreated { .. } => K::PolicyGroupCreated,
                rsip::Event::PolicyGroupMemberFailed { .. } => K::PolicyGroupMemberFailed,
                rsip::Event::PolicyGroupMemberRelit { .. } => K::PolicyGroupMemberRelit,
                rsip::Event::PolicyCreated { .. } => K::PolicyCreated,
                rsip::Event::PolicyUpdated { .. } => K::PolicyUpdated,
                rsip::Event::PolicyStrengthened { .. } => K::PolicyStrengthened,
                rsip::Event::PolicyFrozen { .. } => K::PolicyFrozen,
                rsip::Event::PolicyUnfrozen { .. } => K::PolicyUnfrozen,
                rsip::Event::PolicyStrengthReset { .. } => K::PolicyStrengthReset,
                rsip::Event::PolicyLit { .. } => K::PolicyLit,
                rsip::Event::PoliciesExtinguished { .. } => K::PoliciesExtinguished,
                rsip::Event::EvidenceRecorded { .. } => K::EvidenceRecorded,
                rsip::Event::SettlementDeferred { .. } => K::SettlementDeferred,
                rsip::Event::PolicySettled { .. } => K::PolicySettled,
            },
        }
    }
    pub(crate) fn configuration_version(&self) -> u64 {
        match self {
            Self::Ctdp(e) => e.metadata().configuration_version,
            Self::Rsip(e) => e.metadata().common.configuration_version,
            Self::HistoryRedacted { metadata, .. } => metadata.configuration_version,
        }
    }
    pub(super) fn reference_request(&self) -> Option<&str> {
        match self {
            Self::Ctdp(
                ctdp::Event::JudgedFail { target, .. }
                | ctdp::Event::JudgedAllow { target, .. }
                | ctdp::Event::ChainReset { target, .. },
            ) => Some(target.suspect.as_str()),
            _ => None,
        }
    }
}
fn source_code(source: &SignalSource) -> ProtocolEventSource {
    match source {
        SignalSource::User => ProtocolEventSource::User,
        SignalSource::Hotkey => ProtocolEventSource::Hotkey,
        SignalSource::Tray => ProtocolEventSource::Tray,
        SignalSource::Cli => ProtocolEventSource::Cli,
        SignalSource::Monitor => ProtocolEventSource::Monitor,
        SignalSource::External(_) => ProtocolEventSource::External,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEvent {
    pub id: i64,
    pub object_id: i64,
    pub event: Event,
}

pub(crate) fn load_events(connection: &mut SqliteConnection) -> Result<Vec<StoredEvent>, Error> {
    let rows = protocol_events::table
        .order((protocol_events::object_id.asc(), protocol_events::id.asc()))
        .select(ProtocolEventsRow::as_select())
        .load(connection)?;
    rows.into_iter()
        .map(|row| {
            let event: Event = decode(&row.payload)?;
            let metadata = event.metadata();
            let uuid: String = protocol_objects::table
                .filter(protocol_objects::id.eq(row.object_id))
                .select(protocol_objects::uuid)
                .first(connection)?;
            if uuid != metadata.object.as_str()
                || row.kind != event.kind()
                || row.source != source_code(metadata.source)
                || row.at_utc_ms != metadata.at.get()
                || row.request_uuid != metadata.request_uuid.as_str()
                || row.logical_date.as_deref() != Some(metadata.logical_date.to_string().as_str())
            {
                return Err(Error::InvalidRecord);
            }
            Ok(StoredEvent {
                id: row.id.ok_or(Error::InvalidRecord)?,
                object_id: row.object_id,
                event,
            })
        })
        .collect()
}

pub(crate) fn last_event_id(connection: &mut SqliteConnection) -> Result<i64, Error> {
    Ok(protocol_events::table
        .select(diesel::dsl::max(protocol_events::id))
        .first::<Option<i64>>(connection)?
        .unwrap_or(0))
}

pub(crate) fn insert_event(
    connection: &mut SqliteConnection,
    event: &Event,
    index: usize,
    source: Option<i64>,
) -> Result<i64, Error> {
    let metadata = event.metadata();
    let object = object_id(connection, metadata.object)?;
    let reference = event
        .reference_request()
        .map(|uuid| {
            protocol_events::table
                .filter(protocol_events::request_uuid.eq(uuid))
                .filter(protocol_events::object_id.eq(object))
                .filter(protocol_events::kind.eq_any([
                    ProtocolEventKind::ViolationSuspected,
                    ProtocolEventKind::ReservationExpired,
                    ProtocolEventKind::SessionAbandoned,
                ]))
                .order(protocol_events::id.asc())
                .select(protocol_events::id.assume_not_null())
                .first(connection)
                .optional()
        })
        .transpose()?
        .flatten();
    let digest = quartz_domain::text::encode_hex(&Sha256::digest(format!(
        "quartz-protocol-event/1:{}:{index}",
        metadata.request_uuid
    )));
    let uuid = format!(
        "{}-{}-{}-{}-{}",
        &digest[..8],
        &digest[8..12],
        &digest[12..16],
        &digest[16..20],
        &digest[20..32]
    );
    let row = ProtocolEventsRow {
        id: None,
        uuid: uuid.clone(),
        request_uuid: metadata.request_uuid.to_string(),
        object_id: object,
        kind: event.kind(),
        at_utc_ms: metadata.at.get(),
        created_utc_ms: metadata.at.get(),
        source: source_code(metadata.source),
        external_source_id: source,
        ref_event_id: reference,
        logical_date: Some(metadata.logical_date.to_string()),
        payload: encode(event)?,
    };
    diesel::insert_into(protocol_events::table)
        .values(row)
        .execute(connection)?;
    Ok(protocol_events::table
        .filter(protocol_events::uuid.eq(uuid))
        .select(protocol_events::id.assume_not_null())
        .first(connection)?)
}

impl From<ProtocolEventKind> for quartz_protocol::selfreg::SelfregEventKind {
    fn from(kind: ProtocolEventKind) -> Self {
        match kind {
            ProtocolEventKind::ChainCreated => Self::ChainCreated,
            ProtocolEventKind::ChainUpdated => Self::ChainUpdated,
            ProtocolEventKind::ChainArchived => Self::ChainArchived,
            ProtocolEventKind::ReservationCreated => Self::ReservationCreated,
            ProtocolEventKind::ReservationUpdated => Self::ReservationUpdated,
            ProtocolEventKind::ReservationArchived => Self::ReservationArchived,
            ProtocolEventKind::SessionStarted => Self::SessionStarted,
            ProtocolEventKind::SessionCompleted => Self::SessionCompleted,
            ProtocolEventKind::SessionAbandoned => Self::SessionAbandoned,
            ProtocolEventKind::ReservationMade => Self::ReservationMade,
            ProtocolEventKind::ReservationAdvanced => Self::ReservationAdvanced,
            ProtocolEventKind::ReservationFulfilled => Self::ReservationFulfilled,
            ProtocolEventKind::ReservationExpired => Self::ReservationExpired,
            ProtocolEventKind::ViolationSuspected => Self::ViolationSuspected,
            ProtocolEventKind::JudgedFail => Self::JudgedFail,
            ProtocolEventKind::JudgedAllow => Self::JudgedAllow,
            ProtocolEventKind::ChainReset => Self::ChainReset,
            ProtocolEventKind::PolicyCreated => Self::PolicyCreated,
            ProtocolEventKind::PolicyUpdated => Self::PolicyUpdated,
            ProtocolEventKind::PolicyLit => Self::PolicyLit,
            ProtocolEventKind::PoliciesExtinguished => Self::PoliciesExtinguished,
            ProtocolEventKind::EvidenceRecorded => Self::EvidenceRecorded,
            ProtocolEventKind::SettlementDeferred => Self::SettlementDeferred,
            ProtocolEventKind::PolicySettled => Self::PolicySettled,
            ProtocolEventKind::HistoryRedacted => Self::HistoryRedacted,
            ProtocolEventKind::PolicyStrengthened => Self::PolicyStrengthened,
            ProtocolEventKind::PolicyFrozen => Self::PolicyFrozen,
            ProtocolEventKind::PolicyUnfrozen => Self::PolicyUnfrozen,
            ProtocolEventKind::PolicyStrengthReset => Self::PolicyStrengthReset,
            ProtocolEventKind::PolicyGroupCreated => Self::PolicyGroupCreated,
            ProtocolEventKind::PolicyGroupMemberFailed => Self::PolicyGroupMemberFailed,
            ProtocolEventKind::PolicyGroupMemberRelit => Self::PolicyGroupMemberRelit,
        }
    }
}
