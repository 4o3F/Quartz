//! 按配置推导层级坐标、组进度与有限的组级要求。

use super::{Error, State};
use crate::selfreg::ctdp::{ConfigurationError, EventError};
use crate::selfreg::signal::ObjectId;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    num::{NonZeroU32, NonZeroU64},
};

/// 每级元数与该级要求；第一级组为 ##，其子单元为 #。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hierarchy {
    pub arities: Vec<NonZeroU32>,
    #[serde(default)]
    pub requirements: Vec<LevelRequirements>,
}

impl Hierarchy {
    /// 使用调用方提供的元数建立层级。
    ///
    /// # Errors
    /// 空层级或容量溢出时返回错误。
    pub fn new(arities: Vec<NonZeroU32>) -> Result<Self, Error> {
        let hierarchy = Self {
            arities,
            requirements: Vec::new(),
        };
        hierarchy.validate()?;
        Ok(hierarchy)
    }

    /// 建立指定层数的默认三元层级。
    ///
    /// # Errors
    /// 总容量超出节点计数范围时返回错误。
    pub fn ternary(levels: NonZeroU32) -> Result<Self, Error> {
        let arity = NonZeroU32::new(3).expect("three is nonzero");
        let mut arities = Vec::new();
        let mut capacity = 1_u64;
        for _ in 0..levels.get() {
            capacity = capacity
                .checked_mul(u64::from(arity.get()))
                .ok_or(Error::Event {
                    source: EventError::Overflow,
                })?;
            arities.push(arity);
        }
        Self::new(arities)
    }

    /// 校验级别、位置、目标数量与累计容量。
    ///
    /// # Errors
    /// 无效要求或级别返回错误，容量计算溢出时返回溢出错误。
    pub fn validate(&self) -> Result<(), Error> {
        if self.arities.is_empty() {
            return Err(Error::Configuration {
                source: ConfigurationError::InvalidHierarchy,
            });
        }
        let mut capacities = Vec::new();
        let mut capacity = 1_u64;
        for arity in &self.arities {
            capacity = capacity
                .checked_mul(u64::from(arity.get()))
                .ok_or(Error::Event {
                    source: EventError::Overflow,
                })?;
            capacities.push(capacity);
        }
        let mut levels = BTreeSet::new();
        for config in &self.requirements {
            let index = usize::try_from(config.level.get() - 1).map_err(|_| Error::Event {
                source: EventError::Overflow,
            })?;
            let arity = self.arities.get(index).ok_or(Error::Configuration {
                source: ConfigurationError::InvalidHierarchy,
            })?;
            if !levels.insert(config.level) {
                return Err(Error::Configuration {
                    source: ConfigurationError::InvalidHierarchy,
                });
            }
            let mut labels = BTreeSet::new();
            let mut targets = 0_u64;
            for requirement in &config.requirements {
                match requirement {
                    GroupRequirement::ReservationAfterUnits { positions } => {
                        let unique: BTreeSet<_> = positions.iter().collect();
                        if positions.is_empty()
                            || unique.len() != positions.len()
                            || positions.iter().any(|position| position > arity)
                        {
                            return Err(Error::Configuration {
                                source: ConfigurationError::InvalidHierarchy,
                            });
                        }
                    }
                    GroupRequirement::UnitTypeTarget { unit_type, count } => {
                        if unit_type.trim().is_empty() || !labels.insert(unit_type) {
                            return Err(Error::Configuration {
                                source: ConfigurationError::InvalidHierarchy,
                            });
                        }
                        targets =
                            targets
                                .checked_add(u64::from(count.get()))
                                .ok_or(Error::Event {
                                    source: EventError::Overflow,
                                })?;
                    }
                }
            }
            if targets > capacities[index] {
                return Err(Error::Configuration {
                    source: ConfigurationError::InvalidHierarchy,
                });
            }
        }
        Ok(())
    }

    /// 返回一个节点在每级组中的编号和位置。
    ///
    /// # Errors
    /// 配置无效或级别无法表示时返回错误。
    pub fn coordinates(&self, node: NonZeroU64) -> Result<Vec<LevelCoordinate>, Error> {
        self.validate()?;
        let mut child = node.get();
        let mut coordinates = Vec::new();
        for (index, arity) in self.arities.iter().enumerate() {
            let offset = child - 1;
            let group = offset / u64::from(arity.get()) + 1;
            let position =
                u32::try_from(offset % u64::from(arity.get()) + 1).map_err(|_| Error::Event {
                    source: EventError::Overflow,
                })?;
            coordinates.push(LevelCoordinate {
                level: level(index)?,
                group,
                position: NonZeroU32::new(position).ok_or(Error::Configuration {
                    source: ConfigurationError::InvalidHierarchy,
                })?,
                arity: *arity,
            });
            child = group;
        }
        Ok(coordinates)
    }
}

/// 指定一级组的要求，level 从 1 开始。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelRequirements {
    pub level: NonZeroU32,
    pub requirements: Vec<GroupRequirement>,
}

/// 组级要求只计算进度，不触发裁决。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GroupRequirement {
    ReservationAfterUnits {
        positions: Vec<NonZeroU32>,
    },
    UnitTypeTarget {
        unit_type: String,
        count: NonZeroU32,
    },
}

/// 节点在某级组中的坐标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelCoordinate {
    pub level: NonZeroU32,
    pub group: u64,
    pub position: NonZeroU32,
    pub arity: NonZeroU32,
}

/// 要求的当前计算结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequirementStatus {
    Satisfied,
    Pending,
}

/// 组内指定位置之后是否已经发出预约信号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReservationPositionProgress {
    pub position: NonZeroU32,
    pub status: RequirementStatus,
}

/// 一项要求的满足情况与完成数量。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequirementProgress {
    ReservationAfterUnits {
        positions: Vec<ReservationPositionProgress>,
        status: RequirementStatus,
    },
    UnitTypeTarget {
        unit_type: String,
        count: NonZeroU32,
        completed: u64,
        status: RequirementStatus,
    },
}

/// 当前组包含最后一个完成节点；尚无节点时为第一组。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupProgress {
    pub level: NonZeroU32,
    pub group: u64,
    pub arity: NonZeroU32,
    pub completed_units: u64,
    pub completed_nodes: u64,
    pub capacity: u64,
    pub requirements: Vec<RequirementProgress>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CompletedUnit {
    node: u64,
    unit_type: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct UnitHistory {
    completed: Vec<CompletedUnit>,
    reservations_after: BTreeSet<u64>,
}

pub(super) fn record_completion(
    state: &mut State,
    object: &ObjectId,
    node: u64,
    unit_type: Option<String>,
) -> Result<(), Error> {
    let history = state.unit_history.entry(object.clone()).or_default();
    let expected = history
        .completed
        .last()
        .map_or(Some(1), |unit| unit.node.checked_add(1))
        .ok_or(Error::Event {
            source: EventError::Overflow,
        })?;
    if node != expected {
        return Err(Error::Event {
            source: EventError::InvalidEvent,
        });
    }
    history.completed.push(CompletedUnit { node, unit_type });
    Ok(())
}

pub(super) fn record_reservation(state: &mut State, object: &ObjectId) -> Result<(), Error> {
    let node = state.nodes(object)?;
    if node > 0 {
        state
            .unit_history
            .entry(object.clone())
            .or_default()
            .reservations_after
            .insert(node);
    }
    Ok(())
}

fn level(index: usize) -> Result<NonZeroU32, Error> {
    let value = u32::try_from(index)
        .map_err(|_| Error::Event {
            source: EventError::Overflow,
        })?
        .checked_add(1)
        .ok_or(Error::Event {
            source: EventError::Overflow,
        })?;
    NonZeroU32::new(value).ok_or(Error::Configuration {
        source: ConfigurationError::InvalidHierarchy,
    })
}

impl State {
    /// 按当前层级配置返回本代次已完成节点的各级坐标。
    ///
    /// # Errors
    /// 对象、节点不存在或配置无效时返回错误。
    pub fn node_coordinates(
        &self,
        object: &ObjectId,
        node: NonZeroU64,
    ) -> Result<Vec<LevelCoordinate>, Error> {
        if node.get() > self.nodes(object)? {
            return Err(Error::Configuration {
                source: ConfigurationError::UnknownNode { node: node.get() },
            });
        }
        match self
            .chains
            .get(object)
            .and_then(|chain| chain.definition.hierarchy.as_ref())
        {
            Some(hierarchy) => hierarchy.coordinates(node),
            None => Ok(Vec::new()),
        }
    }

    /// 返回当前各级组进度；正好完成一组时仍展示该组。
    ///
    /// # Errors
    /// 对象不存在、配置无效或容量计算溢出时返回错误。
    pub fn current_groups(&self, object: &ObjectId) -> Result<Vec<GroupProgress>, Error> {
        let nodes = self.nodes(object)?;
        let Some(hierarchy) = self
            .chains
            .get(object)
            .and_then(|chain| chain.definition.hierarchy.as_ref())
        else {
            return Ok(Vec::new());
        };
        hierarchy.validate()?;
        let history = self.unit_history.get(object);
        let mut child_capacity = 1_u64;
        let mut groups = Vec::new();
        for (index, arity) in hierarchy.arities.iter().enumerate() {
            let capacity =
                child_capacity
                    .checked_mul(u64::from(arity.get()))
                    .ok_or(Error::Event {
                        source: EventError::Overflow,
                    })?;
            let group = nodes.saturating_sub(1) / capacity + 1;
            let start = (group - 1).checked_mul(capacity).ok_or(Error::Event {
                source: EventError::Overflow,
            })?;
            let completed_nodes = nodes - start;
            let level = level(index)?;
            let requirements = hierarchy
                .requirements
                .iter()
                .filter(|config| config.level == level)
                .flat_map(|config| &config.requirements)
                .map(|requirement| {
                    requirement_progress(requirement, start, nodes, child_capacity, history)
                })
                .collect::<Result<_, _>>()?;
            groups.push(GroupProgress {
                level,
                group,
                arity: *arity,
                completed_units: completed_nodes / child_capacity,
                completed_nodes,
                capacity,
                requirements,
            });
            child_capacity = capacity;
        }
        Ok(groups)
    }
}

fn requirement_progress(
    requirement: &GroupRequirement,
    start: u64,
    nodes: u64,
    child_capacity: u64,
    history: Option<&UnitHistory>,
) -> Result<RequirementProgress, Error> {
    match requirement {
        GroupRequirement::ReservationAfterUnits { positions } => {
            let positions: Vec<_> = positions
                .iter()
                .map(|position| {
                    let node = child_capacity
                        .checked_mul(u64::from(position.get()))
                        .and_then(|offset| start.checked_add(offset));
                    let status = if node.is_some_and(|node| {
                        node <= nodes
                            && history
                                .is_some_and(|history| history.reservations_after.contains(&node))
                    }) {
                        RequirementStatus::Satisfied
                    } else {
                        RequirementStatus::Pending
                    };
                    ReservationPositionProgress {
                        position: *position,
                        status,
                    }
                })
                .collect();
            let status = if positions
                .iter()
                .all(|position| position.status == RequirementStatus::Satisfied)
            {
                RequirementStatus::Satisfied
            } else {
                RequirementStatus::Pending
            };
            Ok(RequirementProgress::ReservationAfterUnits { positions, status })
        }
        GroupRequirement::UnitTypeTarget { unit_type, count } => {
            let completed = history
                .into_iter()
                .flat_map(|history| &history.completed)
                .filter(|unit| {
                    unit.node > start
                        && unit.node <= nodes
                        && unit.unit_type.as_ref() == Some(unit_type)
                })
                .count();
            let completed = u64::try_from(completed).map_err(|_| Error::Event {
                source: EventError::Overflow,
            })?;
            let status = if completed >= u64::from(count.get()) {
                RequirementStatus::Satisfied
            } else {
                RequirementStatus::Pending
            };
            Ok(RequirementProgress::UnitTypeTarget {
                unit_type: unit_type.clone(),
                count: *count,
                completed,
                status,
            })
        }
    }
}
