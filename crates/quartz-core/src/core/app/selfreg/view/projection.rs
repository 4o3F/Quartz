use super::{bad, error, internal};
use crate::core::app::selfreg::Snapshot;
use quartz_data::store::selfreg::{
    self as storage,
    read::{FocusInputs, PendingInput, SelfregRead},
};
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::{
    ctdp, rsip,
    signal::{Evidence, ObjectId, Observation, SignalSource},
};
use quartz_schema as wire;
use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

const MAX_FOCUS_PAGE_BYTES: usize = 768 * 1024;
const FOCUS_PAGE_OVERHEAD_BYTES: usize = 256;

mod focus;
mod history;
mod policy;
mod summary;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub use focus::definition_id;
pub use focus::focus;
pub(super) use focus::{chains, focus_inputs};
pub use history::history;
pub use policy::policy;
pub(super) use policy::{result, suggestion};
pub use summary::summary;

pub(super) fn object(
    value: &ObjectId,
) -> Result<wire::selfreg::ProtocolObjectId, quartz_protocol::ProtocolError> {
    Ok(wire::selfreg::ProtocolObjectId(value.clone().into()))
}
pub(super) fn version(
    snapshot: &Snapshot,
) -> Result<wire::selfreg::SelfregVersion, quartz_protocol::ProtocolError> {
    Ok(wire::selfreg::SelfregVersion(
        snapshot.last_event_id.try_into().map_err(internal)?,
    ))
}
pub(super) fn limit(value: Option<NonZeroU32>) -> usize {
    value.map_or(100, |v| v.get().min(1000)) as usize
}
pub(super) fn include(filter: Option<wire::selfreg::FocusArchiveFilter>, archived: bool) -> bool {
    match filter.unwrap_or(wire::selfreg::FocusArchiveFilter::Active) {
        wire::selfreg::FocusArchiveFilter::Active => !archived,
        wire::selfreg::FocusArchiveFilter::Archived => archived,
        wire::selfreg::FocusArchiveFilter::All => true,
    }
}
pub(super) fn day(
    value: &common::LogicalDay,
) -> Result<wire::selfreg::SelfregLogicalDayView, quartz_protocol::ProtocolError> {
    Ok(wire::selfreg::SelfregLogicalDayView {
        date: value.date,
        start_utc_ms: value.start.get(),
        end_utc_ms: value.end.get(),
    })
}
pub(super) fn parse_day(
    value: wire::selfreg::SelfregLogicalDay,
) -> Result<common::LogicalDay, quartz_protocol::ProtocolError> {
    let day = common::LogicalDay {
        date: value.date,
        start: quartz_domain::selfreg::signal::UtcMillis::new(value.start_utc_ms),
        end: quartz_domain::selfreg::signal::UtcMillis::new(value.end_utc_ms),
    };
    if day.start >= day.end {
        return Err(error(quartz_protocol::ErrorKind::BadRequest));
    }
    Ok(day)
}

fn millis(duration: Duration) -> Result<u64, quartz_protocol::ProtocolError> {
    duration.as_millis().try_into().map_err(internal)
}
fn positive(duration: Duration) -> Result<NonZeroU64, quartz_protocol::ProtocolError> {
    NonZeroU64::new(millis(duration)?).ok_or_else(|| error(quartz_protocol::ErrorKind::Internal))
}
fn evidence(
    available: bool,
    value: &Evidence,
    source: &SignalSource,
) -> Result<wire::selfreg::SelfregEvidenceView, quartz_protocol::ProtocolError> {
    if !available {
        return Ok(wire::selfreg::SelfregEvidenceView::Deleted);
    }
    Ok(match value {
        Evidence::None => wire::selfreg::SelfregEvidenceView::None,
        Evidence::FactRange { first, last } => wire::selfreg::SelfregEvidenceView::Facts {
            fact_kind: wire::selfreg::SelfregFactKind::Foreground,
            first: *first,
            last: *last,
        },
        Evidence::AvailabilityRange { first, last } => wire::selfreg::SelfregEvidenceView::Facts {
            fact_kind: wire::selfreg::SelfregFactKind::Availability,
            first: *first,
            last: *last,
        },
        Evidence::External { observation } => match source {
            SignalSource::External(id) => wire::selfreg::SelfregEvidenceView::External {
                source_id: wire::selfreg::ExternalSourceId(id.clone().into()),
                observation: match observation {
                    Observation::Present => wire::selfreg::ExternalObservationView::Present,
                    Observation::Absent => wire::selfreg::ExternalObservationView::Absent,
                    Observation::Count(value) => {
                        wire::selfreg::ExternalObservationView::Count { value: *value }
                    }
                    Observation::Duration(duration) => {
                        wire::selfreg::ExternalObservationView::Duration {
                            duration_ms: millis(*duration)?,
                        }
                    }
                },
            },
            _ => wire::selfreg::SelfregEvidenceView::None,
        },
    })
}
fn rule_reference(
    full_name: &str,
    version: u32,
) -> Result<wire::selfreg::SelfregRuleReferenceView, quartz_protocol::ProtocolError> {
    Ok(wire::selfreg::SelfregRuleReferenceView {
        full_name: full_name.to_owned(),
        version: NonZeroU32::new(version)
            .ok_or_else(|| error(quartz_protocol::ErrorKind::Internal))?,
    })
}
