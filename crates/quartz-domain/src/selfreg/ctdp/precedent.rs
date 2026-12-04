//! 文字判例与不透明机器规则引用。

use super::Error;
use crate::selfreg::ctdp::JudgmentError;
use crate::selfreg::signal::RequestId;
use serde::{Deserialize, Serialize};
use std::fmt;

/// 判例的稳定 UUID。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PrecedentId(RequestId);

impl PrecedentId {
    /// 包装已经验证的 UUID。
    #[must_use]
    pub fn new(id: RequestId) -> Self {
        Self(id)
    }

    /// 返回规范 UUID 文本。
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for PrecedentId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 由规则模块解释的规则全名与已保存版本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineConditionRef {
    pub full_name: String,
    pub version: u32,
}

/// 用户文字为必填，机器条件仅作为引用保存。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Precedent {
    pub id: PrecedentId,
    pub text: String,
    pub machine_condition: Option<MachineConditionRef>,
}

impl Precedent {
    /// 校验文字和引用，不解析机器条件。
    ///
    /// # Errors
    /// 文字为空白、引用名称为空白或规则版本为零时返回错误。
    pub fn validate(&self) -> Result<(), Error> {
        if self.text.trim().is_empty() {
            return Err(Error::Judgment {
                source: JudgmentError::InvalidPrecedentText,
            });
        }
        if self.machine_condition.as_ref().is_some_and(|reference| {
            reference.full_name.trim().is_empty() || reference.version == 0
        }) {
            return Err(Error::Judgment {
                source: JudgmentError::InvalidMachineCondition,
            });
        }
        Ok(())
    }
}

/// 用户选择新增判例或复用本代次判例。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "precedent", rename_all = "snake_case")]
pub enum PrecedentChoice {
    New(Precedent),
    Existing(PrecedentId),
}

/// 判例内容不变，复用计数由事件累计。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrecedentRecord {
    pub precedent: Precedent,
    pub generation: u64,
    pub reuse_count: u64,
}
