//! 国策定义与不透明检查引用。

use super::Error;
use crate::selfreg::signal::ObjectId;
use serde::{Deserialize, Serialize};

/// 国策对应的行为类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyKind {
    Passive,
    SemiPassive,
    Active,
}

/// 规则全名与已保存版本，由规则模块解释。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyCheckRef {
    pub full_name: String,
    pub version: u32,
}

/// 自动评估持有检查引用，结果可作为结算建议。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EvaluationMode {
    Manual,
    Automatic { check: PolicyCheckRef },
    AutomaticSuggestion { check: PolicyCheckRef },
}

/// 国策库与点亮树共用的版本化定义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyDefinition {
    pub version: u32,
    pub id: ObjectId,
    pub name: String,
    pub description: String,
    pub kind: PolicyKind,
    pub evaluation: EvaluationMode,
    /// 每级的用户说明；None 表示不可强化。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strengthenable: Option<String>,
}

impl PolicyDefinition {
    /// 校验配置版本、文字及检查引用。
    ///
    /// # Errors
    /// 无效版本、空白文字或无效规则引用返回错误。
    pub fn validate(&self) -> Result<(), Error> {
        if self.version != 1 {
            return Err(Error::UnsupportedVersion {
                version: self.version,
            });
        }
        if self
            .strengthenable
            .as_ref()
            .is_some_and(|text| text.trim().is_empty() || text.chars().count() > 200)
        {
            return Err(Error::InvalidStrengthDescription);
        }
        if self.name.trim().is_empty() || self.description.trim().is_empty() {
            return Err(Error::InvalidDefinition);
        }
        if let EvaluationMode::Automatic { check } | EvaluationMode::AutomaticSuggestion { check } =
            &self.evaluation
            && (check.full_name.trim().is_empty() || check.version == 0)
        {
            return Err(Error::InvalidPolicyCheck);
        }
        Ok(())
    }
}
