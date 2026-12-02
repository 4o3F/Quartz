//! 每日证据建议、待定与用户最终结算。

use super::{
    Context, Error, Event, EventMetadata, LogicalDay, PolicyState, State, UserAction, UserCommand,
    metadata, next, tree,
};
use crate::selfreg::signal::{
    Evidence, ObjectId, PolicySuggestion, Signal, SignalKind, SignalSource,
};
use serde::{Deserialize, Serialize};

/// 建议或每日结算使用的三态结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettlementResult {
    Satisfied,
    Unsatisfied,
    Pending,
}

/// 用户确认未满足后选择保留或熄灭。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnmetAction {
    Keep,
    Extinguish,
}

/// 只有未满足确认可以附带熄灭选择。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettlementDecision {
    Satisfied,
    Unsatisfied { action: UnmetAction },
    Pending,
}

/// 证据建议不修改最终结算或内化进度。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub metadata: EventMetadata,
    pub day: LogicalDay,
    pub result: SettlementResult,
    pub evidence: Evidence,
}

/// 用户确认或暂缓的每日结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettlementRecord {
    pub metadata: EventMetadata,
    pub day: LogicalDay,
    pub result: SettlementResult,
    pub strength_reset: bool,
}

/// 某逻辑日曾点亮国策的结算状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyStatus<'state> {
    pub policy: &'state PolicyState,
    pub result: SettlementResult,
}

impl State {
    /// 返回该国策在指定逻辑日的结果，尚未确认时为待定。
    ///
    /// # Errors
    /// 日期无效、边界不一致或该日未点亮时返回错误。
    pub fn settlement(
        &self,
        policy: &ObjectId,
        day: &LogicalDay,
    ) -> Result<SettlementResult, Error> {
        self.generation_on(policy, day)?;
        Ok(self
            .settlements
            .get(&(policy.clone(), day.date.clone()))
            .map_or(SettlementResult::Pending, |record| record.result))
    }

    /// 返回该逻辑日曾点亮的所有国策及其结算状态。
    ///
    /// # Errors
    /// 日期无效或与记录边界不一致时返回错误。
    pub fn settlements_on(&self, day: &LogicalDay) -> Result<Vec<DailyStatus<'_>>, Error> {
        self.check_day(day)?;
        self.policies
            .values()
            .filter(|policy| self.generation_on(&policy.definition.id, day).is_ok())
            .map(|policy| {
                Ok(DailyStatus {
                    policy,
                    result: self.settlement(&policy.definition.id, day)?,
                })
            })
            .collect()
    }

    /// 按到达顺序返回指定国策、指定日期的证据建议。
    ///
    /// # Errors
    /// 日期无效、边界不一致或该日未点亮时返回错误。
    pub fn suggestions(
        &self,
        policy: &ObjectId,
        day: &LogicalDay,
    ) -> Result<Vec<&Suggestion>, Error> {
        self.generation_on(policy, day)?;
        Ok(self
            .suggestions
            .get(&(policy.clone(), day.date.clone()))
            .into_iter()
            .flat_map(|suggestions| suggestions.iter())
            .collect())
    }
}

fn check_day(state: &State, day: &LogicalDay, context: &Context) -> Result<(), Error> {
    state.check_day(day)?;
    let date = day
        .date
        .parse::<jiff::civil::Date>()
        .map_err(|_| Error::InvalidLogicalDay)?;
    let current = context
        .logical_day
        .date
        .parse::<jiff::civil::Date>()
        .map_err(|_| Error::InvalidLogicalDay)?;
    if date > current {
        return Err(Error::FutureDay);
    }
    Ok(())
}

fn check_open(state: &State, policy: &ObjectId, day: &LogicalDay) -> Result<(), Error> {
    if state
        .settlements
        .get(&(policy.clone(), day.date.clone()))
        .is_some_and(|record| record.result != SettlementResult::Pending)
    {
        return Err(Error::AlreadySettled);
    }
    Ok(())
}

pub(super) fn decide(
    state: &State,
    command: &UserCommand,
    context: &Context,
) -> Result<Event, Error> {
    let UserAction::Settle {
        policy,
        day,
        decision,
    } = &command.action
    else {
        return Err(Error::InvalidEvent);
    };
    check_day(state, day, context)?;
    let mut metadata = metadata(state, policy, command, context)?;
    metadata.generation = state.generation_on(policy, day)?;
    check_open(state, policy, day)?;
    if state.member_failed_on(policy, day)? {
        return Err(Error::GroupMemberFailed);
    }
    if state.policy(policy)?.frozen_on(&day.date) {
        return Err(Error::Frozen);
    }
    let derived;
    let decision = if state.policy(policy)?.group.is_some() {
        let result = state.group_result(policy, day)?;
        derived = match result {
            SettlementResult::Satisfied => SettlementDecision::Satisfied,
            SettlementResult::Unsatisfied => SettlementDecision::Unsatisfied {
                action: if let SettlementDecision::Unsatisfied { action } = decision {
                    *action
                } else {
                    UnmetAction::Keep
                },
            },
            SettlementResult::Pending => return Err(Error::GroupSettlementPending),
        };
        &derived
    } else {
        decision
    };
    match decision {
        SettlementDecision::Pending => Ok(Event::SettlementDeferred {
            metadata,
            day: day.clone(),
        }),
        SettlementDecision::Satisfied => Ok(Event::PolicySettled {
            metadata,
            day: day.clone(),
            result: SettlementResult::Satisfied,
            extinguished: Vec::new(),
        }),
        SettlementDecision::Unsatisfied { action } => {
            let current = state.policy(policy)?;
            if matches!(current.placement, super::Placement::Lit { .. })
                && metadata.generation == current.generation
                && current.definition.strengthenable.is_some()
                && current.strength > 0
                && !current.thaw_on(&day.date)
            {
                return Ok(Event::PolicyStrengthReset {
                    metadata,
                    day: day.clone(),
                });
            }
            if let Some(group) = &current.member_of {
                return Ok(Event::PolicyGroupMemberFailed {
                    metadata,
                    day: day.clone(),
                    group: group.clone(),
                });
            }
            let extinguished = match action {
                UnmetAction::Keep => Vec::new(),
                UnmetAction::Extinguish => {
                    if state.active_generation(policy)? != metadata.generation {
                        return Err(Error::StaleActivation);
                    }
                    state.preview_extinguish(policy)?.policies
                }
            };
            Ok(Event::PolicySettled {
                metadata,
                day: day.clone(),
                result: SettlementResult::Unsatisfied,
                extinguished,
            })
        }
    }
}

pub(super) fn signal_event(
    state: &State,
    signal: &Signal,
    context: &Context,
) -> Result<Event, Error> {
    let SignalKind::PolicyEvidence { suggestion } = signal.kind else {
        return Err(Error::UnsupportedSignal);
    };
    let object = signal.object.as_ref().ok_or(Error::InvalidSignal)?;
    let policy = state.policy(object)?;
    let generation = state.active_generation(object)?;
    if signal.at > context.at {
        return Err(Error::TimeOrder);
    }
    if signal.at < state.active_start(object)? {
        return Err(Error::StaleSignal);
    }
    let result = match suggestion {
        PolicySuggestion::Satisfied => SettlementResult::Satisfied,
        PolicySuggestion::Unsatisfied => SettlementResult::Unsatisfied,
    };
    Ok(Event::EvidenceRecorded {
        metadata: EventMetadata {
            object: object.clone(),
            context: context.clone(),
            request_uuid: signal.request_uuid.clone(),
            source: signal.source.clone(),
            signal_at: Some(signal.at),
            configuration_version: policy.configuration_version,
            generation,
            state_version: next(state.version())?,
        },
        result,
        evidence: signal.evidence.clone(),
        day: None,
        anchor: None,
    })
}

pub(super) fn apply(state: &mut State, event: &Event) -> Result<(), Error> {
    apply_result(state, event, false)
}

pub(super) fn apply_member_failure(state: &mut State, event: &Event) -> Result<(), Error> {
    apply_result(state, event, true)
}

fn apply_result(state: &mut State, event: &Event, member_failure: bool) -> Result<(), Error> {
    let metadata = event.metadata();
    let object = &metadata.object;
    let day = match event {
        Event::EvidenceRecorded { day, .. } => {
            day.as_ref().unwrap_or(&metadata.context.logical_day)
        }
        Event::SettlementDeferred { day, .. }
        | Event::PolicySettled { day, .. }
        | Event::PolicyStrengthReset { day, .. } => day,
        _ => return Err(Error::InvalidEvent),
    };
    check_day(state, day, &metadata.context)?;
    let policy = state.policy(object)?;
    if metadata.configuration_version != policy.configuration_version {
        return Err(Error::InvalidEvent);
    }
    if metadata.generation != state.generation_on(object, day)? {
        return Err(Error::StaleActivation);
    }
    check_open(state, object, day)?;
    if state.member_failed_on(object, day)? {
        return Err(Error::GroupMemberFailed);
    }
    if policy.group.is_some() && !matches!(event, Event::EvidenceRecorded { .. }) {
        let expected = state.group_result(object, day)?;
        if !matches!(event, Event::PolicySettled { result, .. } if *result == expected) {
            return Err(Error::InvalidSettlement);
        }
    }
    if !matches!(event, Event::EvidenceRecorded { .. }) && policy.frozen_on(&day.date) {
        return Err(Error::Frozen);
    }
    if !member_failure
        && policy.member_of.is_some()
        && matches!(
            event,
            Event::PolicySettled {
                result: SettlementResult::Unsatisfied,
                ..
            }
        )
    {
        return Err(Error::InvalidEvent);
    }
    let key = (object.clone(), day.date.clone());
    match event {
        Event::EvidenceRecorded {
            result,
            evidence,
            anchor,
            ..
        } => {
            if anchor.as_ref().is_some_and(|s| {
                s.is_empty()
                    || s.len() > 128
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-.:".contains(&b))
            }) {
                return Err(Error::InvalidSignal);
            }
            if metadata.generation != state.active_generation(object)? {
                return Err(Error::StaleActivation);
            }
            let at = metadata.signal_at.ok_or(Error::InvalidSignal)?;
            if at > metadata.context.at {
                return Err(Error::TimeOrder);
            }
            if at < state.active_start(object)? {
                return Err(Error::StaleSignal);
            }
            if *result == SettlementResult::Pending {
                return Err(Error::InvalidSignal);
            }
            if let Evidence::FactRange { first, last } | Evidence::AvailabilityRange { first, last } =
                evidence
                && (first.get() == 0
                    || first > last
                    || matches!(metadata.source, SignalSource::External(_)))
            {
                return Err(Error::InvalidSignal);
            }
            state.suggestions.entry(key).or_default().push(Suggestion {
                metadata: metadata.clone(),
                day: day.clone(),
                result: *result,
                evidence: evidence.clone(),
            });
        }
        Event::SettlementDeferred { .. } => {
            if state.settlements.contains_key(&key) {
                return Err(Error::AlreadyPending);
            }
            state.settlements.insert(
                key,
                SettlementRecord {
                    metadata: metadata.clone(),
                    day: day.clone(),
                    result: SettlementResult::Pending,
                    strength_reset: false,
                },
            );
        }
        Event::PolicyStrengthReset { .. } => {
            if !matches!(policy.placement, super::Placement::Lit { .. })
                || metadata.generation != policy.generation
                || policy.definition.strengthenable.is_none()
                || policy.strength == 0
                || policy.thaw_on(&day.date)
            {
                return Err(Error::InvalidSettlement);
            }
            state
                .policies
                .get_mut(object)
                .ok_or(Error::UnknownPolicy)?
                .strength = 0;
            state.settlements.insert(
                key,
                SettlementRecord {
                    metadata: metadata.clone(),
                    day: day.clone(),
                    result: SettlementResult::Unsatisfied,
                    strength_reset: true,
                },
            );
        }
        Event::PolicySettled {
            result,
            extinguished,
            ..
        } => {
            if *result == SettlementResult::Unsatisfied
                && matches!(policy.placement, super::Placement::Lit { .. })
                && metadata.generation == policy.generation
                && policy.definition.strengthenable.is_some()
                && policy.strength > 0
                && !policy.thaw_on(&day.date)
            {
                return Err(Error::InvalidSettlement);
            }
            if *result == SettlementResult::Pending
                || (*result != SettlementResult::Unsatisfied && !extinguished.is_empty())
            {
                return Err(Error::InvalidSettlement);
            }
            if !extinguished.is_empty() {
                if state.active_generation(object)? != metadata.generation {
                    return Err(Error::StaleActivation);
                }
                tree::extinguish(state, object, extinguished, &metadata.context)?;
            }
            if *result == SettlementResult::Satisfied {
                let policy = state.policies.get_mut(object).ok_or(Error::UnknownPolicy)?;
                policy.internalized_days = next(policy.internalized_days)?;
            }
            state.settlements.insert(
                key,
                SettlementRecord {
                    metadata: metadata.clone(),
                    day: day.clone(),
                    result: *result,
                    strength_reset: false,
                },
            );
        }
        _ => return Err(Error::InvalidEvent),
    }
    state.days.insert(day.date.clone(), day.clone());
    Ok(())
}
