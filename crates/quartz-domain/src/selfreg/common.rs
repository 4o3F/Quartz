//! CTDP 与 RSIP 共用的逻辑日、处理时钟和事件字段。

use super::signal::{ObjectId, RequestId, SignalSource, UtcMillis};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use snafu::Snafu;

/// 外壳已经解析的逻辑日期及 UTC 半开区间。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogicalDay {
    #[serde(with = "date")]
    pub date: Date,
    pub start: UtcMillis,
    pub end: UtcMillis,
}

impl LogicalDay {
    pub(super) fn validate(&self) -> Result<(), ValidationError> {
        if self.start >= self.end {
            return Err(ValidationError::InvalidLogicalDay);
        }
        Ok(())
    }
}

/// 本次处理的时钟与逻辑日，回放时直接使用记录值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub at: UtcMillis,
    pub logical_day: LogicalDay,
}

impl Context {
    pub(super) fn validate(&self) -> Result<(), ValidationError> {
        self.logical_day.validate()?;
        if self.at < self.logical_day.start || self.at >= self.logical_day.end {
            return Err(ValidationError::InvalidContext);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
pub(super) enum ValidationError {
    #[snafu(display("invalid logical day"))]
    InvalidLogicalDay,
    #[snafu(display("event clock is outside its logical day"))]
    InvalidContext,
}

/// 已记录事件使用的时钟、来源与定义修订。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventMetadata {
    pub object: ObjectId,
    pub context: Context,
    pub request_uuid: RequestId,
    pub source: SignalSource,
    pub signal_at: Option<UtcMillis>,
    pub configuration_version: u64,
}

pub(super) mod date {
    use jiff::civil::Date;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(in crate::selfreg) fn serialize<S: Serializer>(
        date: &Date,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_str(date)
    }

    pub(in crate::selfreg) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Date, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests;
