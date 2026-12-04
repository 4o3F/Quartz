use super::{
    ChainPhase, Error, Event, Evidence, SignalSource, State, SuspicionReason, TaskSpec,
    adjudication, hierarchy, next, start_task, version,
};
use crate::selfreg::ctdp::{EventError, OperationError};

pub(super) fn apply(state: &State, updated: &mut State, event: &Event) -> Result<(), Error> {
    let metadata = event.metadata();
    let id = &metadata.object;
    let at = metadata.context.at;
    match event {
        Event::SessionStarted { session, .. } => {
            let chain = state.chain_ready(id)?;
            version(metadata, chain.configuration_version)?;
            let reservation = state.reservation_for(id);
            let task = start_task(chain, reservation, at)?;
            let deadline = match &task {
                TaskSpec::Fixed { duration } => {
                    Some(at.checked_add(*duration).ok_or(Error::Event {
                        source: EventError::Overflow,
                    })?)
                }
                TaskSpec::Open => None,
            };
            if session.started_at != at
                || session.request_uuid != metadata.request_uuid
                || session.configuration_version != metadata.configuration_version
                || session.task != task
                || session.deadline != deadline
                || session
                    .unit_type
                    .as_ref()
                    .is_some_and(|label| label.trim().is_empty())
                || (session.unit_type.is_none() && chain.definition.default_unit_type.is_some())
                || session.reservation.as_ref() != reservation.map(|state| &state.definition.id)
            {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            updated
                .chains
                .get_mut(id)
                .ok_or(Error::Operation {
                    source: OperationError::UnknownObject,
                })?
                .phase = ChainPhase::Running(session.clone());
        }
        Event::SessionCompleted { node, .. } => {
            if !matches!(metadata.source, SignalSource::User | SignalSource::Tray)
                || metadata.signal_at.is_some()
            {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            let chain = state.chain(id)?;
            version(metadata, chain.configuration_version)?;
            let ChainPhase::Running(session) = &chain.phase else {
                return Err(Error::Operation {
                    source: OperationError::NoSession,
                });
            };
            if at < session.started_at {
                return Err(Error::Event {
                    source: EventError::TimeOrder,
                });
            }
            if session.deadline.is_some_and(|deadline| at < deadline) {
                return Err(Error::Operation {
                    source: OperationError::TaskNotComplete,
                });
            }
            if *node != next(chain.nodes)? {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            let chain = updated.chains.get_mut(id).ok_or(Error::Operation {
                source: OperationError::UnknownObject,
            })?;
            chain.nodes = *node;
            chain.phase = ChainPhase::Ready;
            hierarchy::record_completion(updated, id, *node, session.unit_type.clone())?;
        }
        Event::SessionAbandoned { .. } => {
            if !matches!(metadata.source, SignalSource::User | SignalSource::Tray)
                || metadata.signal_at.is_some()
            {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            let chain = state.chain(id)?;
            version(metadata, chain.configuration_version)?;
            let session = match &chain.phase {
                ChainPhase::Running(session) | ChainPhase::AwaitingJudgment(session) => session,
                ChainPhase::Ready => {
                    return Err(Error::Operation {
                        source: OperationError::NoSession,
                    });
                }
            };
            if at < session.started_at {
                return Err(Error::Event {
                    source: EventError::TimeOrder,
                });
            }
            updated
                .chains
                .get_mut(id)
                .ok_or(Error::Operation {
                    source: OperationError::UnknownObject,
                })?
                .phase = ChainPhase::AwaitingJudgment(session.clone());
            adjudication::report(
                updated,
                metadata,
                Evidence::None,
                SuspicionReason::Abandoned,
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
