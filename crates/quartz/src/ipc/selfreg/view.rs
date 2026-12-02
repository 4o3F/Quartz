use super::{bad, error, internal, json};
use crate::{
    core::app::selfreg::Snapshot,
    store::{Store, selfreg as storage},
};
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
    store: &mut Store,
    snapshot: &Snapshot,
    request: wire::FocusChainsRequest,
) -> Result<wire::FocusChainsResponse, wire::ProtocolError> {
    let mut chains = Vec::new();
    let mut used_bytes = FOCUS_PAGE_OVERHEAD_BYTES;
    let mut more = false;
    let ids: std::collections::BTreeSet<_> = snapshot
        .ctdp
        .chains()
        .keys()
        .chain(snapshot.ctdp.reservations().keys())
        .collect();
    for id in ids {
        if request
            .after
            .as_ref()
            .is_some_and(|after| id.as_str() <= after.to_string().as_str())
        {
            continue;
        }
        let state = focus(store, snapshot, id)?;
        if !include(request.archived, state.archived) {
            continue;
        }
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
    Ok(wire::FocusChainsResponse {
        chains,
        next,
        version: version(snapshot)?,
    })
}

fn convert<T: DeserializeOwned>(value: &impl Serialize) -> Result<T, wire::ProtocolError> {
    serde_json::from_value(json(value)?).map_err(internal)
}
pub(super) fn object(value: &ObjectId) -> Result<wire::ProtocolObjectId, wire::ProtocolError> {
    value.as_str().parse().map_err(internal)
}
pub(super) fn version(snapshot: &Snapshot) -> Result<wire::SelfregVersion, wire::ProtocolError> {
    Ok(wire::SelfregVersion(
        snapshot.last_event_id.try_into().map_err(internal)?,
    ))
}
pub(super) fn limit(value: Option<NonZeroU32>) -> usize {
    value.map_or(100, |v| v.get().min(1000)) as usize
}
pub(super) fn include(filter: Option<wire::FocusArchiveFilter>, archived: bool) -> bool {
    match filter.unwrap_or(wire::FocusArchiveFilter::Active) {
        wire::FocusArchiveFilter::Active => !archived,
        wire::FocusArchiveFilter::Archived => archived,
        wire::FocusArchiveFilter::All => true,
    }
}
pub(super) fn day(
    value: &ctdp::LogicalDay,
) -> Result<wire::SelfregLogicalDayView, wire::ProtocolError> {
    Ok(wire::SelfregLogicalDayView {
        date: value.date.parse().map_err(internal)?,
        start_utc_ms: value.start.get(),
        end_utc_ms: value.end.get(),
    })
}
pub(super) fn rsip_day(value: &ctdp::LogicalDay) -> rsip::LogicalDay {
    rsip::LogicalDay {
        date: value.date.clone(),
        start: value.start,
        end: value.end,
    }
}
pub(super) fn policy_day(
    value: &rsip::LogicalDay,
) -> Result<wire::SelfregLogicalDayView, wire::ProtocolError> {
    Ok(wire::SelfregLogicalDayView {
        date: value.date.parse().map_err(internal)?,
        start_utc_ms: value.start.get(),
        end_utc_ms: value.end.get(),
    })
}
pub(super) fn parse_day(
    value: wire::SelfregLogicalDay,
) -> Result<rsip::LogicalDay, wire::ProtocolError> {
    let day = rsip::LogicalDay {
        date: value.date.to_string(),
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
fn task(value: &ctdp::TaskSpec) -> Result<wire::FocusTaskSpecView, wire::ProtocolError> {
    Ok(match value {
        ctdp::TaskSpec::Open => wire::FocusTaskSpecView::Open,
        ctdp::TaskSpec::Fixed { duration } => wire::FocusTaskSpecView::Fixed {
            duration_ms: positive(*duration)?,
        },
    })
}
fn chain_definition(
    value: &ctdp::ChainDefinition,
) -> Result<wire::FocusDefinitionView, wire::ProtocolError> {
    let hierarchy = value
        .hierarchy
        .as_ref()
        .map(|v| {
            let mut value = json(v)?;
            value["version"] = 1.into();
            serde_json::from_value(value).map_err(internal)
        })
        .transpose()?;
    Ok(wire::FocusDefinitionView::Chain {
        definition: wire::FocusChainDefinitionView {
            version: value.version,
            id: object(&value.id)?,
            name: value.name.clone(),
            marker: value.marker.clone(),
            task: task(&value.task)?,
            observability: convert(&value.observability)?,
            default_unit_type: value.default_unit_type.clone(),
            hierarchy,
            monitor: wire::FocusMonitorSettingsView {
                version: value.monitor.version,
                grace_ms: positive(value.monitor.grace)?,
                conditions: value
                    .monitor
                    .conditions
                    .iter()
                    .map(|v| {
                        Ok(match v {
                            ctdp::MonitorCondition::Distraction => {
                                wire::FocusMonitorConditionView::Distraction
                            }
                            ctdp::MonitorCondition::Locked { after } => {
                                wire::FocusMonitorConditionView::Locked {
                                    after_ms: millis(*after)?,
                                }
                            }
                            ctdp::MonitorCondition::Away { after } => {
                                wire::FocusMonitorConditionView::Away {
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
) -> Result<wire::FocusDefinitionView, wire::ProtocolError> {
    Ok(wire::FocusDefinitionView::Reservation {
        definition: wire::FocusReservationDefinitionView {
            version: value.version,
            id: object(&value.id)?,
            target_chain: object(&value.target_chain)?,
            stages: value
                .stages
                .iter()
                .map(|stage| {
                    Ok(wire::FocusReservationStageView {
                        signal: convert(&stage.signal)?,
                        within_ms: stage.within.map(positive).transpose()?,
                    })
                })
                .collect::<Result<_, wire::ProtocolError>>()?,
            per_count_ms: value.per_count.map(positive).transpose()?,
        },
    })
}
pub(super) fn definition_id(value: &wire::FocusDefinitionView) -> &wire::ProtocolObjectId {
    match value {
        wire::FocusDefinitionView::Chain { definition } => &definition.id,
        wire::FocusDefinitionView::Reservation { definition } => &definition.id,
    }
}
fn session(value: &ctdp::Session) -> Result<wire::FocusTaskState, wire::ProtocolError> {
    Ok(wire::FocusTaskState {
        session_uuid: value.request_uuid.to_string().parse().map_err(internal)?,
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
    issued_by: wire::SelfregRequestUuid,
) -> Result<wire::FocusReservationState, wire::ProtocolError> {
    Ok(wire::FocusReservationState {
        issued_by,
        generation: wire::ChainGeneration(generation),
        stage: value.stage.try_into().map_err(internal)?,
        deadline: value.deadline.map(|v| v.get()),
        count: value.count,
    })
}
fn evidence(
    store: &mut Store,
    request: &quartz_domain::selfreg::signal::RequestId,
    value: &Evidence,
    source: &SignalSource,
) -> Result<wire::SelfregEvidenceView, wire::ProtocolError> {
    if !store
        .with_selfreg_writer(|conn| storage::redaction::evidence_available(conn, request, value))
        .map_err(internal)?
    {
        return Ok(wire::SelfregEvidenceView::Deleted);
    }
    Ok(match value {
        Evidence::None => wire::SelfregEvidenceView::None,
        Evidence::FactRange { first, last } => wire::SelfregEvidenceView::Facts {
            fact_kind: wire::SelfregFactKind::Foreground,
            first: first.get(),
            last: last.get(),
        },
        Evidence::AvailabilityRange { first, last } => wire::SelfregEvidenceView::Facts {
            fact_kind: wire::SelfregFactKind::Availability,
            first: first.get(),
            last: last.get(),
        },
        Evidence::External { observation } => match source {
            SignalSource::External(id) => wire::SelfregEvidenceView::External {
                source_id: id.to_string().parse().map_err(internal)?,
                observation: match observation {
                    Observation::Present => wire::ExternalObservationView::Present,
                    Observation::Absent => wire::ExternalObservationView::Absent,
                    Observation::Count(value) => {
                        wire::ExternalObservationView::Count { value: *value }
                    }
                    Observation::Duration(duration) => wire::ExternalObservationView::Duration {
                        duration_ms: millis(*duration)?,
                    },
                },
            },
            _ => wire::SelfregEvidenceView::None,
        },
    })
}
pub(super) fn focus(
    store: &mut Store,
    snapshot: &Snapshot,
    id: &ObjectId,
) -> Result<wire::FocusObjectState, wire::ProtocolError> {
    let (definition, archived, phase) = if let Some(chain) = snapshot.ctdp.chains().get(id) {
        let phase = match &chain.phase {
            ctdp::ChainPhase::Ready => wire::FocusPhase::Ready,
            ctdp::ChainPhase::Running(value) => wire::FocusPhase::Running {
                task: session(value)?,
            },
            ctdp::ChainPhase::AwaitingJudgment(value) => wire::FocusPhase::AwaitingJudgment {
                active: wire::FocusActivity::Task {
                    task: session(value)?,
                },
            },
        };
        (
            chain_definition(&chain.definition)?,
            chain.status == ctdp::DefinitionStatus::Archived,
            phase,
        )
    } else if let Some(chain) = snapshot.ctdp.reservations().get(id) {
        let phase = match &chain.phase {
            ctdp::ReservationPhase::Ready => wire::FocusPhase::Ready,
            ctdp::ReservationPhase::Waiting(value) => wire::FocusPhase::Waiting {
                reservation: reservation(
                    value,
                    chain.generation,
                    store
                        .with_selfreg_writer(|conn| storage::reservation_request(conn, id))
                        .map_err(internal)?
                        .parse()
                        .map_err(internal)?,
                )?,
            },
            ctdp::ReservationPhase::AwaitingJudgment(value) => wire::FocusPhase::AwaitingJudgment {
                active: wire::FocusActivity::Reservation {
                    reservation: reservation(
                        value,
                        chain.generation,
                        store
                            .with_selfreg_writer(|conn| storage::reservation_request(conn, id))
                            .map_err(internal)?
                            .parse()
                            .map_err(internal)?,
                    )?,
                },
            },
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
            let event_id = store
                .with_selfreg_writer(|conn| storage::suspect_event_id(conn, id, p.id.as_str()))
                .map_err(internal)?;
            let (task_start, grace_ms) = snapshot
                .ctdp
                .chains()
                .get(id)
                .map(|chain| {
                    let start = match &chain.phase {
                        ctdp::ChainPhase::Running(session)
                        | ctdp::ChainPhase::AwaitingJudgment(session) => {
                            Some(session.started_at.get())
                        }
                        ctdp::ChainPhase::Ready => None,
                    };
                    (
                        start,
                        u64::try_from(chain.definition.monitor.grace.as_millis()).ok(),
                    )
                })
                .unwrap_or((None, None));
            let summary = store
                .with_selfreg_writer(|connection| {
                    storage::notice::summary(connection, p, task_start, grace_ms)
                })
                .map_err(internal)?;
            Ok(wire::FocusPendingSuspect {
                summary: Some(summary),
                target: wire::FocusSuspectRefView {
                    object: object(id)?,
                    generation: wire::ChainGeneration(p.generation),
                    event_id: wire::SelfregEventId(event_id.try_into().map_err(internal)?),
                },
                evidence: evidence(
                    store,
                    &p.metadata.request_uuid,
                    &p.evidence,
                    &p.metadata.source,
                )?,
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
            Ok(wire::FocusPrecedent {
                id: p.precedent.id.to_string().parse().map_err(internal)?,
                text: p.precedent.text.clone(),
                machine_condition: p
                    .precedent
                    .machine_condition
                    .as_ref()
                    .map(convert)
                    .transpose()?,
                reuse_count: p.reuse_count,
                generation: wire::ChainGeneration(p.generation),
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
                        wire::FocusRequirementProgress {
                            required: positions.len() as u64,
                            completed: positions
                                .iter()
                                .filter(|p| p.status == ctdp::RequirementStatus::Satisfied)
                                .count() as u64,
                            requirement: wire::FocusGroupRequirementView::ReservationAfterUnits {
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
                    } => wire::FocusRequirementProgress {
                        requirement: wire::FocusGroupRequirementView::UnitTypeTarget {
                            unit_type,
                            count: count.into(),
                        },
                        completed,
                        required: count.get().into(),
                    },
                })
                .collect();
            wire::FocusLevelProgress {
                level: group.level,
                group: group.group,
                position: group.completed_units,
                arity: group.arity,
                requirements,
            }
        })
        .collect();
    Ok(wire::FocusObjectState {
        requires_confirmation: !snapshot.operable(id),
        definition,
        generation: wire::ChainGeneration(snapshot.ctdp.generation(id).map_err(internal)?),
        node_number: snapshot.ctdp.nodes(id).map_err(internal)?,
        phase,
        archived,
        pending,
        precedents,
        hierarchy,
        history_complete: !snapshot.incomplete.contains(id),
    })
}
pub(super) fn policy(
    state: &rsip::State,
    value: &rsip::PolicyState,
) -> Result<wire::PolicyState, wire::ProtocolError> {
    Ok(wire::PolicyState {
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
                Ok(wire::PolicyGroupView {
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
pub(super) fn result(value: rsip::SettlementResult) -> wire::PolicyCheckResult {
    match value {
        rsip::SettlementResult::Satisfied => wire::PolicyCheckResult::Satisfied,
        rsip::SettlementResult::Unsatisfied => wire::PolicyCheckResult::Unsatisfied,
        rsip::SettlementResult::Pending => wire::PolicyCheckResult::Unknown,
    }
}
pub(super) fn suggestion(
    policy: &rsip::PolicyState,
    value: &rsip::Suggestion,
) -> Result<wire::PolicySuggestion, wire::ProtocolError> {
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
    Ok(wire::PolicySuggestion {
        policy: object(&policy.definition.id)?,
        configuration_version: value.metadata.configuration_version,
        check,
        logical_day: policy_day(&value.day)?,
        result: result(value.result),
        evidence: wire::PolicyCheckEvidence {
            first_fact,
            last_fact,
            duration_ms,
            active_time: None,
        },
        unknown: vec![],
    })
}
pub(super) fn summary(
    snapshot: Option<&Snapshot>,
    context: &ctdp::Context,
    instance_id: wire::InstanceId,
) -> Result<wire::SelfregSnapshot, wire::ProtocolError> {
    let mut summary = wire::SelfregSnapshot {
        toast_feedback: None,
        hotkey_status: Vec::new(),
        instance_id,
        version: wire::SelfregVersion(0),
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
            summary.focus.push(wire::SelfregFocusSummary {
                object: object(id)?,
                generation: wire::ChainGeneration(snapshot.ctdp.generation(id).map_err(internal)?),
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
            summary.policies.push(wire::SelfregPolicySummary {
                object: object(&p.definition.id)?,
                internalized_days: p.internalized_days,
                result: if !snapshot.operable(&p.definition.id) {
                    wire::PolicyCheckResult::Unknown
                } else {
                    snapshot
                        .rsip
                        .settlement(&p.definition.id, &rsip_day(&context.logical_day))
                        .map(result)
                        .unwrap_or(wire::PolicyCheckResult::Unknown)
                },
            });
        }
    }
    Ok(summary)
}
pub(super) fn history(
    store: &mut Store,
    snapshot: &Snapshot,
    request: (
        Option<wire::ProtocolObjectId>,
        Option<wire::SelfregEventId>,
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
        .with_selfreg_writer(|conn| {
            storage::history_page(
                conn,
                protocol,
                id.as_ref().map(ToString::to_string).as_deref(),
                after,
                limit(size) as u32 + 1,
            )
        })
        .map_err(internal)?;
    let mut events = Vec::new();
    let mut used_bytes = FOCUS_PAGE_OVERHEAD_BYTES;
    let mut more = false;
    for row in rows {
        if events.len() >= limit(size) {
            more = true;
            break;
        }
        let value = json(&row.event)?;
        let e = &value["event"];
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
                        _ => &m.context.logical_day,
                    })?,
                    m.configuration_version,
                    m.generation,
                )
            }
        };
        let evidence_value: Evidence = e
            .get("evidence")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(internal)?
            .unwrap_or(Evidence::None);
        let source = match metadata.source {
            SignalSource::User => wire::SelfregSignalSource::User,
            SignalSource::Hotkey => wire::SelfregSignalSource::Hotkey,
            SignalSource::Tray => wire::SelfregSignalSource::Tray,
            SignalSource::Cli => wire::SelfregSignalSource::Cli,
            SignalSource::Monitor => wire::SelfregSignalSource::Monitor,
            SignalSource::External(_) => wire::SelfregSignalSource::External {
                source_id: row
                    .source_uuid
                    .as_ref()
                    .map(|id| id.parse())
                    .transpose()
                    .map_err(internal)?,
            },
        };
        let event = wire::SelfregEventRecord {
            id: wire::SelfregEventId(row.id.try_into().map_err(internal)?),
            object: object(metadata.object)?,
            kind: row.kind,
            at: metadata.at.get(),
            logical_day: context,
            configuration_version,
            generation: wire::ChainGeneration(generation),
            source,
            evidence: evidence(
                store,
                metadata.request_uuid,
                &evidence_value,
                metadata.source,
            )?,
            payload: wire::SelfregEventPayload {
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
    json(wire::SelfregHistoryResponse {
        events,
        next,
        version: version(snapshot)?,
        history_complete,
    })
}
