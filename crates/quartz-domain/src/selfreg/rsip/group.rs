//! 国策组成员、容错与重新点亮。
use super::{
    Error, Event, Placement, PolicyStatus, SettlementResult, State, UserAction, UserCommand,
    metadata, next, settlement, tree,
};
use crate::selfreg::common::{Context, LogicalDay};
use crate::selfreg::signal::{ObjectId, SignalSource};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// 成员是独立国策，不占用组节点的树子节点。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyGroup {
    pub members: Vec<ObjectId>,
    pub tolerance: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FailedPeriod {
    generation: u64,
    from: Date,
    until: Option<Date>,
}

impl State {
    pub(super) fn member_failed_on(
        &self,
        object: &ObjectId,
        day: &LogicalDay,
    ) -> Result<bool, Error> {
        let generation = self.generation_on(object, day)?;
        Ok(self.policy(object)?.failed_periods.iter().any(|period| {
            period.generation == generation
                && period.from <= day.date
                && period.until.as_ref().is_none_or(|until| day.date < *until)
        }))
    }

    /// 根据成员的最终结算和失败状态计算组的每日结果。
    pub fn group_result(
        &self,
        object: &ObjectId,
        day: &LogicalDay,
    ) -> Result<SettlementResult, Error> {
        self.check_day(day)?;
        let group = self
            .policy(object)?
            .group
            .as_ref()
            .ok_or(Error::InvalidGroupMembers)?;
        let mut failed = 0_u64;
        for id in &group.members {
            let member = self.policy(id)?;
            if self.member_failed_on(id, day)? {
                failed += 1;
            } else if !member.frozen_on(&day.date)
                && self.settlement(id, day)? == SettlementResult::Pending
            {
                return Ok(SettlementResult::Pending);
            }
        }
        Ok(if failed <= group.tolerance {
            SettlementResult::Satisfied
        } else {
            SettlementResult::Unsatisfied
        })
    }
}

pub(super) fn decide(
    state: &State,
    command: &UserCommand,
    context: &Context,
) -> Result<Event, Error> {
    match &command.action {
        UserAction::GroupCreate {
            definition,
            members,
            tolerance,
            parent,
        } => Ok(Event::PolicyGroupCreated {
            metadata: super::EventMetadata {
                common: crate::selfreg::common::EventMetadata {
                    object: definition.id.clone(),
                    context: context.clone(),
                    request_uuid: command.request_uuid.clone(),
                    source: SignalSource::User,
                    signal_at: None,
                    configuration_version: 1,
                },
                generation: 1,
                state_version: next(state.version())?,
            },
            definition: definition.clone(),
            members: members.clone(),
            tolerance: *tolerance,
            parent: parent.clone(),
        }),
        UserAction::GroupRelightMember { group, member } => Ok(Event::PolicyGroupMemberRelit {
            metadata: metadata(state, group, command, context)?,
            member: member.clone(),
        }),
        _ => Err(Error::InvalidEvent),
    }
}

pub(super) fn apply(state: &mut State, event: &Event) -> Result<(), Error> {
    let m = event.metadata();
    match event {
        Event::PolicyGroupCreated {
            definition,
            members,
            tolerance,
            parent,
            ..
        } => {
            if members.len() < 2 || members.iter().collect::<BTreeSet<_>>().len() != members.len() {
                return Err(Error::InvalidGroupMembers);
            }
            if *tolerance >= members.len() as u64 {
                return Err(Error::InvalidGroupTolerance);
            }
            for id in members {
                let member = state.policy(id).map_err(|_| Error::InvalidGroupMembers)?;
                if member.status != PolicyStatus::Active
                    || member.placement != Placement::Library
                    || member.member_of.is_some()
                    || member.group.is_some()
                {
                    return Err(Error::InvalidGroupMembers);
                }
            }
            if definition.strengthenable.is_some()
                || definition.evaluation != super::EvaluationMode::Manual
                || m.generation != 1
            {
                return Err(Error::InvalidDefinition);
            }
            let mut created = m.clone();
            created.generation = 0;
            tree::apply(
                state,
                &Event::PolicyCreated {
                    metadata: created,
                    definition: definition.clone(),
                },
            )?;
            tree::apply(
                state,
                &Event::PolicyLit {
                    metadata: m.clone(),
                    parent: parent.clone(),
                    explanation: None,
                },
            )?;
            state
                .policies
                .get_mut(&m.common.object)
                .ok_or(Error::UnknownPolicy)?
                .group = Some(PolicyGroup {
                members: members.clone(),
                tolerance: *tolerance,
            });
            for id in members {
                let member = state.policies.get_mut(id).ok_or(Error::UnknownPolicy)?;
                if m.common.context.at < member.created_at
                    || member
                        .activations
                        .last()
                        .and_then(|a| a.ended_at)
                        .is_some_and(|end| m.common.context.at < end)
                {
                    return Err(Error::TimeOrder);
                }
                member.generation = next(member.generation)?;
                member.member_of = Some(m.common.object.clone());
                member.placement = Placement::Lit { parent: None };
                member.failed = false;
                member.strength = 0;
                member.activations.push(tree::Activation {
                    generation: member.generation,
                    started_at: m.common.context.at,
                    ended_at: None,
                    order: m.state_version,
                });
            }
        }
        Event::PolicyGroupMemberFailed { day, group, .. } => {
            let member = state.policy(&m.common.object)?;
            if member.member_of.as_ref() != Some(group)
                || member.failed
                || state.active_generation(&m.common.object)? != m.generation
            {
                return Err(Error::NotFailedMember);
            }
            state.active_generation(group)?;
            settlement::apply_member_failure(
                state,
                &Event::PolicySettled {
                    metadata: m.clone(),
                    day: day.clone(),
                    result: SettlementResult::Unsatisfied,
                    extinguished: Vec::new(),
                },
            )?;
            let member = state
                .policies
                .get_mut(&m.common.object)
                .ok_or(Error::UnknownPolicy)?;
            member.failed = true;
            member.failed_periods.push(FailedPeriod {
                generation: m.generation,
                from: day.date,
                until: None,
            });
        }
        Event::PolicyGroupMemberRelit { member, .. } => {
            let group = state.policy(&m.common.object)?;
            if state.active_generation(&m.common.object)? != m.generation
                || group.configuration_version != m.common.configuration_version
                || group.group.is_none()
            {
                return Err(Error::InvalidEvent);
            }
            let policy = state.policy(member)?;
            if policy.member_of.as_ref() != Some(&m.common.object) || !policy.failed {
                return Err(Error::NotFailedMember);
            }
            if m.common.context.at < state.active_start(&m.common.object)?
                || policy
                    .activations
                    .last()
                    .is_some_and(|a| m.common.context.at < a.started_at)
            {
                return Err(Error::TimeOrder);
            }
            if state.lit_today(&m.common.context)? {
                return Err(Error::DailyLightLimit);
            }
            state.check_day(&m.common.context.logical_day)?;
            let policy = state.policies.get_mut(member).ok_or(Error::UnknownPolicy)?;
            policy.failed = false;
            if let Some(period) = policy.failed_periods.last_mut() {
                if m.common.context.logical_day.date < period.from {
                    return Err(Error::TimeOrder);
                }
                period.until = Some(m.common.context.logical_day.date);
            }
            state.lit_days.insert(m.common.context.logical_day.date);
            state.days.insert(
                m.common.context.logical_day.date,
                m.common.context.logical_day.clone(),
            );
        }
        _ => return Err(Error::InvalidEvent),
    }
    Ok(())
}
