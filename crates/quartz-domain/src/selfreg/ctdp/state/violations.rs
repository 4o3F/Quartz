use super::{
    ChainPhase, Error, Event, ReservationPhase, SignalSource, State, SuspicionReason, adjudication,
    require_active, validate_evidence, version,
};
use crate::selfreg::ctdp::{EventError, OperationError};

pub(super) fn apply(state: &State, updated: &mut State, event: &Event) -> Result<(), Error> {
    let metadata = event.metadata();
    let id = &metadata.object;
    let at = metadata.context.at;
    match event {
        Event::ViolationSuspected { evidence, .. } => {
            validate_evidence(&metadata.source, evidence)?;
            if let Some(chain) = state.chains.get(id) {
                require_active(chain.status)?;
                version(metadata, chain.configuration_version)?;
                let session = match &chain.phase {
                    ChainPhase::Running(session) | ChainPhase::AwaitingJudgment(session) => session,
                    ChainPhase::Ready => {
                        return Err(Error::Operation {
                            source: OperationError::NoSession,
                        });
                    }
                };
                if at < session.started_at
                    || (metadata.source == SignalSource::Monitor
                        && chain.definition.observability
                            == crate::selfreg::ctdp::Observability::OffComputer)
                {
                    return Err(Error::Event {
                        source: EventError::InvalidSignal,
                    });
                }
                updated
                    .chains
                    .get_mut(id)
                    .ok_or(Error::Operation {
                        source: OperationError::UnknownObject,
                    })?
                    .phase = ChainPhase::AwaitingJudgment(session.clone());
            } else {
                let reservation = state.reservation(id)?;
                let active = match &reservation.phase {
                    ReservationPhase::Waiting(active)
                    | ReservationPhase::AwaitingJudgment(active) => active,
                    ReservationPhase::Ready => {
                        return Err(Error::Operation {
                            source: OperationError::NoReservation,
                        });
                    }
                };
                version(metadata, active.configuration_version)?;
                if at < active.stage_started_at {
                    return Err(Error::Event {
                        source: EventError::TimeOrder,
                    });
                }
                updated
                    .reservations
                    .get_mut(id)
                    .ok_or(Error::Operation {
                        source: OperationError::UnknownObject,
                    })?
                    .phase = ReservationPhase::AwaitingJudgment(active.clone());
            }
            adjudication::report(
                updated,
                metadata,
                evidence.clone(),
                SuspicionReason::Reported,
            )?;
        }
        _ => {
            return Err(Error::Event {
                source: EventError::InvalidEvent,
            });
        }
    }
    Ok(())
}
