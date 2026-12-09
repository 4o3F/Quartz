use super::{ToolCall, bounded, budget, date, decode, default_budget, definition, invalid, twenty};
use crate::output::OutputKind;
use quartz_protocol::Op;
use rmcp::{ErrorData, model::Tool};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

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
            "读取国策库或国策树，limit 默认 20，上限 100；tree 的 after 为上一页对象 UUID",
        ),
        definition::<Day>(
            "policy_review",
            "读取指定逻辑日的国策复盘与未知原因；分析方法见资源 quartz://docs/selfreg-skill",
        ),
        definition::<Evaluate>(
            "evaluate_policies",
            "只读评估指定逻辑日的国策，limit 默认 20，上限 100；建议交由用户裁决",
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
        _ => return Err(invalid("未知自控工具")),
    };
    if matches!(c.output, OutputKind::Selfreg) {
        c.top_n = 500;
    }
    Ok(c)
}
