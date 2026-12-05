//! Compact snapshot summaries for focus and policy status.
use super::{Snapshot, common, ctdp, day, error, internal, object, result, rsip, version, wire};

pub fn summary(
    snapshot: Option<&Snapshot>,
    context: &common::Context,
    instance_id: wire::InstanceId,
) -> Result<wire::selfreg::SelfregSnapshot, quartz_protocol::ProtocolError> {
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
            let status = snapshot
                .ctdp
                .chains()
                .get(id)
                .map(|chain| chain.status)
                .or_else(|| {
                    snapshot
                        .ctdp
                        .reservations()
                        .get(id)
                        .map(|reservation| reservation.status)
                })
                .ok_or_else(|| error(quartz_protocol::ErrorKind::Internal))?;
            let archived = status == ctdp::DefinitionStatus::Archived;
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
                .ok_or_else(|| error(quartz_protocol::ErrorKind::Internal))?;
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
                        .settlement(&p.definition.id, &context.logical_day)
                        .map(result)
                        .unwrap_or(wire::selfreg::PolicyCheckResult::Unknown)
                },
            });
        }
    }
    Ok(summary)
}
