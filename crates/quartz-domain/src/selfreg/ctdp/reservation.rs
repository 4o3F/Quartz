//! 可配置的预约阶段与任务参数。

use super::{
    Error, TaskSpec,
    definition::{CONFIG_VERSION, validate_duration, validate_version},
};
use crate::selfreg::ctdp::{ConfigurationError, EventError, OperationError};
use crate::selfreg::signal::{ObjectId, UtcMillis};
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU32, time::Duration};

pub use quartz_types::StageSignal;

/// 阶段可有硬期限，也可等待用户尽快执行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReservationStage {
    pub signal: StageSignal,
    pub within: Option<Duration>,
}

/// 挂在一条主链上的独立预约定义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReservationDefinition {
    pub version: u32,
    pub id: ObjectId,
    pub target_chain: ObjectId,
    pub stages: Vec<ReservationStage>,
    pub per_count: Option<Duration>,
}

impl ReservationDefinition {
    /// 建立默认单级预约；期限为 15 分钟。
    #[must_use]
    pub fn new(id: ObjectId, target_chain: ObjectId) -> Self {
        Self {
            version: CONFIG_VERSION,
            id,
            target_chain,
            stages: vec![ReservationStage {
                signal: StageSignal::StartTask,
                within: Some(Duration::from_secs(15 * 60)),
            }],
            per_count: None,
        }
    }

    /// 建立两级预约：14 分 30 秒内发即时信号，随后尽快开始。
    #[must_use]
    pub fn two_stage(id: ObjectId, target_chain: ObjectId) -> Self {
        Self {
            stages: vec![
                ReservationStage {
                    signal: StageSignal::Immediate,
                    within: Some(Duration::from_secs(14 * 60 + 30)),
                },
                ReservationStage {
                    signal: StageSignal::StartTask,
                    within: None,
                },
            ],
            ..Self::new(id, target_chain)
        }
    }

    /// 校验版本、阶段顺序及参数化时长。
    ///
    /// # Errors
    /// 空阶段、错误顺序、无效时长或不支持的版本返回错误。
    pub fn validate(&self) -> Result<(), Error> {
        validate_version(self.version)?;
        let Some((last, preceding)) = self.stages.split_last() else {
            return Err(Error::Configuration {
                source: ConfigurationError::InvalidDefinition,
            });
        };
        if self.id == self.target_chain
            || last.signal != StageSignal::StartTask
            || preceding
                .iter()
                .any(|stage| stage.signal != StageSignal::Immediate)
        {
            return Err(Error::Configuration {
                source: ConfigurationError::InvalidDefinition,
            });
        }
        for duration in self
            .stages
            .iter()
            .filter_map(|stage| stage.within)
            .chain(self.per_count)
        {
            validate_duration(duration)?;
        }
        Ok(())
    }

    pub(super) fn task(
        &self,
        base: &TaskSpec,
        count: Option<NonZeroU32>,
    ) -> Result<TaskSpec, Error> {
        let task = match (self.per_count, count) {
            (Some(duration), Some(count)) => TaskSpec::Fixed {
                duration: duration.checked_mul(count.get()).ok_or(Error::Event {
                    source: EventError::Overflow,
                })?,
            },
            (None, None) => base.clone(),
            _ => {
                return Err(Error::Configuration {
                    source: ConfigurationError::InvalidCount,
                });
            }
        };
        task.validate()?;
        Ok(task)
    }
}

/// 一次预约保留开始时的定义、任务规格及阶段期限。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveReservation {
    pub definition: ReservationDefinition,
    pub configuration_version: u64,
    pub generation: u64,
    pub stage: usize,
    pub stage_started_at: UtcMillis,
    pub deadline: Option<UtcMillis>,
    pub count: Option<NonZeroU32>,
    pub task: TaskSpec,
}

impl ActiveReservation {
    pub(super) fn begin(
        state: &ReservationState,
        base: &TaskSpec,
        count: Option<NonZeroU32>,
        at: UtcMillis,
    ) -> Result<Self, Error> {
        let definition = state.definition.clone();
        let task = definition.task(base, count)?;
        let deadline = deadline(&definition.stages[0], at)?;
        Ok(Self {
            definition,
            configuration_version: state.configuration_version,
            generation: state.last_generation.checked_add(1).ok_or(Error::Event {
                source: EventError::Overflow,
            })?,
            stage: 0,
            stage_started_at: at,
            deadline,
            count,
            task,
        })
    }

    pub(super) fn advance(&self, at: UtcMillis) -> Result<Self, Error> {
        self.check_time(at)?;
        if self.definition.stages[self.stage].signal != StageSignal::Immediate {
            return Err(Error::Operation {
                source: OperationError::UnexpectedSignal,
            });
        }
        let stage = self.stage.checked_add(1).ok_or(Error::Event {
            source: EventError::Overflow,
        })?;
        let next = self.definition.stages.get(stage).ok_or(Error::Operation {
            source: OperationError::UnexpectedSignal,
        })?;
        Ok(Self {
            stage,
            stage_started_at: at,
            deadline: deadline(next, at)?,
            ..self.clone()
        })
    }

    pub(super) fn check_time(&self, at: UtcMillis) -> Result<(), Error> {
        if at < self.stage_started_at {
            return Err(Error::Event {
                source: EventError::TimeOrder,
            });
        }
        if self.deadline.is_some_and(|deadline| at >= deadline) {
            return Err(Error::Operation {
                source: OperationError::ReservationOverdue,
            });
        }
        Ok(())
    }
}

fn deadline(stage: &ReservationStage, at: UtcMillis) -> Result<Option<UtcMillis>, Error> {
    stage
        .within
        .map(|duration| {
            at.checked_add(duration).ok_or(Error::Event {
                source: EventError::Overflow,
            })
        })
        .transpose()
}

/// 当前预约阶段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReservationPhase {
    Ready,
    Waiting(ActiveReservation),
    AwaitingJudgment(ActiveReservation),
}

/// 预约链的定义、节点与运行状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReservationState {
    pub definition: ReservationDefinition,
    pub configuration_version: u64,
    pub status: super::state::DefinitionStatus,
    pub nodes: u64,
    pub generation: u64,
    pub last_generation: u64,
    pub phase: ReservationPhase,
}
