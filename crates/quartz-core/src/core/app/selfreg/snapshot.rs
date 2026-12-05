//! Replayed protocol state and history completeness.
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
}
