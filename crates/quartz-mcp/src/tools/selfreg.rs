use super::{
    ToolCall, bounded, budget, date, decode, default_budget, definition, invalid, twenty,
    write_definition,
};
use crate::output::OutputKind;
use quartz_protocol::Op;
use quartz_schema::selfreg::{PolicyEvaluationMode, SelfregRuleReference};
use rmcp::{ErrorData, model::Tool};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::num::NonZeroU32;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Day {
    date: String,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FocusList {
    #[serde(default = "twenty")]
    limit: usize,
    after: Option<String>,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FocusDetail {
    object_id: String,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum HistoryKind {
    Focus,
    Policy,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct History {
    kind: HistoryKind,
    #[serde(default = "twenty")]
    limit: usize,
    after: Option<u64>,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Default, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum PolicyView {
    #[default]
    Library,
    Tree,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Policies {
    #[serde(default)]
    view: PolicyView,
    #[serde(default = "twenty")]
    limit: usize,
    after: Option<String>,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Evaluate {
    date: String,
    #[serde(default = "twenty")]
    limit: usize,
    after: Option<String>,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum CreatePolicyKind {
    Passive,
    SemiPassive,
    Active,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum CreatePolicyEvaluation {
    Manual {},
    Automatic {
        rule_name: String,
        rule_version: u32,
    },
    AutomaticSuggestion {
        rule_name: String,
        rule_version: u32,
    },
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreatePolicy {
    #[schemars(
        description = "本次创建的唯一 UUID。重试时使用原 UUID 和相同参数。省略时由服务生成。"
    )]
    request_uuid: Option<String>,
    name: String,
    description: String,
    kind: CreatePolicyKind,
    evaluation: CreatePolicyEvaluation,
    #[serde(default)]
    strengthenable: Option<String>,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
fn object(value: &str) -> Result<(), ErrorData> {
    value
        .parse::<quartz_schema::selfreg::ProtocolObjectId>()
        .map(|_| ())
        .map_err(|_| invalid("object_id 或 after 必须为 UUID"))
}
fn after(value: &Option<String>) -> Result<(), ErrorData> {
    if let Some(value) = value {
        object(value)?;
    }
    Ok(())
}
pub(super) fn catalog() -> Vec<Tool> {
    vec![
        definition::<Day>(
            "selfreg_summary",
            "读取指定逻辑日的专注链、国策和复盘摘要；分析方法见资源 quartz://docs/selfreg-skill",
        ),
        definition::<FocusList>(
            "list_focus_chains",
            "分页读取专注链，limit 默认 20，上限 100",
        ),
        definition::<FocusDetail>("focus_detail", "按 UUID 读取专注对象状态和时长"),
        definition::<History>(
            "selfreg_history",
            "分页读取专注或国策历史，limit 默认 20，上限 100",
        ),
        definition::<Policies>(
            "list_policies",
            "读取国策库（未点亮国策）或国策树（已点亮国策），limit 默认 20，上限 100；tree 的 after 为上一页对象 UUID",
        ),
        definition::<Day>(
            "policy_review",
            "读取指定逻辑日的国策复盘与未知原因；分析方法见资源 quartz://docs/selfreg-skill",
        ),
        definition::<Evaluate>(
            "evaluate_policies",
            "只读评估指定逻辑日的国策，limit 默认 20，上限 100；建议交由用户裁决",
        ),
        write_definition::<CreatePolicy>(
            "create_policy",
            "在国策库中新建未点亮的国策（需先开启 MCP 写入权限）；不会自动点亮，点亮与结算仍由用户在 Quartz 国策页完成。自动评估或自动建议需引用已保存的 policy_check 规则全名与版本",
        ),
    ]
}
pub(super) fn parse(name: &str, args: Value) -> Result<ToolCall, ErrorData> {
    let mut c = match name {
        "selfreg_summary" | "policy_review" => {
            let a: Day = decode(args)?;
            let mut c = if name == "selfreg_summary" {
                ToolCall::new(
                    Op::SelfregPage,
                    json!({
                        "after":null,
                        "policy_after":null,
                    }),
                    OutputKind::Selfreg,
                )
            } else {
                ToolCall::new(Op::PolicyReview, json!({}), OutputKind::Review)
            };
            c.date = Some(date(&a.date)?);
            c.budget = budget(a.byte_budget)?;
            c.top_n = 100;
            c
        }
        "list_focus_chains" => {
            let a: FocusList = decode(args)?;
            after(&a.after)?;
            let mut c = ToolCall::new(
                Op::FocusChains,
                json!({
                    "archived":null,
                    "after":a.after,
                    "limit":bounded(a.limit,100)?,
                }),
                OutputKind::FocusList,
            );
            c.after = a.after.map(Value::String);
            c.top_n = a.limit;
            c.budget = budget(a.byte_budget)?;
            c
        }
        "focus_detail" => {
            let a: FocusDetail = decode(args)?;
            object(&a.object_id)?;
            let mut c = ToolCall::new(
                Op::FocusGet,
                json!({"object":a.object_id}),
                OutputKind::Focus,
            );
            c.budget = budget(a.byte_budget)?;
            c
        }
        "selfreg_history" => {
            let a: History = decode(args)?;
            let mut c = ToolCall::new(
                match a.kind {
                    HistoryKind::Focus => Op::FocusHistory,
                    HistoryKind::Policy => Op::PolicyHistory,
                },
                json!({
                    "object":null,
                    "after":a.after,
                    "limit":bounded(a.limit,100)?,
                }),
                OutputKind::History,
            );
            c.after = a.after.map(Value::from);
            c.top_n = a.limit;
            c.budget = budget(a.byte_budget)?;
            c
        }
        "list_policies" => {
            let a: Policies = decode(args)?;
            after(&a.after)?;
            let mut c = match a.view {
                PolicyView::Library => ToolCall::new(
                    Op::PolicyLibrary,
                    json!({
                        "archived":null,
                        "after":a.after,
                        "limit":bounded(a.limit,100)?,
                    }),
                    OutputKind::Policies,
                ),
                PolicyView::Tree => {
                    ToolCall::new(Op::PolicyTree, json!({}), OutputKind::PolicyTree)
                }
            };
            c.after = a.after.map(Value::String);
            c.top_n = bounded(a.limit, 100)?;
            c.budget = budget(a.byte_budget)?;
            c
        }
        "evaluate_policies" => {
            let a: Evaluate = decode(args)?;
            after(&a.after)?;
            let mut c = ToolCall::new(
                Op::PolicyEvaluate,
                json!({
                    "after":a.after,
                    "limit":bounded(a.limit,100)?,
                }),
                OutputKind::Evaluate,
            );
            c.date = Some(date(&a.date)?);
            c.after = a.after.map(Value::String);
            c.top_n = a.limit;
            c.budget = budget(a.byte_budget)?;
            c
        }
        "create_policy" => {
            let a: CreatePolicy = decode(args)?;
            if a.name.trim().is_empty() {
                return Err(invalid("国策名称不能为空"));
            }
            let evaluation = match a.evaluation {
                CreatePolicyEvaluation::Manual {} => PolicyEvaluationMode::Manual {},
                CreatePolicyEvaluation::Automatic {
                    rule_name,
                    rule_version,
                } => {
                    let Some(version) = NonZeroU32::new(rule_version) else {
                        return Err(invalid("自动评估规则名称不能为空且版本必须大于 0"));
                    };
                    if rule_name.trim().is_empty() {
                        return Err(invalid("自动评估规则名称不能为空且版本必须大于 0"));
                    }
                    PolicyEvaluationMode::Automatic {
                        check: SelfregRuleReference {
                            full_name: rule_name,
                            version,
                        },
                    }
                }
                CreatePolicyEvaluation::AutomaticSuggestion {
                    rule_name,
                    rule_version,
                } => {
                    let Some(version) = NonZeroU32::new(rule_version) else {
                        return Err(invalid("自动建议规则名称不能为空且版本必须大于 0"));
                    };
                    if rule_name.trim().is_empty() {
                        return Err(invalid("自动建议规则名称不能为空且版本必须大于 0"));
                    }
                    PolicyEvaluationMode::AutomaticSuggestion {
                        check: SelfregRuleReference {
                            full_name: rule_name,
                            version,
                        },
                    }
                }
            };
            // Use one stable identifier for the request and its new policy across retries.
            let id = match a.request_uuid {
                Some(value) => quartz_schema::Uuid::parse_canonical(&value)
                    .map_err(|_| invalid("request_uuid 必须为小写的标准 UUID"))?,
                None => quartz_schema::Uuid::new_v4()
                    .map_err(|_| ErrorData::internal_error("无法生成创建请求 UUID", None))?,
            };
            let mut definition = json!({
                "id": id,
                "version": 1,
                "name": a.name,
                "description": a.description,
                "kind": a.kind,
                "evaluation": evaluation,
            });
            if let Some(strengthenable) = a.strengthenable.filter(|s| !s.trim().is_empty()) {
                definition["strengthenable"] = json!(strengthenable);
            }
            let mut c = ToolCall::new(
                Op::PolicyCreate,
                json!({
                    "request_uuid":id,
                    "expected_version":quartz_schema::selfreg::SELFREG_CREATE_VERSION,
                    "definition":definition,
                }),
                OutputKind::CreatedPolicy,
            );
            c.write_op = true;
            c.budget = budget(a.byte_budget)?;
            c
        }
        _ => return Err(invalid("未知自控工具")),
    };
    if matches!(c.output, OutputKind::Selfreg) {
        c.top_n = 500;
    }
    Ok(c)
}
