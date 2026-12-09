use super::{
    ToolCall, bounded, budget, date, date_range, decode, default_budget, definition, invalid, ten,
    twenty,
};
use crate::output::OutputKind;
use quartz_protocol::Op;
use rmcp::{ErrorData, model::Tool};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Day {
    date: String,
    #[serde(default = "ten")]
    top_n: usize,
    #[serde(default)]
    include_hours: bool,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}

#[derive(Debug, Default, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Bucket {
    #[default]
    Day,
    Week,
}
#[derive(Debug, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Dimension {
    Category,
    App,
    Document,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Range {
    start_date: String,
    end_date: String,
    #[serde(default)]
    bucket: Bucket,
    #[serde(default)]
    dimensions: Option<Vec<Dimension>>,
    #[serde(default = "ten")]
    top_n: usize,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Default, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Detail {
    #[default]
    Category,
    App,
    Raw,
}
fn five() -> u64 {
    5
}
fn segments() -> usize {
    200
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Timeline {
    start_utc_ms: i64,
    end_utc_ms: i64,
    #[serde(default)]
    detail: Detail,
    #[serde(default = "five")]
    resolution_minutes: u64,
    #[serde(default = "segments")]
    max_segments: usize,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Default, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum GroupBy {
    #[default]
    App,
    Document,
    Website,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Unclassified {
    start_date: String,
    end_date: String,
    #[serde(default)]
    group_by: GroupBy,
    #[serde(default = "twenty")]
    top_n: usize,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Entity {
    date: String,
    app_id: Option<i64>,
    #[schemars(description = "本 MCP 会话签发的短期文档句柄")]
    document_id: Option<String>,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Categories {
    #[serde(default)]
    include_archived: bool,
    #[serde(default = "default_budget")]
    byte_budget: usize,
}

pub(super) fn catalog() -> Vec<Tool> {
    vec![
        definition::<Empty>("get_status", "读取 Quartz 核心状态与版本"),
        definition::<Day>(
            "day_summary",
            "读取指定逻辑日的指标与榜单；top_n 默认 10，上限 50",
        ),
        definition::<Range>(
            "range_summary",
            "读取左闭右开日期范围，最多 90 天；top_n 默认 10，上限 50",
        ),
        definition::<Timeline>(
            "timeline",
            "读取最多 48 小时的 UTC 时间线；分辨率 1–60 分钟，max_segments 默认及上限 200；raw 仅 detailed",
        ),
        definition::<Unclassified>(
            "unclassified",
            "读取最多 90 天的未分类数据；top_n 默认 20，上限 50；文档和网站维度仅 detailed",
        ),
        definition::<Entity>(
            "entity_detail",
            "读取以指定日期结束的七日应用或文档详情，二选一；文档句柄仅 detailed",
        ),
        definition::<Categories>(
            "list_categories",
            "读取分类 UUID、内置键和倾向；自定义名称仅 detailed",
        ),
    ]
}

pub(super) fn parse(name: &str, args: Value) -> Result<ToolCall, ErrorData> {
    let call = match name {
        "get_status" => {
            let _: Empty = decode(args)?;
            ToolCall::new(Op::CoreStatus, json!({}), OutputKind::Status)
        }
        "day_summary" => {
            let a: Day = decode(args)?;
            date(&a.date)?;
            let mut c = ToolCall::new(Op::QueryDay, json!({"local_date":a.date}), OutputKind::Day);
            c.top_n = bounded(a.top_n, 50)?;
            c.include_hours = a.include_hours;
            c.budget = budget(a.byte_budget)?;
            c
        }
        "range_summary" => {
            let a: Range = decode(args)?;
            date_range(&a.start_date, &a.end_date)?;
            let default_dimensions = a.dimensions.is_none();
            let dimensions = a
                .dimensions
                .unwrap_or_else(|| vec![Dimension::Category, Dimension::App]);
            if dimensions.is_empty() || dimensions.len() > 3 {
                return Err(invalid("dimensions 必须包含 1 到 3 个不同维度"));
            }
            let dims: Vec<_> = dimensions
                .iter()
                .map(|d| match d {
                    Dimension::Category => "category",
                    Dimension::App => "app",
                    Dimension::Document => "document",
                })
                .collect();
            if dims.iter().enumerate().any(|(i, d)| dims[..i].contains(d)) {
                return Err(invalid("dimensions 不得重复"));
            }
            let detailed = dims.contains(&"document");
            let mut c = ToolCall::new(
                Op::QueryRange,
                json!({
                    "start_date":a.start_date,
                    "end_date":a.end_date,
                    "bucket": match a.bucket {Bucket::Day=>"day",Bucket::Week=>"week"},
                    "dimensions":dims,
                }),
                OutputKind::Range,
            );
            c.top_n = bounded(a.top_n, 50)?;
            c.budget = budget(a.byte_budget)?;
            c.detailed_only = detailed;
            c.default_dimensions = default_dimensions;
            c
        }
        "timeline" => {
            let a: Timeline = decode(args)?;
            if !a
                .end_utc_ms
                .checked_sub(a.start_utc_ms)
                .is_some_and(|d| d > 0 && d <= 172_800_000)
            {
                return Err(invalid("UTC 范围必须大于 0 且不超过 48 小时"));
            }
            if !(1..=60).contains(&a.resolution_minutes) {
                return Err(invalid("resolution_minutes 必须在 1 到 60 之间"));
            }
            let mut c = ToolCall::new(
                Op::QueryTimeline,
                json!({
                    "start_utc_ms":a.start_utc_ms,
                    "end_utc_ms":a.end_utc_ms,
                    "detail":match a.detail {Detail::Category=>"category",Detail::App=>"app",Detail::Raw=>"raw"},
                    "ms_per_pixel":a.resolution_minutes*60_000,
                }),
                OutputKind::Timeline,
            );
            c.detailed_only = matches!(a.detail, Detail::Raw);
            c.top_n = bounded(a.max_segments, 200)?;
            c.budget = budget(a.byte_budget)?;
            c
        }
        "unclassified" => {
            let a: Unclassified = decode(args)?;
            date_range(&a.start_date, &a.end_date)?;
            let mut c = ToolCall::new(
                Op::QueryUnclassified,
                json!({
                    "start_date":a.start_date,
                    "end_date":a.end_date,
                    "group_by":match a.group_by {GroupBy::App=>"app",GroupBy::Document=>"document",GroupBy::Website=>"website"},
                }),
                OutputKind::Unclassified,
            );
            c.detailed_only = !matches!(a.group_by, GroupBy::App);
            c.top_n = bounded(a.top_n, 50)?;
            c.budget = budget(a.byte_budget)?;
            c
        }
        "entity_detail" => {
            let a: Entity = decode(args)?;
            date(&a.date)?;
            if a.app_id.is_some() == a.document_id.is_some() || a.app_id.is_some_and(|id| id <= 0) {
                return Err(invalid(
                    "app_id 与 document_id 必须二选一，app_id 必须为正整数",
                ));
            }
            let mut c = ToolCall::new(
                Op::QueryEntityDetail,
                json!({
                    "local_date":a.date,
                    "entity":{"kind":"app","id":a.app_id},
                }),
                OutputKind::Entity,
            );
            c.detailed_only = a.document_id.is_some();
            c.document_handle = a.document_id;
            c.budget = budget(a.byte_budget)?;
            c
        }
        "list_categories" => {
            let a: Categories = decode(args)?;
            let mut c = ToolCall::new(
                Op::CategoriesList,
                json!({"include_archived":a.include_archived}),
                OutputKind::Categories,
            );
            c.top_n = 500;
            c.budget = budget(a.byte_budget)?;
            c
        }
        _ => return Err(invalid("未知查询工具")),
    };
    Ok(call)
}
