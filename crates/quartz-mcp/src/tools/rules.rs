use super::{ToolCall, budget, decode, default_budget, definition, invalid, write_definition};
use crate::output::OutputKind;
use quartz_protocol::Op;
use rmcp::{ErrorData, model::Tool};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Kind {
    PolicyCheck,
    Classification,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct List {
    kind: Kind,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Default, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Format {
    #[default]
    Structured,
    Text,
}
#[derive(Debug, Default, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum View {
    #[default]
    Own,
    Effective,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Get {
    key: String,
    #[serde(default)]
    format: Format,
    #[serde(default)]
    view: View,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Validate {
    key: String,
    text: String,
    #[serde(default)]
    base_version: u32,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateRuleSet {
    key: String,
    text: String,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
fn key(value: &str) -> Result<(), ErrorData> {
    if value.is_empty()
        || !value
            .bytes()
            .all(|b| (b.is_ascii_lowercase() || b.is_ascii_digit()) || b"-_.".contains(&b))
    {
        return Err(invalid("规则集 key 无效"));
    }
    Ok(())
}
pub(super) fn catalog() -> Vec<Tool> {
    vec![
        definition::<List>(
            "list_rule_sets",
            "读取 policy_check 或 classification 规则集树；aggregate 返回统计",
        ),
        definition::<Get>(
            "get_rule_set",
            "读取规则集；text 仅 detailed，超预算整体拒绝；text 使用 own 视图，effective 请使用 structured",
        ),
        definition::<Validate>(
            "validate_rules",
            "校验最多 64 KiB 的 quartz-rules/1 文本，返回诊断码、路径和行列，不保存；语法见 quartz://docs/rule-format，国策检查写法见 quartz://docs/policy-design",
        ),
        write_definition::<CreateRuleSet>(
            "create_rule_set",
            "新建用户规则集（仅限 classification 或 policy_check，需先开启 MCP 写入权限）。classification 规则集创建后默认停用（可用 parent 指向已有分类集以 override/disable 差异修改）；policy_check 创建后可供 create_policy 引用。不可覆盖已有规则集，调用前应先用 validate_rules 校验",
        ),
    ]
}
pub(super) fn parse(name: &str, args: Value) -> Result<ToolCall, ErrorData> {
    match name {
        "list_rule_sets" => {
            let a: List = decode(args)?;
            let mut c = ToolCall::new(
                Op::RuleSetsTree,
                json!({"kind":match a.kind {Kind::PolicyCheck=>"policy_check",Kind::Classification=>"classification"}}),
                OutputKind::RuleSets,
            );
            c.top_n = 500;
            c.budget = budget(a.byte_budget)?;
            Ok(c)
        }
        "get_rule_set" => {
            let a: Get = decode(args)?;
            key(&a.key)?;
            if matches!(a.format, Format::Text) && matches!(a.view, View::Effective) {
                return Err(invalid(
                    "核心 text 导出只支持 own 视图，effective 请使用 structured",
                ));
            }
            let mut c = if matches!(a.format, Format::Text) {
                let mut c = ToolCall::new(
                    Op::RulesTextExport,
                    json!({"key":a.key}),
                    OutputKind::RuleText,
                );
                c.detailed_only = true;
                c
            } else {
                ToolCall::new(
                    Op::RuleSetsGet,
                    json!({
                        "key":a.key,
                        "view":match a.view {View::Own=>"own",View::Effective=>"effective"},
                    }),
                    OutputKind::RuleSet,
                )
            };
            c.top_n = 2000;
            c.budget = budget(a.byte_budget)?;
            Ok(c)
        }
        "validate_rules" => {
            let a: Validate = decode(args)?;
            key(&a.key)?;
            if a.text.len() > 65536 {
                return Err(invalid("text 超过 64 KiB"));
            }
            let mut c = ToolCall::new(
                Op::RulesTextValidate,
                json!({
                    "key":a.key,
                    "text":a.text,
                    "base_version":a.base_version,
                }),
                OutputKind::Validation,
            );
            c.top_n = 100;
            c.budget = budget(a.byte_budget)?;
            Ok(c)
        }
        "create_rule_set" => {
            let a: CreateRuleSet = decode(args)?;
            key(&a.key)?;
            if a.key.starts_with("builtin.") {
                return Err(invalid("用户规则集不能使用 builtin. 前缀"));
            }
            if a.text.len() > 65536 {
                return Err(invalid("text 超过 64 KiB"));
            }
            let mut c = ToolCall::new(
                Op::RulesTextImport,
                json!({
                    "key":a.key,
                    "text":a.text,
                    "base_version":0,
                }),
                OutputKind::CreatedRuleSet,
            );
            c.write_op = true;
            c.budget = budget(a.byte_budget)?;
            Ok(c)
        }
        _ => Err(invalid("未知规则工具")),
    }
}
