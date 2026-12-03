//! 协议信号与来源；用户裁决使用独立的用户命令类型。

use quartz_types::Uuid;
use serde::{Deserialize, Serialize};
use snafu::Snafu;
use std::{fmt, num::NonZeroU32, str::FromStr, time::Duration};

/// 标识必须是规范的小写 UUID。
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
#[snafu(display("invalid canonical uuid"))]
pub struct ParseIdError;

macro_rules! uuid_id {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(Uuid);

        impl $name {
            /// 返回规范 UUID 文本。
            #[must_use]
            pub fn as_str(&self) -> &str {
                self.0.as_str()
            }
        }
        impl TryFrom<String> for $name {
            type Error = ParseIdError;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                Uuid::parse_canonical(&value)
                    .map(Self)
                    .map_err(|_| ParseIdError)
            }
        }
        impl FromStr for $name {
            type Err = ParseIdError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Self::try_from(value.to_owned())
            }
        }
        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0.into()
            }
        }
        impl From<Uuid> for $name {
            fn from(value: Uuid) -> Self {
                Self(value)
            }
        }
        impl From<$name> for Uuid {
            fn from(value: $name) -> Self {
                value.0
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(self.as_str())
            }
        }
    };
}

uuid_id!(ObjectId, "链、预约定义或国策的稳定 UUID。");
uuid_id!(SourceId, "外部信号源的稳定 UUID。");
uuid_id!(RequestId, "一次业务请求的幂等 UUID。");

/// UTC 毫秒时间戳。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UtcMillis(i64);

impl UtcMillis {
    /// 包装外壳提供的 UTC 毫秒值。
    #[must_use]
    pub fn new(value: i64) -> Self {
        Self(value)
    }

    /// 返回存储与传输使用的整数。
    #[must_use]
    pub fn get(self) -> i64 {
        self.0
    }

    pub(crate) fn checked_add(self, duration: Duration) -> Option<Self> {
        let millis = i64::try_from(duration.as_millis()).ok()?;
        self.0.checked_add(millis).map(Self)
    }
}

pub use quartz_types::FactId;

/// 信号来源由接入外壳确定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "source_id", rename_all = "snake_case")]
pub enum SignalSource {
    User,
    Hotkey,
    Tray,
    Cli,
    Monitor,
    External(SourceId),
}

/// 外部检测器提供的结构化观测。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Observation {
    Present,
    Absent,
    Count(u32),
    Duration(Duration),
}

/// 信号证据不包含电脑标题或任意外部正文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Evidence {
    None,
    FactRange { first: FactId, last: FactId },
    AvailabilityRange { first: FactId, last: FactId },
    External { observation: Observation },
}

pub use quartz_types::PolicySuggestion;

/// 外部信号中没有用户裁决变体。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "parameters", rename_all = "snake_case")]
pub enum SignalKind {
    Start { goal: Option<String> },
    Reserve { count: Option<NonZeroU32> },
    Immediate,
    ReportSuspected,
    PolicyEvidence { suggestion: PolicySuggestion },
    Heartbeat,
}

/// 所有信号入口共用的数据；心跳的对象为空。
///
/// 信号不能转换成用户命令，外壳只在用户入口构造用户命令。
/// ```compile_fail
/// use quartz_domain::selfreg::{ctdp::UserCommand, signal::Signal};
/// fn adjudicate_from_signal(signal: Signal) -> UserCommand {
///     signal.into()
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signal {
    pub source: SignalSource,
    pub kind: SignalKind,
    pub object: Option<ObjectId>,
    pub at: UtcMillis,
    pub request_uuid: RequestId,
    pub evidence: Evidence,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selfreg_id_parsers_keep_the_lowercase_boundary() {
        let lower = "a286737e-3855-43cb-98ee-c366344372d0";
        let upper = lower.to_ascii_uppercase();
        assert!(lower.parse::<ObjectId>().is_ok());
        assert!(upper.parse::<ObjectId>().is_err());
        assert!(upper.parse::<SourceId>().is_err());
        assert!(upper.parse::<RequestId>().is_err());
        let canonical: ObjectId = upper.parse::<Uuid>().expect("shared parser").into();
        assert_eq!(canonical.as_str(), lower);
    }

    #[test]
    fn selfreg_evidence_round_trips_max_sqlite_id_and_rejects_overflow() {
        for kind in ["fact_range", "availability_range"] {
            let text = format!(
                r#"{{"kind":"{kind}","first":9223372036854775807,"last":9223372036854775807}}"#
            );
            let evidence: Evidence = serde_json::from_str(&text).expect("stored evidence");
            assert_eq!(
                serde_json::to_string(&evidence).expect("encode evidence"),
                text
            );
            for (first, last) in [
                ("9223372036854775808", "9223372036854775808"),
                ("1", "18446744073709551615"),
                ("-1", "1"),
            ] {
                let text = format!(r#"{{"kind":"{kind}","first":{first},"last":{last}}}"#);
                assert!(serde_json::from_str::<Evidence>(&text).is_err(), "{text}");
            }
        }
    }
}
