//! 强化等级与按逻辑日期记录的冻结区间。
use super::{
    Context, Error, Event, PolicyState, SettlementResult, State, UserAction, UserCommand, metadata,
    next,
};
use serde::{Deserialize, Serialize};

/// 冻结只作用于本节点，并保留所属的点亮代次。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrozenRange {
    pub generation: u64,
    pub from: String,
    pub until: String,
    pub reason: String,
    pub ended_early: bool,
}

impl PolicyState {
    /// 判断指定逻辑日期是否在冻结闭区间内。
    #[must_use]
    pub fn frozen_on(&self, date: &str) -> bool {
        self.frozen_ranges
            .iter()
            .any(|range| range.from.as_str() <= date && date <= range.until.as_str())
    }
    /// 判断日期是否为当前点亮代次的解冻日。
    #[must_use]
    pub fn thaw_on(&self, date: &str) -> bool {
        self.frozen_ranges.iter().any(|range| {
            range.generation == self.generation
                && range
                    .until
                    .parse::<jiff::civil::Date>()
                    .ok()
                    .and_then(|until| until.tomorrow().ok())
                    .is_some_and(|next| next.to_string() == date)
        }) && !self.frozen_on(date)
    }
}

impl State {
    /// 返回当前代次按逻辑日期排序的最近一次最终结算。
    #[must_use]
    pub fn latest_satisfied(&self, object: &crate::selfreg::signal::ObjectId) -> bool {
        self.policy(object).is_ok_and(|policy| {
            self.settlements
                .iter()
                .filter(|((id, _), record)| {
                    id == object
                        && record.metadata.generation == policy.generation
                        && record.result != SettlementResult::Pending
                })
                .max_by_key(|((_, date), _)| date)
                .is_some_and(|(_, record)| record.result == SettlementResult::Satisfied)
        })
    }
    /// 返回本逻辑日允许强化的结果，供界面显示禁用原因。
    pub fn can_strengthen(
        &self,
        object: &crate::selfreg::signal::ObjectId,
        context: &Context,
    ) -> Result<(), Error> {
        context.validate()?;
        self.active_generation(object)?;
        let policy = self.policy(object)?;
        if policy.definition.strengthenable.is_none() {
            return Err(Error::NotStrengthenable);
        }
        if policy.frozen_on(&context.logical_day.date) {
            return Err(Error::Frozen);
        }
        if self
            .strengthened_days
            .contains(&(object.clone(), context.logical_day.date.clone()))
        {
            return Err(Error::DailyStrengthLimit);
        }
        if !self.latest_satisfied(object) {
            return Err(Error::StrengthRequiresSatisfied);
        }
        Ok(())
    }
    /// 返回已记录结算是否包含强化归零。
    #[must_use]
    pub fn strength_reset_on(&self, object: &crate::selfreg::signal::ObjectId, date: &str) -> bool {
        self.settlements
            .get(&(object.clone(), date.to_owned()))
            .is_some_and(|record| record.strength_reset)
    }
}

pub(super) fn decide(
    state: &State,
    command: &UserCommand,
    context: &Context,
) -> Result<Event, Error> {
    Ok(match &command.action {
        UserAction::Strengthen(policy) => Event::PolicyStrengthened {
            metadata: metadata(state, policy, command, context)?,
        },
        UserAction::Freeze {
            policy,
            from,
            until,
            reason,
        } => Event::PolicyFrozen {
            metadata: metadata(state, policy, command, context)?,
            from: from.clone(),
            until: until.clone(),
            reason: reason.clone(),
        },
        UserAction::Unfreeze(policy) => Event::PolicyUnfrozen {
            metadata: metadata(state, policy, command, context)?,
        },
        _ => return Err(Error::InvalidEvent),
    })
}

pub(super) fn apply(state: &mut State, event: &Event) -> Result<(), Error> {
    let m = event.metadata();
    let policy = state.policy(&m.object)?;
    if m.generation != state.active_generation(&m.object)?
        || m.configuration_version != policy.configuration_version
    {
        return Err(Error::StaleActivation);
    }
    if m.context.at < state.active_start(&m.object)? {
        return Err(Error::TimeOrder);
    }
    let date = &m.context.logical_day.date;
    state.check_day(&m.context.logical_day)?;
    match event {
        Event::PolicyStrengthened { .. } => {
            state.can_strengthen(&m.object, &m.context)?;
            let policy = state
                .policies
                .get_mut(&m.object)
                .ok_or(Error::UnknownPolicy)?;
            policy.strength = next(policy.strength)?;
            policy.last_strengthened = Some(date.clone());
            state
                .strengthened_days
                .insert((m.object.clone(), date.clone()));
        }
        Event::PolicyFrozen {
            from,
            until,
            reason,
            ..
        } => {
            if from != date
                || until
                    .parse::<jiff::civil::Date>()
                    .ok()
                    .is_none_or(|day| day.to_string() != *until)
                || until < from
            {
                return Err(Error::InvalidFreezeRange);
            }
            if reason.trim().is_empty() {
                return Err(Error::InvalidFreezeReason);
            }
            if policy.frozen_on(date) {
                return Err(Error::Frozen);
            }
            if state
                .settlements
                .get(&(m.object.clone(), date.clone()))
                .is_some_and(|record| record.result != SettlementResult::Pending)
            {
                return Err(Error::AlreadySettled);
            }
            state
                .policies
                .get_mut(&m.object)
                .ok_or(Error::UnknownPolicy)?
                .frozen_ranges
                .push(FrozenRange {
                    generation: m.generation,
                    from: from.clone(),
                    until: until.clone(),
                    reason: reason.clone(),
                    ended_early: false,
                });
        }
        Event::PolicyUnfrozen { .. } => {
            let policy = state
                .policies
                .get_mut(&m.object)
                .ok_or(Error::UnknownPolicy)?;
            let range = policy
                .frozen_ranges
                .iter_mut()
                .rev()
                .find(|range| {
                    range.generation == m.generation
                        && range.from <= *date
                        && *date <= range.until
                        && !range.ended_early
                })
                .ok_or(Error::NotFrozen)?;
            range.until = date.clone();
            range.ended_early = true;
        }
        _ => return Err(Error::InvalidEvent),
    }
    state
        .days
        .insert(date.clone(), m.context.logical_day.clone());
    Ok(())
}
