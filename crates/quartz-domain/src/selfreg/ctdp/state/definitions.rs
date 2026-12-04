use super::{
    ChainPhase, ChainState, DefinitionStatus, Error, Event, ReservationPhase, ReservationState,
    State, next, user, version,
};
use crate::selfreg::ctdp::{EventError, OperationError};

pub(super) fn apply(state: &State, updated: &mut State, event: &Event) -> Result<(), Error> {
    let metadata = event.metadata();
    let id = &metadata.object;
    match event {
        Event::ChainCreated { definition, .. } => {
            user(metadata)?;
            version(metadata, 1)?;
            state.vacant(id)?;
            definition.validate()?;
            if &definition.id != id {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            updated.chains.insert(
                id.clone(),
                ChainState {
                    definition: definition.clone(),
                    configuration_version: 1,
                    status: DefinitionStatus::Active,
                    nodes: 0,
                    generation: 0,
                    phase: ChainPhase::Ready,
                },
            );
        }
        Event::ChainUpdated { definition, .. } => {
            user(metadata)?;
            state.definition_ready(id)?;
            version(metadata, next(state.chain(id)?.configuration_version)?)?;
            definition.validate()?;
            if &definition.id != id {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            let chain = updated.chains.get_mut(id).ok_or(Error::Operation {
                source: OperationError::UnknownObject,
            })?;
            chain.definition = definition.clone();
            chain.configuration_version = metadata.configuration_version;
        }
        Event::ChainArchived { .. } => {
            user(metadata)?;
            state.definition_ready(id)?;
            version(metadata, next(state.chain(id)?.configuration_version)?)?;
            let chain = updated.chains.get_mut(id).ok_or(Error::Operation {
                source: OperationError::UnknownObject,
            })?;
            chain.status = DefinitionStatus::Archived;
            chain.configuration_version = metadata.configuration_version;
        }
        Event::ReservationCreated { definition, .. } => {
            user(metadata)?;
            version(metadata, 1)?;
            state.vacant(id)?;
            definition.validate()?;
            state.chain(&definition.target_chain)?;
            if &definition.id != id {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            updated.reservations.insert(
                id.clone(),
                ReservationState {
                    definition: definition.clone(),
                    configuration_version: 1,
                    status: DefinitionStatus::Active,
                    nodes: 0,
                    generation: 0,
                    last_generation: 0,
                    phase: ReservationPhase::Ready,
                },
            );
        }
        Event::ReservationUpdated { definition, .. } => {
            user(metadata)?;
            let reservation = state.reservation(id)?;
            if !matches!(reservation.phase, ReservationPhase::Ready) {
                return Err(Error::Operation {
                    source: OperationError::Busy,
                });
            }
            version(metadata, next(reservation.configuration_version)?)?;
            definition.validate()?;
            state.chain(&definition.target_chain)?;
            if &definition.id != id {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            let reservation = updated.reservations.get_mut(id).ok_or(Error::Operation {
                source: OperationError::UnknownObject,
            })?;
            reservation.definition = definition.clone();
            reservation.configuration_version = metadata.configuration_version;
        }
        Event::ReservationArchived { .. } => {
            user(metadata)?;
            let reservation = state.reservation(id)?;
            if !matches!(reservation.phase, ReservationPhase::Ready) {
                return Err(Error::Operation {
                    source: OperationError::Busy,
                });
            }
            version(metadata, next(reservation.configuration_version)?)?;
            let reservation = updated.reservations.get_mut(id).ok_or(Error::Operation {
                source: OperationError::UnknownObject,
            })?;
            reservation.status = DefinitionStatus::Archived;
            reservation.configuration_version = metadata.configuration_version;
        }
        _ => {
            return Err(Error::Event {
                source: EventError::InvalidEvent,
            });
        }
    }
    Ok(())
}
