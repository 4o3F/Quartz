use super::{Error, Snapshot};
use quartz_data::store::selfreg::Event;
use quartz_domain::selfreg::{ctdp, rsip};

impl Snapshot {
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
