//! 链定义与配置校验。

use super::{Error, Hierarchy};
use crate::selfreg::ctdp::ConfigurationError;
use crate::selfreg::signal::ObjectId;
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub(super) const CONFIG_VERSION: u32 = 1;

/// 每次任务的完成要求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TaskSpec {
    Fixed { duration: Duration },
    Open,
}

impl TaskSpec {
    pub(super) fn validate(&self) -> Result<(), Error> {
        if let Self::Fixed { duration } = self {
            validate_duration(*duration)?;
        }
        Ok(())
    }
}

pub use quartz_types::Observability;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MonitorCondition {
    Distraction,
    Locked { after: Duration },
    Away { after: Duration },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorSettings {
    pub version: u32,
    pub grace: Duration,
    pub conditions: Vec<MonitorCondition>,
}
impl Default for MonitorSettings {
    fn default() -> Self {
        Self {
            version: 1,
            grace: Duration::from_secs(15),
            conditions: vec![
                MonitorCondition::Distraction,
                MonitorCondition::Locked {
                    after: Duration::from_secs(300),
                },
                MonitorCondition::Away {
                    after: Duration::from_secs(300),
                },
            ],
        }
    }
}
impl MonitorSettings {
    fn validate(&self) -> Result<(), Error> {
        validate_version(self.version)?;
        validate_duration(self.grace)?;
        for (index, condition) in self.conditions.iter().enumerate() {
            if self.conditions[..index].iter().any(|previous| {
                std::mem::discriminant(previous) == std::mem::discriminant(condition)
            }) {
                return Err(Error::Configuration {
                    source: ConfigurationError::InvalidDefinition,
                });
            }
            if let MonitorCondition::Locked { after } | MonitorCondition::Away { after } = condition
                && !after.is_zero()
            {
                validate_duration(*after)?;
            }
        }
        Ok(())
    }
}

/// 一条主链的版本化配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainDefinition {
    pub version: u32,
    pub id: ObjectId,
    pub name: String,
    pub marker: String,
    pub task: TaskSpec,
    pub observability: Observability,
    pub default_unit_type: Option<String>,
    #[serde(default)]
    pub hierarchy: Option<Hierarchy>,
    #[serde(default)]
    pub monitor: MonitorSettings,
}

impl ChainDefinition {
    /// 校验配置版本、文字与时长。
    ///
    /// # Errors
    /// 不支持的版本、空白定义或无效时长返回错误。
    pub fn validate(&self) -> Result<(), Error> {
        validate_version(self.version)?;
        if self.name.trim().is_empty()
            || self.marker.trim().is_empty()
            || self
                .default_unit_type
                .as_ref()
                .is_some_and(|label| label.trim().is_empty())
        {
            return Err(Error::Configuration {
                source: ConfigurationError::InvalidDefinition,
            });
        }
        self.task.validate()?;
        self.monitor.validate()?;
        if let Some(hierarchy) = &self.hierarchy {
            hierarchy.validate()?;
        }
        Ok(())
    }
}

pub(super) fn validate_version(version: u32) -> Result<(), Error> {
    if version != CONFIG_VERSION {
        return Err(Error::Configuration {
            source: ConfigurationError::UnsupportedVersion { version },
        });
    }
    Ok(())
}

pub(super) fn validate_duration(duration: Duration) -> Result<(), Error> {
    if duration.is_zero()
        || !duration.subsec_nanos().is_multiple_of(1_000_000)
        || i64::try_from(duration.as_millis()).is_err()
    {
        return Err(Error::Configuration {
            source: ConfigurationError::InvalidDuration,
        });
    }
    Ok(())
}
