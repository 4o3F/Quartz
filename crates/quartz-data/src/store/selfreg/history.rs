//! Historical focus judgments and task windows.
use super::{Error, Event, decode, object_id};
use crate::store::enums::{ProtocolEventKind, SqlCode};
use crate::store::rows::ProtocolEventsRow;
use crate::store::schema::protocol_events;
use crate::store::settings::Settings;
use diesel::{
    ExpressionMethods, NullableExpressionMethods, QueryDsl, RunQueryDsl, SelectableHelper,
    SqliteConnection,
};
use quartz_domain::selfreg::ctdp;
use quartz_domain::selfreg::signal::ObjectId;

#[derive(Debug, Clone, Copy)]
pub enum HistoryProtocol {
    Focus,
    Policy,
}
#[derive(Debug)]
pub struct HistoryEvent {
    pub id: i64,
    pub event: Event,
    pub kind: String,
    pub generation: u64,
    pub source_uuid: Option<String>,
}

pub(crate) fn suspect_event_id(
    connection: &mut SqliteConnection,
    object: &ObjectId,
    request: &str,
) -> Result<i64, Error> {
    Ok(protocol_events::table
        .filter(protocol_events::object_id.eq(object_id(connection, object)?))
        .filter(protocol_events::request_uuid.eq(request))
        .filter(
            protocol_events::kind.eq_any(
                [
                    ProtocolEventKind::ViolationSuspected,
                    ProtocolEventKind::ReservationExpired,
                    ProtocolEventKind::SessionAbandoned,
                ]
                .map(SqlCode),
            ),
        )
        .order(protocol_events::id.asc())
        .select(protocol_events::id.assume_not_null())
        .first(connection)?)
}

#[derive(Debug, Clone)]
pub struct TaskWindow {
    pub start: i64,
    pub end: i64,
    pub task: String,
}
pub(crate) fn task_windows(
    connection: &mut SqliteConnection,
    object: &ObjectId,
    start: i64,
    end: i64,
) -> Result<Vec<TaskWindow>, Error> {
    let object = object_id(connection, object)?;
    let reset = protocol_events::table
        .filter(protocol_events::object_id.eq(object))
        .filter(protocol_events::kind.eq(SqlCode(ProtocolEventKind::ChainReset)))
        .select(diesel::dsl::max(protocol_events::id))
        .first::<Option<i64>>(connection)?
        .unwrap_or(0);
    let rows = protocol_events::table
        .filter(protocol_events::object_id.eq(object))
        .filter(protocol_events::id.gt(reset))
        .order(protocol_events::id.asc())
        .select(ProtocolEventsRow::as_select())
        .load::<ProtocolEventsRow>(connection)?;
    let mut active: Option<ctdp::Session> = None;
    let mut windows = Vec::new();
    for row in rows {
        match decode::<Event>(&row.payload)? {
            Event::Ctdp(ctdp::Event::SessionStarted { session, .. }) => active = Some(session),
            Event::Ctdp(
                ctdp::Event::SessionCompleted { metadata, .. }
                | ctdp::Event::JudgedFail { metadata, .. },
            ) => {
                if let Some(session) = active.take() {
                    let from = session.started_at.get();
                    let until = metadata.context.at.get().min(end);
                    if from < until && until > start {
                        windows.push(TaskWindow {
                            start: from,
                            end: until,
                            task: session.request_uuid.to_string(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(session) = active {
        let from = session.started_at.get();
        if from < end {
            windows.push(TaskWindow {
                start: from,
                end,
                task: session.request_uuid.to_string(),
            });
        }
    }
    Ok(windows)
}
pub(crate) fn suspect_target(
    connection: &mut SqliteConnection,
    id: i64,
) -> Result<ctdp::JudgmentTarget, Error> {
    let row = protocol_events::table
        .filter(protocol_events::id.eq(id))
        .select(ProtocolEventsRow::as_select())
        .first::<ProtocolEventsRow>(connection)?;
    if !matches!(
        row.kind,
        ProtocolEventKind::ViolationSuspected
            | ProtocolEventKind::ReservationExpired
            | ProtocolEventKind::SessionAbandoned
    ) {
        return Err(Error::InvalidRecord);
    }
    let resets = protocol_events::table
        .filter(protocol_events::object_id.eq(row.object_id))
        .filter(protocol_events::id.lt(id))
        .filter(protocol_events::kind.eq(SqlCode(ProtocolEventKind::ChainReset)))
        .count()
        .get_result::<i64>(connection)?;
    let event: Event = decode(&row.payload)?;
    Ok(ctdp::JudgmentTarget {
        object: event.metadata().object.clone(),
        generation: resets.try_into().map_err(|_| Error::InvalidRecord)?,
        suspect: ctdp::SuspectId::new(row.request_uuid.parse().map_err(|_| Error::InvalidRecord)?),
    })
}
/// Fingerprint of the stored state a focus allow preview depends on besides rules: category and
/// other metadata. Fact edits (annotations, range deletion, title purge) invalidate outstanding
/// previews in the database loop instead, because per-day fact versions also advance on every
/// capture append and would expire a preview within a minute.
pub(crate) fn preview_dependencies(connection: &mut SqliteConnection) -> Result<String, Error> {
    let metadata = Settings::new(connection)
        .metadata_version()
        .map_err(|source| Error::Setting { source })?;
    Ok(metadata.to_string())
}
