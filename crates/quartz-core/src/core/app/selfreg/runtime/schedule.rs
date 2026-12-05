//! Pending protocol deadlines derived from the current snapshot.
use super::{Error, Selfreg};
use crate::core::app::deadlines::{DeadlineOccurrence, ProtocolDeadline};
use quartz_data::store::selfreg as storage;
use quartz_domain::selfreg::ctdp;

impl Selfreg {
    pub(in crate::core::app) fn deadlines(
        &self,
        connection: &mut storage::SelfregDb<'_>,
    ) -> Result<Vec<ProtocolDeadline>, Error> {
        let snapshot = self.snapshot()?;
        let mut deadlines = Vec::new();
        for (id, chain) in snapshot.ctdp.chains() {
            if !snapshot.operable(id) {
                continue;
            }
            let session = match &chain.phase {
                ctdp::ChainPhase::Running(session)
                | ctdp::ChainPhase::AwaitingJudgment(session) => session,
                ctdp::ChainPhase::Ready => continue,
            };
            if let Some(at) = session.deadline {
                deadlines.push(ProtocolDeadline::new(
                    connection.chain_id(id)?,
                    id.clone(),
                    chain.generation,
                    at,
                    DeadlineOccurrence::Task {
                        started_by: session.request_uuid.clone(),
                    },
                ));
            }
        }
        for (id, chain) in snapshot.ctdp.reservations() {
            if !snapshot.operable(id) {
                continue;
            }
            let active = match &chain.phase {
                ctdp::ReservationPhase::Waiting(active)
                | ctdp::ReservationPhase::AwaitingJudgment(active) => active,
                ctdp::ReservationPhase::Ready => continue,
            };
            if let Some(at) = active.deadline {
                let expired = snapshot.ctdp.pending(id).map_err(|source| Error::Ctdp { source })?.iter().any(|pending| {
                    matches!(pending.reason, ctdp::SuspicionReason::ReservationExpired { attempt, stage } if attempt == active.generation && stage == active.stage)
                });
                if !expired {
                    deadlines.push(ProtocolDeadline::new(
                        connection.chain_id(id)?,
                        id.clone(),
                        active.generation,
                        at,
                        DeadlineOccurrence::Reservation {
                            chain_generation: chain.generation,
                            stage: active.stage,
                        },
                    ));
                }
            }
        }
        let mut pending = Vec::new();
        for deadline in deadlines {
            if connection.request(&deadline.request_uuid())?.is_none() {
                pending.push(deadline);
            }
        }
        pending.sort_by(ProtocolDeadline::order);
        Ok(pending)
    }
}
