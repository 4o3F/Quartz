//! Replayed protocol state and history completeness.
use super::Error;
use quartz_data::store::selfreg::Event;
use quartz_domain::selfreg::{ctdp, rsip, signal::ObjectId};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub ctdp: ctdp::State,
    pub rsip: rsip::State,
    pub last_event_id: i64,
    pub replay_version: u32,
    pub incomplete: std::collections::BTreeSet<ObjectId>,
    pub confirmed: std::collections::BTreeSet<ObjectId>,
}
impl Snapshot {
    pub(crate) fn operable(&self, object: &quartz_domain::selfreg::signal::ObjectId) -> bool {
        !self.incomplete.contains(object) || self.confirmed.contains(object)
    }
    pub(super) fn apply(&self, events: &[Event]) -> Result<Self, Error> {
        let mut candidate = self.clone();
        for event in events {
            match event {
                Event::HistoryRedacted {
                    metadata, affected, ..
                } => {
                    if *affected {
                        candidate.incomplete.insert(metadata.object.clone());
                        candidate.confirmed.remove(&metadata.object);
                    }
                }
                Event::Ctdp(event) => {
                    if matches!(event, ctdp::Event::ChainReset { .. })
                        && candidate.incomplete.contains(&event.metadata().object)
                    {
                        candidate.confirmed.insert(event.metadata().object.clone());
                    }
                    candidate.ctdp = ctdp::apply(&candidate.ctdp, event)
                        .map_err(|source| Error::Ctdp { source })?
                }
                Event::Rsip(event) => {
                    if candidate
                        .incomplete
                        .contains(&event.metadata().common.object)
                        && matches!(
                            event,
                            rsip::Event::PolicyLit { .. }
                                | rsip::Event::PolicyStrengthReset { .. }
                                | rsip::Event::PolicySettled { .. }
                        )
                    {
                        candidate
                            .confirmed
                            .insert(event.metadata().common.object.clone());
                    }
                    candidate.rsip = rsip::apply(&candidate.rsip, event)
                        .map_err(|source| Error::Rsip { source })?
                }
            }
        }
        Ok(candidate)
    }
}
