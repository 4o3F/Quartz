//! 国策库、点亮树与级联熄灭。

use super::{
    Error, Event, PolicyDefinition, SettlementRecord, Suggestion, UserAction, UserCommand,
    metadata, next,
};
use crate::selfreg::common::{Context, LogicalDay};
use crate::selfreg::signal::{ObjectId, RequestId, SignalSource, UtcMillis};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 熄灭后回库，重新点亮时重新选择父节点。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    Library,
    Lit { parent: Option<ObjectId> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Activation {
    pub(super) generation: u64,
    pub(super) started_at: UtcMillis,
    pub(super) ended_at: Option<UtcMillis>,
    pub(super) order: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyStatus {
    #[default]
    Active,
    Archived,
}

/// 国策定义与派生状态，内化天数跨点亮代次保留。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyState {
    pub definition: PolicyDefinition,
    pub configuration_version: u64,
    pub generation: u64,
    pub placement: Placement,
    pub status: PolicyStatus,
    pub internalized_days: u64,
    pub strength: u64,
    pub last_strengthened: Option<String>,
    pub frozen_ranges: Vec<super::FrozenRange>,
    pub group: Option<super::PolicyGroup>,
    pub member_of: Option<ObjectId>,
    pub failed: bool,
    pub(super) failed_periods: Vec<super::group::FailedPeriod>,
    pub(super) created_at: UtcMillis,
    pub(super) activations: Vec<Activation>,
}

/// 按前序排列的树行，根节点深度为零。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeEntry<'state> {
    pub policy: &'state PolicyState,
    pub depth: usize,
}

/// 预览绑定整棵树的状态版本与级联顺序。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtinguishPreview {
    pub root: ObjectId,
    pub state_version: u64,
    pub policies: Vec<ObjectId>,
}

/// 所有派生状态仅由追加事件更新。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub(super) policies: BTreeMap<ObjectId, PolicyState>,
    pub(super) days: BTreeMap<Date, LogicalDay>,
    pub(super) lit_days: BTreeSet<Date>,
    pub(super) strengthened_days: BTreeSet<(ObjectId, Date)>,
    pub(super) settlements: BTreeMap<(ObjectId, Date), SettlementRecord>,
    pub(super) suggestions: BTreeMap<(ObjectId, Date), Vec<Suggestion>>,
    pub(super) requests: BTreeSet<RequestId>,
    pub(super) revision: u64,
}

impl State {
    /// 返回当前状态版本，供用户命令与预览绑定。
    #[must_use]
    pub fn version(&self) -> u64 {
        self.revision
    }

    /// 返回所有国策定义与状态。
    #[must_use]
    pub fn policies(&self) -> &BTreeMap<ObjectId, PolicyState> {
        &self.policies
    }

    /// 读取单个国策。
    ///
    /// # Errors
    /// 国策不存在时返回错误。
    pub fn policy(&self, object: &ObjectId) -> Result<&PolicyState, Error> {
        self.policies.get(object).ok_or(Error::UnknownPolicy)
    }

    /// 返回当前国策库，按稳定标识排序。
    #[must_use]
    pub fn library(&self) -> Vec<&PolicyState> {
        self.policies
            .values()
            .filter(|policy| {
                matches!(policy.placement, Placement::Library) && policy.member_of.is_none()
            })
            .collect()
    }

    /// 返回按点亮顺序排列的前序树行。
    #[must_use]
    pub fn tree(&self) -> Vec<TreeEntry<'_>> {
        let mut children: BTreeMap<Option<&ObjectId>, Vec<&PolicyState>> = BTreeMap::new();
        for policy in self.policies.values() {
            if policy.member_of.is_some() {
                continue;
            }
            if let Placement::Lit { parent } = &policy.placement {
                children.entry(parent.as_ref()).or_default().push(policy);
            }
        }
        for siblings in children.values_mut() {
            siblings
                .sort_by_key(|policy| policy.activations.last().map(|activation| activation.order));
        }
        let mut stack = Vec::new();
        if let Some(roots) = children.get(&None) {
            stack.extend(roots.iter().rev().map(|policy| (*policy, 0)));
        }
        let mut rows = Vec::new();
        while let Some((policy, depth)) = stack.pop() {
            rows.push(TreeEntry { policy, depth });
            if let Some(descendants) = children.get(&Some(&policy.definition.id)) {
                stack.extend(descendants.iter().rev().map(|policy| (*policy, depth + 1)));
            }
        }
        rows
    }

    /// 返回本逻辑日是否已经执行过点亮。
    ///
    /// # Errors
    /// 上下文时钟或逻辑日无效时返回错误。
    pub fn lit_today(&self, context: &Context) -> Result<bool, Error> {
        context.validate()?;
        Ok(self.lit_days.contains(&context.logical_day.date))
    }

    /// 返回累计点亮且已确认满足的天数。
    ///
    /// # Errors
    /// 国策不存在时返回错误。
    pub fn internalized_days(&self, object: &ObjectId) -> Result<u64, Error> {
        Ok(self.policy(object)?.internalized_days)
    }

    /// 返回熄灭根节点及其全部点亮子孙的清单。
    ///
    /// # Errors
    /// 国策不存在或未点亮时返回错误。
    pub fn preview_extinguish(&self, object: &ObjectId) -> Result<ExtinguishPreview, Error> {
        if self.policy(object)?.member_of.is_some() {
            return Err(Error::InvalidGroupMembers);
        }
        self.active_generation(object)?;
        let rows = self.tree();
        let index = rows
            .iter()
            .position(|row| &row.policy.definition.id == object)
            .ok_or(Error::InvalidEvent)?;
        let depth = rows[index].depth;
        let policies = std::iter::once(object.clone())
            .chain(
                rows[index + 1..]
                    .iter()
                    .take_while(|row| row.depth > depth)
                    .map(|row| row.policy.definition.id.clone()),
            )
            .collect();
        Ok(ExtinguishPreview {
            root: object.clone(),
            state_version: self.version(),
            policies,
        })
    }

    pub(super) fn check_day(&self, day: &LogicalDay) -> Result<(), Error> {
        day.validate()?;
        if self
            .days
            .get(&day.date)
            .is_some_and(|recorded| recorded != day)
        {
            return Err(Error::DayMismatch);
        }
        Ok(())
    }

    pub(super) fn active_generation(&self, object: &ObjectId) -> Result<u64, Error> {
        let policy = self.policy(object)?;
        if policy.failed || !matches!(policy.placement, Placement::Lit { .. }) {
            return Err(Error::NotLit);
        }
        Ok(policy.generation)
    }

    pub(super) fn active_start(&self, object: &ObjectId) -> Result<UtcMillis, Error> {
        self.active_generation(object)?;
        self.policy(object)?
            .activations
            .last()
            .map(|activation| activation.started_at)
            .ok_or(Error::InvalidEvent)
    }

    pub(super) fn generation_on(&self, object: &ObjectId, day: &LogicalDay) -> Result<u64, Error> {
        self.check_day(day)?;
        self.policy(object)?
            .activations
            .iter()
            .rev()
            .find(|activation| {
                activation.started_at < day.end
                    && (activation.started_at >= day.start
                        || activation.ended_at.is_none_or(|end| end > day.start))
            })
            .map(|activation| activation.generation)
            .ok_or(Error::NotLitOnDay)
    }
}

pub(super) fn decide(
    state: &State,
    command: &UserCommand,
    context: &Context,
) -> Result<Event, Error> {
    match &command.action {
        UserAction::Create(definition) => Ok(Event::PolicyCreated {
            metadata: super::EventMetadata {
                common: crate::selfreg::common::EventMetadata {
                    object: definition.id.clone(),
                    context: context.clone(),
                    request_uuid: command.request_uuid.clone(),
                    source: SignalSource::User,
                    signal_at: None,
                    configuration_version: 1,
                },
                generation: 0,
                state_version: next(state.version())?,
            },
            definition: definition.clone(),
        }),
        UserAction::Update(definition) => {
            let mut metadata = metadata(state, &definition.id, command, context)?;
            metadata.common.configuration_version = next(metadata.common.configuration_version)?;
            Ok(Event::PolicyUpdated {
                metadata,
                definition: definition.clone(),
                status: None,
            })
        }
        UserAction::Archive(object) => {
            let policy = state.policy(object)?;
            if !matches!(policy.placement, Placement::Library) {
                return Err(Error::AlreadyLit);
            }
            let mut metadata = metadata(state, object, command, context)?;
            metadata.common.configuration_version = next(metadata.common.configuration_version)?;
            Ok(Event::PolicyUpdated {
                metadata,
                definition: policy.definition.clone(),
                status: Some(PolicyStatus::Archived),
            })
        }
        UserAction::Light { policy, parent } => {
            let mut metadata = metadata(state, policy, command, context)?;
            metadata.generation = next(metadata.generation)?;
            Ok(Event::PolicyLit {
                metadata,
                parent: parent.clone(),
                explanation: None,
            })
        }
        UserAction::Extinguish(preview) => {
            if preview.state_version != state.version() {
                return Err(Error::StalePreview);
            }
            if *preview != state.preview_extinguish(&preview.root)? {
                return Err(Error::InvalidPreview);
            }
            Ok(Event::PoliciesExtinguished {
                metadata: metadata(state, &preview.root, command, context)?,
                policies: preview.policies.clone(),
            })
        }
        _ => Err(Error::InvalidEvent),
    }
}

pub(super) fn apply(state: &mut State, event: &Event) -> Result<(), Error> {
    let metadata = event.metadata();
    let object = &metadata.common.object;
    let at = metadata.common.context.at;
    match event {
        Event::PolicyCreated { definition, .. } => {
            if state.policies.contains_key(object) {
                return Err(Error::PolicyExists);
            }
            definition.validate()?;
            if definition.id != *object
                || metadata.common.configuration_version != 1
                || metadata.generation != 0
            {
                return Err(Error::InvalidEvent);
            }
            state.policies.insert(
                object.clone(),
                PolicyState {
                    definition: definition.clone(),
                    configuration_version: 1,
                    generation: 0,
                    placement: Placement::Library,
                    status: PolicyStatus::Active,
                    internalized_days: 0,
                    strength: 0,
                    last_strengthened: None,
                    frozen_ranges: Vec::new(),
                    group: None,
                    member_of: None,
                    failed: false,
                    failed_periods: Vec::new(),
                    created_at: at,
                    activations: Vec::new(),
                },
            );
        }
        Event::PolicyUpdated {
            definition, status, ..
        } => {
            let policy = state.policy(object)?;
            if policy.group.is_some() || policy.member_of.is_some() {
                return Err(Error::InvalidGroupMembers);
            }
            if policy.status == PolicyStatus::Archived {
                return Err(Error::Archived);
            }
            if let Some(status) = status
                && (*status != PolicyStatus::Archived
                    || !matches!(policy.placement, Placement::Library)
                    || definition != &policy.definition)
            {
                return Err(Error::InvalidEvent);
            }
            definition.validate()?;
            if definition.id != *object
                || metadata.common.configuration_version != next(policy.configuration_version)?
                || metadata.generation != policy.generation
            {
                return Err(Error::InvalidEvent);
            }
            if at < policy.created_at {
                return Err(Error::TimeOrder);
            }
            let policy = state.policies.get_mut(object).ok_or(Error::UnknownPolicy)?;
            policy.definition = definition.clone();
            if definition.strengthenable.is_none() {
                policy.strength = 0;
            }
            policy.configuration_version = metadata.common.configuration_version;
            if let Some(status) = status {
                policy.status = *status;
            }
        }
        Event::PolicyLit { parent, .. } => {
            let policy = state.policy(object)?;
            if policy.status == PolicyStatus::Archived {
                return Err(Error::Archived);
            }
            if !matches!(policy.placement, Placement::Library) {
                return Err(Error::AlreadyLit);
            }
            if metadata.common.configuration_version != policy.configuration_version
                || metadata.generation != next(policy.generation)?
            {
                return Err(Error::InvalidEvent);
            }
            if at < policy.created_at
                || policy
                    .activations
                    .last()
                    .and_then(|activation| activation.ended_at)
                    .is_some_and(|end| at < end)
            {
                return Err(Error::TimeOrder);
            }
            if let Some(parent) = parent
                && (parent == object
                    || state.active_generation(parent).is_err()
                    || state.policy(parent)?.member_of.is_some())
            {
                return Err(Error::InvalidParent);
            }
            if state
                .lit_days
                .contains(&metadata.common.context.logical_day.date)
            {
                return Err(Error::DailyLightLimit);
            }
            state.check_day(&metadata.common.context.logical_day)?;
            let policy = state.policies.get_mut(object).ok_or(Error::UnknownPolicy)?;
            policy.strength = 0;
            policy.generation = metadata.generation;
            policy.placement = Placement::Lit {
                parent: parent.clone(),
            };
            policy.activations.push(Activation {
                generation: metadata.generation,
                started_at: at,
                ended_at: None,
                order: metadata.state_version,
            });
            let day = &metadata.common.context.logical_day;
            state.lit_days.insert(day.date);
            state.days.insert(day.date, day.clone());
        }
        Event::PoliciesExtinguished { policies, .. } => {
            let policy = state.policy(object)?;
            if metadata.common.configuration_version != policy.configuration_version
                || metadata.generation != state.active_generation(object)?
            {
                return Err(Error::InvalidEvent);
            }
            extinguish(state, object, policies, &metadata.common.context)?;
        }
        _ => return Err(Error::InvalidEvent),
    }
    Ok(())
}

pub(super) fn extinguish(
    state: &mut State,
    root: &ObjectId,
    policies: &[ObjectId],
    context: &Context,
) -> Result<(), Error> {
    let at = context.at;
    if state.preview_extinguish(root)?.policies != policies {
        return Err(Error::InvalidPreview);
    }
    for object in policies {
        let policy = state.policies.get_mut(object).ok_or(Error::UnknownPolicy)?;
        let activation = policy.activations.last_mut().ok_or(Error::InvalidEvent)?;
        if at < activation.started_at {
            return Err(Error::TimeOrder);
        }
        activation.ended_at = Some(at);
        for range in &mut policy.frozen_ranges {
            if range.generation == policy.generation && range.until > context.logical_day.date {
                range.until = context.logical_day.date;
            }
        }
        policy.placement = Placement::Library;
        if let Some(group) = policy.group.clone() {
            policy.status = PolicyStatus::Archived;
            for member in group.members {
                let member = state
                    .policies
                    .get_mut(&member)
                    .ok_or(Error::UnknownPolicy)?;
                member.member_of = None;
                member.failed = false;
                member.placement = Placement::Library;
                if let Some(activation) = member.activations.last_mut() {
                    activation.ended_at = Some(at);
                }
                for range in &mut member.frozen_ranges {
                    if range.generation == member.generation
                        && range.until > context.logical_day.date
                    {
                        range.until = context.logical_day.date;
                    }
                }
            }
        }
    }
    Ok(())
}

impl State {
    /// Restores retained configuration after historical events were removed, preserving known facts.
    pub fn restore_definition(
        &mut self,
        definition: super::PolicyDefinition,
        revision: u64,
        generation: u64,
        status: PolicyStatus,
    ) -> Result<(), Error> {
        definition.validate()?;
        if revision == 0 {
            return Err(Error::InvalidDefinition);
        }
        let policy = self
            .policies
            .get_mut(&definition.id)
            .ok_or(Error::UnknownPolicy)?;
        if policy.generation < generation {
            policy.generation = generation;
            policy.placement = Placement::Library;
        }
        policy.definition = definition;
        policy.configuration_version = revision;
        policy.status = status;
        Ok(())
    }
}
