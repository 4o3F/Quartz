//! Resolves adjudication targets before the data layer computes their evidence.
use super::{bad, error, internal, view};
use crate::core::app::selfreg::Snapshot;
use quartz_data::store::Store;
use quartz_domain::{rules::registry::RuleSnapshot, selfreg::signal::ObjectId};
use quartz_schema::{
    self as wire,
    selfreg::{FocusEvidenceLoaded, FocusEvidenceResponse, FocusEvidenceTarget},
};
use std::sync::Arc;

pub(crate) fn execute(
    request: wire::selfreg::FocusEvidenceRequest,
    store: &mut Store,
    snapshot: Option<Arc<Snapshot>>,
    rules: Arc<RuleSnapshot>,
) -> Result<FocusEvidenceResponse, quartz_protocol::ProtocolError> {
    let snapshot = snapshot.ok_or_else(|| error(quartz_protocol::ErrorKind::SelfregDisabled))?;
    let zone = quartz_data::query::RunQueryError::system_time_zone(jiff::tz::TimeZone::try_system)
        .map_err(internal)?;
    let selected = store
        .read_selfreg(|read| {
            let requested = match &request.target {
                FocusEvidenceTarget::Suspect { suspect } => {
                    Some(ObjectId::from(suspect.object.0.clone()))
                }
                FocusEvidenceTarget::Pending { object, .. } => {
                    Some(ObjectId::from(object.0.clone()))
                }
                FocusEvidenceTarget::PendingList {} => None,
            };
            let mut ids: Vec<_> = snapshot
                .ctdp
                .chains()
                .keys()
                .chain(snapshot.ctdp.reservations().keys())
                .collect();
            ids.sort();
            let id = if let Some(id) = requested.as_ref() {
                if !ids.contains(&id) {
                    return Err(error(quartz_protocol::ErrorKind::BadRequest));
                }
                id
            } else {
                let mut selected = None;
                for id in ids {
                    if !snapshot.ctdp.pending(id).map_err(internal)?.is_empty() {
                        selected = Some(id);
                        break;
                    }
                }
                let Some(id) = selected else {
                    return Ok(None);
                };
                id
            };
            let inputs = view::focus_inputs(read, &snapshot, &[id])?;
            let state = view::focus(&inputs, &snapshot, id)?;
            let pending = state
                .pending
                .iter()
                .find(|pending| match &request.target {
                    FocusEvidenceTarget::Suspect { suspect } => {
                        pending.target.object == suspect.object
                            && pending.target.generation == suspect.generation
                            && pending.target.event_id == suspect.event_id
                    }
                    FocusEvidenceTarget::Pending {
                        generation,
                        event_uuid,
                        ..
                    } => {
                        pending.target.generation == *generation
                            && inputs.pending.iter().any(|((_, uuid), stored)| {
                                uuid.as_str() == event_uuid.to_string()
                                    && u64::try_from(stored.event_id).ok()
                                        == Some(pending.target.event_id.0)
                            })
                    }
                    FocusEvidenceTarget::PendingList {} => true,
                })
                .cloned();
            let Some(pending) = pending else {
                return Ok(None);
            };
            let domain_pending = snapshot
                .ctdp
                .pending(id)
                .map_err(internal)?
                .into_iter()
                .find(|p| {
                    inputs
                        .pending
                        .get(&(id.clone(), p.metadata.request_uuid.clone()))
                        .is_some_and(|stored| {
                            u64::try_from(stored.event_id).ok() == Some(pending.target.event_id.0)
                        })
                })
                .ok_or_else(|| error(quartz_protocol::ErrorKind::Internal))?;
            let day = quartz_data::query::calendar::DayCalendar::range_in_zone(
                domain_pending.metadata.context.logical_day.date,
                quartz_data::query::calendar::DayStartOffset::MIDNIGHT,
                zone,
            )
            .map_err(bad)?;
            let (evidence, bounds) = read
                .adjudication_evidence(&pending, &domain_pending.metadata.source, day)
                .map_err(internal)?;
            Ok(Some((
                FocusEvidenceLoaded {
                    state,
                    version: view::version(&snapshot)?,
                    pending,
                    evidence,
                },
                bounds,
            )))
        })
        .map_err(crate::persistence::data_error::selfreg_read_error)?;
    let Some((mut loaded, bounds)) = selected else {
        return Ok(FocusEvidenceResponse { loaded: None });
    };
    // The database loop cannot commit a write between these two read transactions.
    if let wire::selfreg::SelfregEvidenceView::Facts { first, last, .. } = loaded.pending.evidence {
        quartz_data::query::focus_evidence::complete(
            crate::QUERY_LIMITS,
            store,
            rules,
            &mut loaded.evidence,
            bounds,
            first,
            last,
        )
        .map_err(internal)?;
    }
    Ok(FocusEvidenceResponse {
        loaded: Some(loaded),
    })
}
