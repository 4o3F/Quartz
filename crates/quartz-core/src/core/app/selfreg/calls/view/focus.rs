//! Focus definitions, active state, and paginated chain views.
use super::{
    FOCUS_PAGE_OVERHEAD_BYTES, FocusInputs, MAX_FOCUS_PAGE_BYTES, ObjectId, PendingInput,
    SelfregRead, Snapshot, ctdp, error, evidence, include, internal, limit, millis, object,
    positive, rule_reference, version, wire,
};
use std::num::NonZeroU64;

pub(in crate::core::app::selfreg::calls) fn chains(
    store: &mut SelfregRead<'_>,
    snapshot: &Snapshot,
    request: wire::selfreg::FocusChainsRequest,
) -> Result<wire::selfreg::FocusChainsResponse, quartz_protocol::ProtocolError> {
    let mut chains = Vec::new();
    let mut used_bytes = FOCUS_PAGE_OVERHEAD_BYTES;
    let mut more = false;
    let ids: std::collections::BTreeSet<_> = snapshot
        .ctdp
        .chains()
        .keys()
        .chain(snapshot.ctdp.reservations().keys())
        .collect();
    let ids: Vec<_> = ids
        .into_iter()
        .filter(|id| {
            request
                .after
                .as_ref()
                .is_none_or(|after| id.as_str() > after.to_string().as_str())
                && include(
                    request.archived,
                    snapshot
                        .ctdp
                        .chains()
                        .get(id)
                        .is_some_and(|chain| chain.status == ctdp::DefinitionStatus::Archived)
                        || snapshot
                            .ctdp
                            .reservations()
                            .get(id)
                            .is_some_and(|reservation| {
                                reservation.status == ctdp::DefinitionStatus::Archived
                            }),
                )
        })
        .take(limit(request.limit) + 1)
        .collect();
    let inputs = focus_inputs(store, snapshot, &ids)?;
    for id in ids {
        let state = focus(&inputs, snapshot, id)?;
        let bytes = quartz_data::budget::JsonBytes::measure(&state).map_err(internal)? + 1;
        if chains.len() >= limit(request.limit)
            || used_bytes.saturating_add(bytes) > MAX_FOCUS_PAGE_BYTES
        {
            if chains.is_empty() {
                return Err(error(quartz_protocol::ErrorKind::PageTooLarge));
            }
            more = true;
            break;
        }
        used_bytes += bytes;
        chains.push(state);
    }
    let next = more
        .then(|| {
            chains
                .last()
                .map(|state| definition_id(&state.definition).clone())
        })
        .flatten();
    Ok(wire::selfreg::FocusChainsResponse {
        chains,
        next,
        version: version(snapshot)?,
    })
}

fn task(
    value: &ctdp::TaskSpec,
) -> Result<wire::selfreg::FocusTaskSpecView, quartz_protocol::ProtocolError> {
    Ok(match value {
        ctdp::TaskSpec::Open => wire::selfreg::FocusTaskSpecView::Open,
        ctdp::TaskSpec::Fixed { duration } => wire::selfreg::FocusTaskSpecView::Fixed {
            duration_ms: positive(*duration)?,
        },
    })
}
pub(super) fn chain_definition(
    value: &ctdp::ChainDefinition,
) -> Result<wire::selfreg::FocusDefinitionView, quartz_protocol::ProtocolError> {
    let hierarchy = value
        .hierarchy
        .as_ref()
        .map(|value| wire::selfreg::FocusHierarchyView {
            version: 1,
            arities: value.arities.clone(),
            requirements: value
                .requirements
                .iter()
                .map(|level| wire::selfreg::FocusLevelRequirementsView {
                    level: level.level,
                    requirements: level
                        .requirements
                        .iter()
                        .map(|requirement| match requirement {
                            ctdp::GroupRequirement::ReservationAfterUnits { positions } => {
                                wire::selfreg::FocusGroupRequirementView::ReservationAfterUnits {
                                    positions: positions
                                        .iter()
                                        .copied()
                                        .map(NonZeroU64::from)
                                        .collect(),
                                }
                            }
                            ctdp::GroupRequirement::UnitTypeTarget { unit_type, count } => {
                                wire::selfreg::FocusGroupRequirementView::UnitTypeTarget {
                                    unit_type: unit_type.clone(),
                                    count: (*count).into(),
                                }
                            }
                        })
                        .collect(),
                })
                .collect(),
        });
    Ok(wire::selfreg::FocusDefinitionView::Chain {
        definition: wire::selfreg::FocusChainDefinitionView {
            version: value.version,
            id: object(&value.id)?,
            name: value.name.clone(),
            marker: value.marker.clone(),
            task: task(&value.task)?,
            observability: value.observability,
            default_unit_type: value.default_unit_type.clone(),
            hierarchy,
            monitor: wire::selfreg::FocusMonitorSettingsView {
                version: value.monitor.version,
                grace_ms: positive(value.monitor.grace)?,
                conditions: value
                    .monitor
                    .conditions
                    .iter()
                    .map(|v| {
                        Ok(match v {
                            ctdp::MonitorCondition::Distraction => {
                                wire::selfreg::FocusMonitorConditionView::Distraction
                            }
                            ctdp::MonitorCondition::Locked { after } => {
                                wire::selfreg::FocusMonitorConditionView::Locked {
                                    after_ms: millis(*after)?,
                                }
                            }
                            ctdp::MonitorCondition::Away { after } => {
                                wire::selfreg::FocusMonitorConditionView::Away {
                                    after_ms: millis(*after)?,
                                }
                            }
                        })
                    })
                    .collect::<Result<_, quartz_protocol::ProtocolError>>()?,
            },
        },
    })
}
pub(super) fn reservation_definition(
    value: &ctdp::ReservationDefinition,
) -> Result<wire::selfreg::FocusDefinitionView, quartz_protocol::ProtocolError> {
    Ok(wire::selfreg::FocusDefinitionView::Reservation {
        definition: wire::selfreg::FocusReservationDefinitionView {
            version: value.version,
            id: object(&value.id)?,
            target_chain: object(&value.target_chain)?,
            stages: value
                .stages
                .iter()
                .map(|stage| {
                    Ok(wire::selfreg::FocusReservationStageView {
                        signal: stage.signal,
                        within_ms: stage.within.map(positive).transpose()?,
                    })
                })
                .collect::<Result<_, quartz_protocol::ProtocolError>>()?,
            per_count_ms: value.per_count.map(positive).transpose()?,
        },
    })
}
pub fn definition_id(
    value: &wire::selfreg::FocusDefinitionView,
) -> &wire::selfreg::ProtocolObjectId {
    match value {
        wire::selfreg::FocusDefinitionView::Chain { definition } => &definition.id,
        wire::selfreg::FocusDefinitionView::Reservation { definition } => &definition.id,
    }
}
fn session(
    value: &ctdp::Session,
) -> Result<wire::selfreg::FocusTaskState, quartz_protocol::ProtocolError> {
    Ok(wire::selfreg::FocusTaskState {
        session_uuid: wire::selfreg::SelfregRequestUuid(value.request_uuid.clone().into()),
        started_at: value.started_at.get(),
        deadline: value.deadline.map(|v| v.get()),
        goal: value.goal.clone(),
        unit_type: value.unit_type.clone(),
        task: task(&value.task)?,
    })
}
fn reservation(
    value: &ctdp::ActiveReservation,
    generation: u64,
    issued_by: wire::selfreg::SelfregRequestUuid,
) -> Result<wire::selfreg::FocusReservationState, quartz_protocol::ProtocolError> {
    Ok(wire::selfreg::FocusReservationState {
        issued_by,
        generation: wire::selfreg::ChainGeneration(generation),
        stage: value.stage.try_into().map_err(internal)?,
        deadline: value.deadline.map(|v| v.get()),
        count: value.count,
    })
}
pub(in crate::core::app::selfreg::calls) fn focus_inputs(
    store: &mut SelfregRead<'_>,
    snapshot: &Snapshot,
    ids: &[&ObjectId],
) -> Result<FocusInputs, quartz_protocol::ProtocolError> {
    let mut pending = Vec::new();
    for id in ids {
        let (task_start, grace_ms) = snapshot
            .ctdp
            .chains()
            .get(id)
            .map(|chain| {
                let start = match &chain.phase {
                    ctdp::ChainPhase::Running(session)
                    | ctdp::ChainPhase::AwaitingJudgment(session) => Some(session.started_at.get()),
                    ctdp::ChainPhase::Ready => None,
                };
                (
                    start,
                    u64::try_from(chain.definition.monitor.grace.as_millis()).ok(),
                )
            })
            .unwrap_or((None, None));
        for violation in snapshot.ctdp.pending(id).map_err(internal)? {
            pending.push(PendingInput {
                pending: violation,
                task_start,
                grace_ms,
            });
        }
    }
    store.focus_inputs(ids, &pending).map_err(internal)
}
pub fn focus(
    inputs: &FocusInputs,
    snapshot: &Snapshot,
    id: &ObjectId,
) -> Result<wire::selfreg::FocusObjectState, quartz_protocol::ProtocolError> {
    let (definition, archived, phase) = if let Some(chain) = snapshot.ctdp.chains().get(id) {
        let phase = match &chain.phase {
            ctdp::ChainPhase::Ready => wire::selfreg::FocusPhase::Ready,
            ctdp::ChainPhase::Running(value) => wire::selfreg::FocusPhase::Running {
                task: session(value)?,
            },
            ctdp::ChainPhase::AwaitingJudgment(value) => {
                wire::selfreg::FocusPhase::AwaitingJudgment {
                    active: wire::selfreg::FocusActivity::Task {
                        task: session(value)?,
                    },
                }
            }
        };
        (
            chain_definition(&chain.definition)?,
            chain.status == ctdp::DefinitionStatus::Archived,
            phase,
        )
    } else if let Some(chain) = snapshot.ctdp.reservations().get(id) {
        let phase = match &chain.phase {
            ctdp::ReservationPhase::Ready => wire::selfreg::FocusPhase::Ready,
            ctdp::ReservationPhase::Waiting(value) => wire::selfreg::FocusPhase::Waiting {
                reservation: reservation(
                    value,
                    chain.generation,
                    inputs
                        .reservations
                        .get(id)
                        .ok_or_else(|| error(quartz_protocol::ErrorKind::Internal))?
                        .parse()
                        .map_err(internal)?,
                )?,
            },
            ctdp::ReservationPhase::AwaitingJudgment(value) => {
                wire::selfreg::FocusPhase::AwaitingJudgment {
                    active: wire::selfreg::FocusActivity::Reservation {
                        reservation: reservation(
                            value,
                            chain.generation,
                            inputs
                                .reservations
                                .get(id)
                                .ok_or_else(|| error(quartz_protocol::ErrorKind::Internal))?
                                .parse()
                                .map_err(internal)?,
                        )?,
                    },
                }
            }
        };
        (
            reservation_definition(&chain.definition)?,
            chain.status == ctdp::DefinitionStatus::Archived,
            phase,
        )
    } else {
        return Err(error(quartz_protocol::ErrorKind::BadRequest));
    };
    let pending = snapshot
        .ctdp
        .pending(id)
        .map_err(internal)?
        .into_iter()
        .map(|p| {
            let stored = inputs
                .pending
                .get(&(id.clone(), p.metadata.request_uuid.clone()))
                .ok_or_else(|| error(quartz_protocol::ErrorKind::Internal))?;
            Ok(wire::selfreg::FocusPendingSuspect {
                summary: Some(stored.summary.clone()),
                target: wire::selfreg::FocusSuspectRefView {
                    object: object(id)?,
                    generation: wire::selfreg::ChainGeneration(p.generation),
                    event_id: wire::selfreg::SelfregEventId(
                        stored.event_id.try_into().map_err(internal)?,
                    ),
                },
                evidence: evidence(stored.available, &p.evidence, &p.metadata.source)?,
                at: p.metadata.context.at.get(),
            })
        })
        .collect::<Result<_, quartz_protocol::ProtocolError>>()?;
    let precedents = snapshot
        .ctdp
        .precedents(id)
        .map_err(internal)?
        .into_iter()
        .map(|p| {
            Ok(wire::selfreg::FocusPrecedent {
                id: p.precedent.id.to_string().parse().map_err(internal)?,
                text: p.precedent.text.clone(),
                machine_condition: p
                    .precedent
                    .machine_condition
                    .as_ref()
                    .map(|reference| rule_reference(&reference.full_name, reference.version))
                    .transpose()?,
                reuse_count: p.reuse_count,
                generation: wire::selfreg::ChainGeneration(p.generation),
            })
        })
        .collect::<Result<_, quartz_protocol::ProtocolError>>()?;
    let hierarchy = snapshot
        .ctdp
        .current_groups(id)
        .map_err(internal)?
        .into_iter()
        .map(|group| {
            let requirements = group
                .requirements
                .into_iter()
                .map(|requirement| match requirement {
                    ctdp::RequirementProgress::ReservationAfterUnits { positions, .. } => {
                        wire::selfreg::FocusRequirementProgress {
                            required: positions.len() as u64,
                            completed: positions
                                .iter()
                                .filter(|p| p.status == ctdp::RequirementStatus::Satisfied)
                                .count() as u64,
                            requirement:
                                wire::selfreg::FocusGroupRequirementView::ReservationAfterUnits {
                                    positions: positions
                                        .iter()
                                        .map(|p| NonZeroU64::from(p.position))
                                        .collect(),
                                },
                        }
                    }
                    ctdp::RequirementProgress::UnitTypeTarget {
                        unit_type,
                        count,
                        completed,
                        ..
                    } => wire::selfreg::FocusRequirementProgress {
                        requirement: wire::selfreg::FocusGroupRequirementView::UnitTypeTarget {
                            unit_type,
                            count: count.into(),
                        },
                        completed,
                        required: count.get().into(),
                    },
                })
                .collect();
            wire::selfreg::FocusLevelProgress {
                level: group.level,
                group: group.group,
                position: group.completed_units,
                arity: group.arity,
                requirements,
            }
        })
        .collect();
    Ok(wire::selfreg::FocusObjectState {
        requires_confirmation: !snapshot.operable(id),
        definition,
        generation: wire::selfreg::ChainGeneration(snapshot.ctdp.generation(id).map_err(internal)?),
        node_number: snapshot.ctdp.nodes(id).map_err(internal)?,
        phase,
        archived,
        pending,
        precedents,
        hierarchy,
        history_complete: !snapshot.incomplete.contains(id),
    })
}
