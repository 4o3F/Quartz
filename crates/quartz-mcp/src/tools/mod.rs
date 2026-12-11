pub(crate) mod query;
pub(crate) mod rules;
pub(crate) mod selfreg;

use quartz_protocol::Op;
use quartz_schema::{settings::McpPrivacy, topic::LocalDate};
use rmcp::{
    ErrorData,
    model::{Tool, ToolAnnotations},
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::output::OutputKind;

#[derive(Debug, Clone)]
pub(crate) struct ToolCall {
    pub op: Op,
    pub body: Value,
    pub output: OutputKind,
    pub top_n: usize,
    pub budget: usize,
    pub date: Option<LocalDate>,
    pub document_handle: Option<String>,
    pub detailed_only: bool,
    pub write_op: bool,
    pub policy_create: bool,
    pub include_hours: bool,
    pub default_dimensions: bool,
    pub after: Option<Value>,
}

impl ToolCall {
    pub fn new(op: Op, body: Value, output: OutputKind) -> Self {
        Self {
            op,
            body,
            output,
            top_n: 50,
            budget: 24 * 1024,
            date: None,
            document_handle: None,
            detailed_only: false,
            write_op: false,
            policy_create: false,
            include_hours: false,
            default_dimensions: false,
            after: None,
        }
    }
    pub fn check_privacy(&self, privacy: McpPrivacy) -> Result<(), ErrorData> {
        if self.detailed_only && privacy == McpPrivacy::Aggregate {
            return Err(invalid("该参数需要在 Quartz 设置中选择 detailed 隐私档"));
        }
        Ok(())
    }
}

pub(crate) fn invalid(message: &'static str) -> ErrorData {
    ErrorData::invalid_params(message, None)
}

pub(crate) fn decode<T: DeserializeOwned>(value: Value) -> Result<T, ErrorData> {
    serde_json::from_value(value).map_err(|_| invalid("参数缺失、类型错误或包含未知字段"))
}

pub(crate) fn date(value: &str) -> Result<LocalDate, ErrorData> {
    let date: LocalDate = value
        .parse()
        .map_err(|_| invalid("日期必须为 YYYY-MM-DD"))?;
    if value.len() != 10 || date.to_string() != value {
        return Err(invalid("日期必须为 YYYY-MM-DD"));
    }
    Ok(date)
}

pub(crate) fn date_range(start: &str, end: &str) -> Result<(), ErrorData> {
    let start = date(start)?;
    let end = date(end)?;
    let max = start
        .checked_add(jiff::Span::new().days(90))
        .map_err(|_| invalid("日期范围无效"))?;
    if end <= start || end > max {
        return Err(invalid("日期范围为左闭右开，必须大于 0 且不超过 90 天"));
    }
    Ok(())
}

pub(crate) fn bounded(value: usize, max: usize) -> Result<usize, ErrorData> {
    if value == 0 || value > max {
        return Err(invalid("数量参数超出允许范围"));
    }
    Ok(value)
}

pub(crate) fn budget(value: usize) -> Result<usize, ErrorData> {
    if !(4096..=65536).contains(&value) {
        return Err(invalid("byte_budget 必须在 4096 到 65536 之间"));
    }
    Ok(value)
}

pub(crate) fn default_budget() -> usize {
    24 * 1024
}
pub(crate) fn ten() -> usize {
    10
}
pub(crate) fn twenty() -> usize {
    20
}

fn definition<T: JsonSchema>(name: &'static str, description: &'static str) -> Tool {
    let schema = schemars::schema_for!(T).to_value();
    let mut tool = Tool::new(
        name,
        description,
        schema.as_object().expect("object schema").clone(),
    );
    tool.annotations = Some(
        ToolAnnotations::new()
            .read_only(true)
            .destructive(false)
            .idempotent(true)
            .open_world(false),
    );
    tool
}

fn write_definition<T: JsonSchema>(name: &'static str, description: &'static str) -> Tool {
    let schema = schemars::schema_for!(T).to_value();
    let mut tool = Tool::new(
        name,
        description,
        schema.as_object().expect("object schema").clone(),
    );
    tool.annotations = Some(
        ToolAnnotations::new()
            .read_only(false)
            .destructive(false)
            .idempotent(false)
            .open_world(false),
    );
    tool
}

pub(crate) fn catalog() -> Vec<Tool> {
    let mut tools = query::catalog();
    tools.extend(rules::catalog());
    tools.extend(selfreg::catalog());
    tools
}

pub(crate) fn parse(name: &str, args: Value) -> Result<ToolCall, ErrorData> {
    match name {
        "get_status" | "day_summary" | "range_summary" | "timeline" | "unclassified"
        | "entity_detail" | "list_categories" => query::parse(name, args),
        "list_rule_sets" | "get_rule_set" | "validate_rules" | "create_rule_set" => {
            rules::parse(name, args)
        }
        "selfreg_summary" | "list_focus_chains" | "focus_detail" | "selfreg_history"
        | "list_policies" | "policy_review" | "evaluate_policies" | "create_policy" => {
            selfreg::parse(name, args)
        }
        _ => Err(invalid("未知工具")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn tool_catalog_matches_expected_read_and_draft_write_tools() {
        let tools = catalog();
        let expected = [
            "get_status",
            "day_summary",
            "range_summary",
            "timeline",
            "unclassified",
            "entity_detail",
            "list_categories",
            "list_rule_sets",
            "get_rule_set",
            "validate_rules",
            "create_rule_set",
            "selfreg_summary",
            "list_focus_chains",
            "focus_detail",
            "selfreg_history",
            "list_policies",
            "policy_review",
            "evaluate_policies",
            "create_policy",
        ];
        assert_eq!(
            tools.iter().map(|t| t.name.as_ref()).collect::<Vec<_>>(),
            expected
        );
        for tool in tools {
            let annotations = tool.annotations.expect("annotations");
            let is_write = matches!(tool.name.as_ref(), "create_rule_set" | "create_policy");
            assert_eq!(annotations.read_only_hint, Some(!is_write), "{}", tool.name);
            assert_eq!(annotations.destructive_hint, Some(false), "{}", tool.name);
        }
        for (name, args) in [
            ("get_status", json!({})),
            ("day_summary", json!({"date":"2026-01-01"})),
            (
                "range_summary",
                json!({"start_date":"2026-01-01","end_date":"2026-01-08"}),
            ),
            ("timeline", json!({"start_utc_ms":0,"end_utc_ms":1000})),
            (
                "unclassified",
                json!({"start_date":"2026-01-01","end_date":"2026-01-08"}),
            ),
            ("entity_detail", json!({"date":"2026-01-01","app_id":1})),
            ("list_categories", json!({})),
            ("list_rule_sets", json!({"kind":"classification"})),
            ("get_rule_set", json!({"key":"user.rules"})),
            ("get_rule_set", json!({"key":"user.rules","format":"text"})),
            ("validate_rules", json!({"key":"user.rules","text":""})),
            ("create_rule_set", json!({"key":"user.new_rules","text":""})),
            ("selfreg_summary", json!({"date":"2026-01-01"})),
            ("list_focus_chains", json!({})),
            (
                "focus_detail",
                json!({"object_id":"11111111-1111-4111-8111-111111111111"}),
            ),
            ("selfreg_history", json!({"kind":"focus"})),
            ("selfreg_history", json!({"kind":"policy"})),
            ("list_policies", json!({"view":"library"})),
            ("list_policies", json!({"view":"tree"})),
            ("policy_review", json!({"date":"2026-01-01"})),
            ("evaluate_policies", json!({"date":"2026-01-01"})),
            (
                "create_policy",
                json!({
                    "name":"早睡",
                    "description":"23 点前停止娱乐",
                    "kind":"passive",
                    "evaluation":{"kind":"manual"}
                }),
            ),
        ] {
            let call = parse(name, args).expect("catalog arguments");
            assert!(
                quartz_protocol::Role::Mcp.authorize(call.op).is_ok(),
                "{name}"
            );
        }
    }
    #[test]
    fn tool_arguments_enforce_ranges() {
        for (name, args) in [
            ("day_summary", json!({"date":"2026-02-30"})),
            (
                "day_summary",
                json!({
                    "date":"2026-01-01",
                    "top_n":51,
                }),
            ),
            (
                "range_summary",
                json!({
                    "start_date":"2026-01-01",
                    "end_date":"2026-05-01",
                }),
            ),
            (
                "timeline",
                json!({
                    "start_utc_ms":0,
                    "end_utc_ms":172800001,
                }),
            ),
            (
                "timeline",
                json!({
                    "start_utc_ms":0,
                    "end_utc_ms":1,
                    "resolution_minutes":0,
                }),
            ),
            ("entity_detail", json!({"date":"2026-01-01"})),
            ("selfreg_summary", json!({})),
            ("list_focus_chains", json!({"limit":0})),
            (
                "day_summary",
                json!({
                    "date":"2026-01-01",
                    "byte_budget":4095,
                }),
            ),
        ] {
            assert!(parse(name, args).is_err(), "{name}");
        }
        let call = parse(
            "unclassified",
            json!({
                "start_date":"2026-01-01",
                "end_date":"2026-01-02",
                "group_by":"website",
            }),
        )
        .expect("args");
        assert!(call.check_privacy(McpPrivacy::Aggregate).is_err());
        assert!(call.check_privacy(McpPrivacy::Detailed).is_ok());
    }
}
