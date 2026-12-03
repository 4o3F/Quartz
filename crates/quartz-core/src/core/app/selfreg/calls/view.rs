use super::{bad, error, internal, json};
use crate::{
    core::app::selfreg::Snapshot,
    store::selfreg::{
        self as storage,
        read::{FocusInputs, PendingInput, SelfregRead},
    },
};
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::{
    ctdp, rsip,
    signal::{Evidence, ObjectId, Observation, SignalSource},
};
use quartz_protocol as wire;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

const MAX_FOCUS_PAGE_BYTES: usize = 768 * 1024;
const FOCUS_PAGE_OVERHEAD_BYTES: usize = 256;

pub(super) fn chains(
    store: &mut SelfregRead<'_>,
    snapshot: &Snapshot,
    request: wire::selfreg::FocusChainsRequest,
) -> Result<wire::selfreg::FocusChainsResponse, wire::ProtocolError> {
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
        let bytes = crate::query::JsonBytes::measure(&state).map_err(internal)? + 1;
        if chains.len() >= limit(request.limit)
            || used_bytes.saturating_add(bytes) > MAX_FOCUS_PAGE_BYTES
        {
            if chains.is_empty() {
                return Err(error(wire::ErrorKind::PageTooLarge));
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

fn convert<T: DeserializeOwned>(value: &impl Serialize) -> Result<T, wire::ProtocolError> {
    serde_json::from_value(json(value)?).map_err(internal)
}
pub(super) fn object(
    value: &ObjectId,
) -> Result<wire::selfreg::ProtocolObjectId, wire::ProtocolError> {
    Ok(wire::selfreg::ProtocolObjectId(value.clone().into()))
}
pub(super) fn version(
    snapshot: &Snapshot,
) -> Result<wire::selfreg::SelfregVersion, wire::ProtocolError> {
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
) -> Result<wire::selfreg::SelfregLogicalDayView, wire::ProtocolError> {
    Ok(wire::selfreg::SelfregLogicalDayView {
        date: value.date,
        start_utc_ms: value.start.get(),
        end_utc_ms: value.end.get(),
    })
}
pub(super) fn rsip_day(value: &common::LogicalDay) -> common::LogicalDay {
    common::LogicalDay {
        date: value.date,
        start: value.start,
        end: value.end,
    }
}
pub(super) fn policy_day(
    value: &common::LogicalDay,
) -> Result<wire::selfreg::SelfregLogicalDayView, wire::ProtocolError> {
    Ok(wire::selfreg::SelfregLogicalDayView {
        date: value.date,
        start_utc_ms: value.start.get(),
        end_utc_ms: value.end.get(),
    })
}
pub(super) fn parse_day(
    value: wire::selfreg::SelfregLogicalDay,
) -> Result<common::LogicalDay, wire::ProtocolError> {
    let day = common::LogicalDay {
        date: value.date,
        start: quartz_domain::selfreg::signal::UtcMillis::new(value.start_utc_ms),
        end: quartz_domain::selfreg::signal::UtcMillis::new(value.end_utc_ms),
    };
    if day.start >= day.end {
        return Err(error(wire::ErrorKind::BadRequest));
    }
    Ok(day)
}

fn millis(duration: Duration) -> Result<u64, wire::ProtocolError> {
    duration.as_millis().try_into().map_err(internal)
}
fn positive(duration: Duration) -> Result<NonZeroU64, wire::ProtocolError> {
    NonZeroU64::new(millis(duration)?).ok_or_else(|| error(wire::ErrorKind::Internal))
}
fn task(value: &ctdp::TaskSpec) -> Result<wire::selfreg::FocusTaskSpecView, wire::ProtocolError> {
    Ok(match value {
        ctdp::TaskSpec::Open => wire::selfreg::FocusTaskSpecView::Open,
        ctdp::TaskSpec::Fixed { duration } => wire::selfreg::FocusTaskSpecView::Fixed {
            duration_ms: positive(*duration)?,
        },
    })
}
fn chain_definition(
    value: &ctdp::ChainDefinition,
) -> Result<wire::selfreg::FocusDefinitionView, wire::ProtocolError> {
    let hierarchy = value
        .hierarchy
        .as_ref()
        .map(|v| {
            let mut value = json(v)?;
            value["version"] = 1.into();
            serde_json::from_value(value).map_err(internal)
        })
        .transpose()?;
    Ok(wire::selfreg::FocusDefinitionView::Chain {
        definition: wire::selfreg::FocusChainDefinitionView {
            version: value.version,
            id: object(&value.id)?,
            name: value.name.clone(),
            marker: value.marker.clone(),
            task: task(&value.task)?,
            observability: convert(&value.observability)?,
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
                    .collect::<Result<_, wire::ProtocolError>>()?,
            },
        },
    })
}
fn reservation_definition(
    value: &ctdp::ReservationDefinition,
) -> Result<wire::selfreg::FocusDefinitionView, wire::ProtocolError> {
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
                        signal: convert(&stage.signal)?,
                        within_ms: stage.within.map(positive).transpose()?,
                    })
                })
                .collect::<Result<_, wire::ProtocolError>>()?,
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
fn session(value: &ctdp::Session) -> Result<wire::selfreg::FocusTaskState, wire::ProtocolError> {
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
) -> Result<wire::selfreg::FocusReservationState, wire::ProtocolError> {
    Ok(wire::selfreg::FocusReservationState {
        issued_by,
        generation: wire::selfreg::ChainGeneration(generation),
        stage: value.stage.try_into().map_err(internal)?,
        deadline: value.deadline.map(|v| v.get()),
        count: value.count,
    })
}
fn evidence(
    available: bool,
    value: &Evidence,
    source: &SignalSource,
) -> Result<wire::selfreg::SelfregEvidenceView, wire::ProtocolError> {
    if !available {
        return Ok(wire::selfreg::SelfregEvidenceView::Deleted);
    }
    Ok(match value {
        Evidence::None => wire::selfreg::SelfregEvidenceView::None,
        Evidence::FactRange { first, last } => wire::selfreg::SelfregEvidenceView::Facts {
            fact_kind: wire::selfreg::SelfregFactKind::Foreground,
            first: first.get(),
            last: last.get(),
        },
        Evidence::AvailabilityRange { first, last } => wire::selfreg::SelfregEvidenceView::Facts {
            fact_kind: wire::selfreg::SelfregFactKind::Availability,
            first: first.get(),
            last: last.get(),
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
pub(super) fn focus_inputs(
    store: &mut SelfregRead<'_>,
    snapshot: &Snapshot,
    ids: &[&ObjectId],
) -> Result<FocusInputs, wire::ProtocolError> {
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
) -> Result<wire::selfreg::FocusObjectState, wire::ProtocolError> {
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
                        .ok_or_else(|| error(wire::ErrorKind::Internal))?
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
                                .ok_or_else(|| error(wire::ErrorKind::Internal))?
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
        return Err(error(wire::ErrorKind::BadRequest));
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
                .ok_or_else(|| error(wire::ErrorKind::Internal))?;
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
        .collect::<Result<_, wire::ProtocolError>>()?;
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
                    .map(convert)
                    .transpose()?,
                reuse_count: p.reuse_count,
                generation: wire::selfreg::ChainGeneration(p.generation),
            })
        })
        .collect::<Result<_, wire::ProtocolError>>()?;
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
pub fn policy(
    state: &rsip::State,
    value: &rsip::PolicyState,
) -> Result<wire::selfreg::PolicyState, wire::ProtocolError> {
    Ok(wire::selfreg::PolicyState {
        definition: convert(&value.definition)?,
        configuration_version: value.configuration_version,
        generation: value.generation,
        parent: match &value.placement {
            rsip::Placement::Lit { parent } => parent.as_ref().map(object).transpose()?,
            rsip::Placement::Library => None,
        },
        lit: matches!(value.placement, rsip::Placement::Lit { .. }),
        archived: value.status == rsip::PolicyStatus::Archived,
        internalized_days: value.internalized_days,
        strength: value.strength,
        last_strengthened: value.last_strengthened.clone(),
        frozen_ranges: convert(&value.frozen_ranges)?,
        latest_satisfied: state.latest_satisfied(&value.definition.id),
        member_of: value.member_of.as_ref().map(object).transpose()?,
        failed: value.failed,
        group: value
            .group
            .as_ref()
            .map(|group| {
                Ok(wire::selfreg::PolicyGroupView {
                    tolerance: group.tolerance,
                    members: group
                        .members
                        .iter()
                        .map(|id| {
                            let member = state.policy(id).map_err(super::internal)?;
                            policy(state, member)
                        })
                        .collect::<Result<_, wire::ProtocolError>>()?,
                })
            })
            .transpose()?,
    })
}
pub(super) fn result(value: rsip::SettlementResult) -> wire::selfreg::PolicyCheckResult {
    match value {
        rsip::SettlementResult::Satisfied => wire::selfreg::PolicyCheckResult::Satisfied,
        rsip::SettlementResult::Unsatisfied => wire::selfreg::PolicyCheckResult::Unsatisfied,
        rsip::SettlementResult::Pending => wire::selfreg::PolicyCheckResult::Unknown,
    }
}
pub(super) fn suggestion(
    policy: &rsip::PolicyState,
    value: &rsip::Suggestion,
) -> Result<wire::selfreg::PolicySuggestion, wire::ProtocolError> {
    let (first_fact, last_fact, duration_ms) = match &value.evidence {
        Evidence::FactRange { first, last } | Evidence::AvailabilityRange { first, last } => {
            (Some(first.get()), Some(last.get()), 0)
        }
        Evidence::External {
            observation: Observation::Duration(duration),
        } => (None, None, millis(*duration)?),
        _ => (None, None, 0),
    };
    let check = match &policy.definition.evaluation {
        rsip::EvaluationMode::Manual => None,
        rsip::EvaluationMode::Automatic { check }
        | rsip::EvaluationMode::AutomaticSuggestion { check } => Some(convert(check)?),
    };
    Ok(wire::selfreg::PolicySuggestion {
        policy: object(&policy.definition.id)?,
        configuration_version: value.metadata.common.configuration_version,
        check,
        logical_day: policy_day(&value.day)?,
        result: result(value.result),
        evidence: wire::selfreg::PolicyCheckEvidence {
            first_fact,
            last_fact,
            duration_ms,
            active_time: None,
        },
        unknown: vec![],
    })
}
pub fn summary(
    snapshot: Option<&Snapshot>,
    context: &common::Context,
    instance_id: wire::InstanceId,
) -> Result<wire::selfreg::SelfregSnapshot, wire::ProtocolError> {
    let mut summary = wire::selfreg::SelfregSnapshot {
        toast_feedback: None,
        hotkey_status: Vec::new(),
        instance_id,
        version: wire::selfreg::SelfregVersion(0),
        enabled: snapshot.is_some(),
        focus: vec![],
        policies: vec![],
        pending_count: 0,
        logical_day: day(&context.logical_day)?,
    };
    if let Some(snapshot) = snapshot {
        summary.version = version(snapshot)?;
        for id in snapshot
            .ctdp
            .chains()
            .keys()
            .chain(snapshot.ctdp.reservations().keys())
        {
            let archived = snapshot.ctdp.chains().get(id).map_or_else(
                || snapshot.ctdp.reservations()[id].status,
                |chain| chain.status,
            ) == ctdp::DefinitionStatus::Archived;
            if archived {
                continue;
            }
            let deadline = snapshot
                .ctdp
                .chains()
                .get(id)
                .and_then(|c| match &c.phase {
                    ctdp::ChainPhase::Ready => None,
                    ctdp::ChainPhase::Running(s) | ctdp::ChainPhase::AwaitingJudgment(s) => {
                        s.deadline
                    }
                })
                .or_else(|| {
                    snapshot
                        .ctdp
                        .reservations()
                        .get(id)
                        .and_then(|c| match &c.phase {
                            ctdp::ReservationPhase::Ready => None,
                            ctdp::ReservationPhase::Waiting(s)
                            | ctdp::ReservationPhase::AwaitingJudgment(s) => s.deadline,
                        })
                });
            let pending_count = snapshot.ctdp.pending(id).map_err(internal)?.len() as u64;
            summary.pending_count = summary
                .pending_count
                .checked_add(pending_count)
                .ok_or_else(|| error(wire::ErrorKind::Internal))?;
            summary.focus.push(wire::selfreg::SelfregFocusSummary {
                object: object(id)?,
                generation: wire::selfreg::ChainGeneration(
                    snapshot.ctdp.generation(id).map_err(internal)?,
                ),
                node_number: snapshot.ctdp.nodes(id).map_err(internal)?,
                deadline: deadline.map(|v| v.get()),
                pending_count,
            });
        }
        for p in snapshot
            .rsip
            .policies()
            .values()
            .filter(|p| p.status == rsip::PolicyStatus::Active)
        {
            summary.policies.push(wire::selfreg::SelfregPolicySummary {
                object: object(&p.definition.id)?,
                internalized_days: p.internalized_days,
                result: if !snapshot.operable(&p.definition.id) {
                    wire::selfreg::PolicyCheckResult::Unknown
                } else {
                    snapshot
                        .rsip
                        .settlement(&p.definition.id, &rsip_day(&context.logical_day))
                        .map(result)
                        .unwrap_or(wire::selfreg::PolicyCheckResult::Unknown)
                },
            });
        }
    }
    Ok(summary)
}
pub fn history(
    store: &mut SelfregRead<'_>,
    snapshot: &Snapshot,
    request: (
        Option<wire::selfreg::ProtocolObjectId>,
        Option<wire::selfreg::SelfregEventId>,
        Option<NonZeroU32>,
    ),
    protocol: storage::HistoryProtocol,
) -> Result<serde_json::Value, wire::ProtocolError> {
    let (id, after, size) = request;
    let relevant: Vec<_> = match protocol {
        storage::HistoryProtocol::Focus => snapshot
            .ctdp
            .chains()
            .keys()
            .chain(snapshot.ctdp.reservations().keys())
            .collect(),
        storage::HistoryProtocol::Policy => snapshot.rsip.policies().keys().collect(),
    };
    let history_complete = relevant
        .into_iter()
        .filter(|object| {
            id.as_ref()
                .is_none_or(|id| id.to_string() == object.as_str())
        })
        .all(|object| !snapshot.incomplete.contains(object));
    let after = after
        .map(|id| i64::try_from(id.0))
        .transpose()
        .map_err(bad)?;
    let rows = store
        .history_page(
            protocol,
            id.as_ref().map(ToString::to_string).as_deref(),
            after,
            limit(size) as u32 + 1,
        )
        .map_err(internal)?;
    let evidence_inputs = rows
        .iter()
        .map(|row| {
            let value = json(&row.event)?;
            let evidence: Evidence = value["event"]
                .get("evidence")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(internal)?
                .unwrap_or(Evidence::None);
            Ok((row.event.metadata().request_uuid.clone(), evidence))
        })
        .collect::<Result<Vec<_>, wire::ProtocolError>>()?;
    let availability = store
        .evidence_availability(&evidence_inputs)
        .map_err(internal)?;
    let mut events = Vec::new();
    let mut used_bytes = FOCUS_PAGE_OVERHEAD_BYTES;
    let mut more = false;
    for ((row, (_, evidence_value)), available) in
        rows.into_iter().zip(evidence_inputs).zip(availability)
    {
        if events.len() >= limit(size) {
            more = true;
            break;
        }
        let value = json(&row.event)?;
        let metadata = row.event.metadata();
        let (context, configuration_version, generation) = match &row.event {
            storage::Event::HistoryRedacted {
                metadata,
                generation,
                ..
            } => (
                day(&metadata.context.logical_day)?,
                metadata.configuration_version,
                *generation,
            ),
            storage::Event::Ctdp(event) => {
                let m = event.metadata();
                (
                    day(&m.context.logical_day)?,
                    m.configuration_version,
                    row.generation,
                )
            }
            storage::Event::Rsip(event) => {
                let m = event.metadata();
                (
                    policy_day(match event {
                        rsip::Event::EvidenceRecorded { day: Some(day), .. }
                        | rsip::Event::PolicyGroupMemberFailed { day, .. }
                        | rsip::Event::PolicyStrengthReset { day, .. }
                        | rsip::Event::PolicySettled { day, .. }
                        | rsip::Event::SettlementDeferred { day, .. } => day,
                        _ => &m.common.context.logical_day,
                    })?,
                    m.common.configuration_version,
                    m.generation,
                )
            }
        };
        let source = match metadata.source {
            SignalSource::User => wire::selfreg::SelfregSignalSource::User,
            SignalSource::Hotkey => wire::selfreg::SelfregSignalSource::Hotkey,
            SignalSource::Tray => wire::selfreg::SelfregSignalSource::Tray,
            SignalSource::Cli => wire::selfreg::SelfregSignalSource::Cli,
            SignalSource::Monitor => wire::selfreg::SelfregSignalSource::Monitor,
            SignalSource::External(_) => wire::selfreg::SelfregSignalSource::External {
                source_id: row
                    .source_uuid
                    .as_ref()
                    .map(|id| id.parse())
                    .transpose()
                    .map_err(internal)?,
            },
        };
        let event = wire::selfreg::SelfregEventRecord {
            id: wire::selfreg::SelfregEventId(row.id.try_into().map_err(internal)?),
            object: object(metadata.object)?,
            kind: row.kind,
            at: metadata.at.get(),
            logical_day: context,
            configuration_version,
            generation: wire::selfreg::ChainGeneration(generation),
            source,
            evidence: evidence(available, &evidence_value, metadata.source)?,
            payload: wire::selfreg::SelfregEventPayload {
                version: storage::PAYLOAD_VERSION,
                data: value,
            },
        };
        let bytes = crate::query::JsonBytes::measure(&event).map_err(internal)? + 1;
        if used_bytes.saturating_add(bytes) > MAX_FOCUS_PAGE_BYTES {
            if events.is_empty() {
                return Err(error(wire::ErrorKind::PageTooLarge));
            }
            more = true;
            break;
        }
        used_bytes += bytes;
        events.push(event);
    }
    let next = more.then(|| events.last().map(|event| event.id)).flatten();
    json(wire::selfreg::SelfregHistoryResponse {
        events,
        next,
        version: version(snapshot)?,
        history_complete,
    })
}
