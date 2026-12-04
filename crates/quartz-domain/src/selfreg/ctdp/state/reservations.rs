use super::{
    ActiveReservation, ChainPhase, Error, Event, Evidence, ReservationPhase, SignalSource,
    StageSignal, State, SuspicionReason, adjudication, hierarchy, next, version, waiting,
};
use crate::selfreg::ctdp::{EventError, OperationError};

pub(super) fn apply(state: &State, updated: &mut State, event: &Event) -> Result<(), Error> {
    let metadata = event.metadata();
    let id = &metadata.object;
    let at = metadata.context.at;
    match event {
        Event::ReservationMade {
            reservation: active,
            ..
        } => {
            let reservation = state.reservation(id)?;
            version(metadata, reservation.configuration_version)?;
            let chain = state.chain_ready(&reservation.definition.target_chain)?;
            if state
                .reservation_for(&reservation.definition.target_chain)
                .is_some()
            {
                return Err(Error::Operation {
                    source: OperationError::Busy,
                });
            }
            let expected =
                ActiveReservation::begin(reservation, &chain.definition.task, active.count, at)?;
            if *active != expected {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            let reservation = updated.reservations.get_mut(id).ok_or(Error::Operation {
                source: OperationError::UnknownObject,
            })?;
            reservation.last_generation = active.generation;
            reservation.phase = ReservationPhase::Waiting(active.clone());
            hierarchy::record_reservation(updated, &active.definition.target_chain)?;
        }
        Event::ReservationAdvanced {
            reservation: advanced,
            ..
        } => {
            let reservation = state.reservation(id)?;
            let active = waiting(&reservation.phase)?;
            version(metadata, active.configuration_version)?;
            if *advanced != active.advance(at)? {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            updated
                .reservations
                .get_mut(id)
                .ok_or(Error::Operation {
                    source: OperationError::UnknownObject,
                })?
                .phase = ReservationPhase::Waiting(advanced.clone());
        }
        Event::ReservationFulfilled { node, .. } => {
            let reservation = state.reservation(id)?;
            let active = waiting(&reservation.phase)?;
            version(metadata, active.configuration_version)?;
            active.check_time(at)?;
            let chain = state.chain(&reservation.definition.target_chain)?;
            let ChainPhase::Running(session) = &chain.phase else {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            };
            if active
                .definition
                .stages
                .get(active.stage)
                .expect("validated active reservation has a current stage")
                .signal
                != StageSignal::StartTask
                || session.reservation.as_ref() != Some(id)
                || session.request_uuid != metadata.request_uuid
                || session.started_at != at
                || *node != next(reservation.nodes)?
            {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            let reservation = updated.reservations.get_mut(id).ok_or(Error::Operation {
                source: OperationError::UnknownObject,
            })?;
            reservation.nodes = *node;
            reservation.phase = ReservationPhase::Ready;
        }
        Event::ReservationExpired {
            generation, stage, ..
        } => {
            if metadata.source != SignalSource::Monitor || metadata.signal_at.is_some() {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            let reservation = state.reservation(id)?;
            let active = match &reservation.phase {
                ReservationPhase::Waiting(active) | ReservationPhase::AwaitingJudgment(active) => {
                    active
                }
                ReservationPhase::Ready => {
                    return Err(Error::Operation {
                        source: OperationError::NoReservation,
                    });
                }
            };
            version(metadata, active.configuration_version)?;
            if active.generation != *generation || active.stage != *stage {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            let deadline = active.deadline.ok_or(Error::Operation {
                source: OperationError::UnexpectedSignal,
            })?;
            if at < deadline {
                return Err(Error::Operation {
                    source: OperationError::NotDue,
                });
            }
            if adjudication::has_expiry(state, id, *generation, *stage) {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            updated
                .reservations
                .get_mut(id)
                .ok_or(Error::Operation {
                    source: OperationError::UnknownObject,
                })?
                .phase = ReservationPhase::AwaitingJudgment(active.clone());
            adjudication::report(
                updated,
                metadata,
                Evidence::None,
                SuspicionReason::ReservationExpired {
                    attempt: *generation,
                    stage: *stage,
                },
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
