//! MCP response projections and session document handles.

mod common;
mod handles;
mod projection;
mod query;
mod rules;
mod selfreg;

#[cfg(test)]
mod tests;

use quartz_schema::{
    categories::CategoriesListResponse,
    query::{QueryEntityDetailResponse, QueryUnclassifiedResponse},
    rules::{
        RuleSetsGetResponse, RuleSetsTreeResponse, RuleSetsWriteResponse, RulesTextExportResponse,
        RulesTextValidateResponse,
    },
    selfreg::{
        FocusChainsResponse, FocusGetResponse, PolicyEvaluateResponse, PolicyLibraryResponse,
        PolicyTreeResponse, SelfregPageResponse, SelfregReceipt,
    },
    settings::McpPrivacy,
    status::CoreStatusResponse,
};
use rmcp::ErrorData;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::tools::{ToolCall, invalid};

use common::{category, work};
use query::{day, detail_reference_range, range, timeline};
use rules::{diagnostic_path, rule_entry};
use selfreg::{focus, focus_id, history, policy, review, suggestion};

pub(crate) use handles::Handles;
pub(crate) use projection::Projection;

#[derive(Debug, Clone, Copy)]
pub(crate) enum OutputKind {
    Status,
    Day,
    Range,
    Timeline,
    Unclassified,
    Entity,
    Categories,
    RuleSets,
    RuleSet,
    RuleText,
    Validation,
    CreatedRuleSet,
    Selfreg,
    FocusList,
    Focus,
    History,
    Policies,
    PolicyTree,
    Review,
    Evaluate,
    CreatedPolicy,
}

fn read<T: for<'de> Deserialize<'de>>(value: Value) -> Result<T, ErrorData> {
    serde_json::from_value(value).map_err(|_| ErrorData::internal_error("核心响应格式不匹配", None))
}
fn minutes(ms: i64) -> f64 {
    (ms as f64 / 600.0).round() / 100.0
}
fn unsigned_minutes(ms: u64) -> f64 {
    (ms as f64 / 600.0).round() / 100.0
}
fn detailed(privacy: McpPrivacy) -> bool {
    privacy == McpPrivacy::Detailed
}

pub(crate) fn project(
    call: &ToolCall,
    value: Value,
    privacy: McpPrivacy,
) -> Result<Projection, ErrorData> {
    let mut p = match call.output {
        OutputKind::Status => {
            let r: CoreStatusResponse = read(value)?;
            Projection::new(json!({
                "recording":r.recording,
                "stop_reason":r.stop_reason,
                "database":r.database,
                "core_version":r.core_version,
            }))
        }
        OutputKind::Day => day(read(value)?, call, privacy),
        OutputKind::Range => range(read(value)?, call, privacy),
        OutputKind::Timeline => timeline(read(value)?, privacy),
        OutputKind::Unclassified => {
            let mut r: QueryUnclassifiedResponse = read(value)?;
            let document_range = detail_reference_range(
                r.reference_range,
                call,
                &r.time_zone,
                r.day_start_offset_min,
            );
            r.items.sort_by_key(|x| std::cmp::Reverse(x.active_ms));
            let mut p = Projection::new(json!({
                "time_zone":r.time_zone,
                "day_start_offset_minutes":r.day_start_offset_min,
                "core_truncated":r.truncated,
            }));
            let field = if r.truncated {
                "partial_unclassified_minutes"
            } else {
                "total_unclassified_minutes"
            };
            p.summary[field] = json!(minutes(r.items.iter().map(|x| x.active_ms).sum()));
            p.truncated = r.truncated;
            for row in r.items {
                if let Some(entity) = work(&row.entity, privacy) {
                    p.work_row(
                        json!({
                            "entity":entity,
                            "active_minutes":minutes(row.active_ms),
                        }),
                        &row.entity,
                        document_range,
                    );
                }
            }
            p
        }
        OutputKind::Entity => {
            let r: QueryEntityDetailResponse = read(value)?;
            let mut p = Projection::new(
                json!({"total_active_minutes":minutes(r.daily.iter().map(|d| d.active_ms).sum())}),
            );
            p.truncated = r.truncated;
            for d in r.daily {
                p.row(json!({
                    "kind":"daily",
                    "date":d.local_date,
                    "active_minutes":minutes(d.active_ms),
                }));
            }
            for rule in r.rules {
                let mut row = json!({
                    "kind":"classification",
                    "category":category(&rule.category,privacy),
                });
                if detailed(privacy) {
                    row["rule"] = json!(rule.rule);
                    row["label"] = json!(rule.label);
                }
                p.row(row);
            }
            if detailed(privacy) {
                for title in r.titles {
                    p.row(json!({
                        "kind":"title",
                        "title":title.title,
                        "duration_minutes":minutes(title.duration_ms),
                    }));
                }
            }
            p
        }
        OutputKind::Categories => {
            let r: CategoriesListResponse = read(value)?;
            let mut p = Projection::new(json!({"category_count":r.entities.len()}));
            p.truncated = r.truncated;
            for c in r.entities {
                let mut row = json!({
                    "uuid":c.uuid,
                    "builtin_key":c.builtin_key,
                    "tendency":c.tendency,
                    "parent_uuid":c.parent_uuid,
                    "archived":c.archived,
                });
                if detailed(privacy) {
                    row["name"] = json!(c.name);
                }
                p.row(row);
            }
            p
        }
        OutputKind::RuleSets => {
            let r: RuleSetsTreeResponse = read(value)?;
            let mut p = Projection::new(json!({
                "kind":r.kind,
                "set_count":r.nodes.len(),
                "added_count":r.nodes.iter().map(|n|n.counts.added).sum::<usize>(),
                "overridden_count":r.nodes.iter().map(|n|n.counts.overridden).sum::<usize>(),
                "disabled_count":r.nodes.iter().map(|n|n.counts.disabled).sum::<usize>(),
            }));
            p.truncated = r.truncated;
            if detailed(privacy) {
                for n in r.nodes {
                    p.row(json!({
                        "key":n.key,
                        "name":n.name,
                        "parent":n.parent,
                        "version":n.version,
                        "enabled":n.enabled,
                        "added":n.counts.added,
                        "overridden":n.counts.overridden,
                        "disabled":n.counts.disabled,
                    }));
                }
            }
            p
        }
        OutputKind::RuleSet => {
            let r: RuleSetsGetResponse = read(value)?;
            let mut p = Projection::new(json!({
                "version":r.version,
                "parent_version":r.parent_version,
                "entry_count":r.entries.len(),
            }));
            p.truncated = r.truncated;
            if detailed(privacy) {
                p.summary["key"] = json!(r.key);
                p.summary["name"] = json!(r.name);
                for e in r.entries {
                    p.row(rule_entry(&e));
                }
            }
            p
        }
        OutputKind::RuleText => {
            let r: RulesTextExportResponse = read(value)?;
            let mut p = Projection::new(json!({"text":r.text}));
            p.indivisible = true;
            p
        }
        OutputKind::Validation => {
            let r: RulesTextValidateResponse = read(value)?;
            let mut p = Projection::new(json!({
                "valid":r.valid,
                "diagnostic_count":r.diagnostics.len(),
            }));
            p.truncated = r.truncated;
            for d in r.diagnostics {
                p.row(json!({
                    "code":d.code,
                    "path":if detailed(privacy) {d.path} else {diagnostic_path(&d.path)},
                    "line":d.location.as_ref().map(|l|l.line),
                    "column":d.location.as_ref().map(|l|l.column),
                }));
            }
            p
        }
        OutputKind::CreatedRuleSet => {
            let r: RuleSetsWriteResponse = read(value)?;
            let first = r
                .sets
                .first()
                .ok_or_else(|| ErrorData::internal_error("核心响应缺少规则集版本", None))?;
            Projection::new(json!({
                "key": first.key,
                "version": first.version,
                "deleted": first.deleted,
            }))
        }
        OutputKind::CreatedPolicy => {
            let receipt: SelfregReceipt = read(value)?;
            if json!(receipt.request_uuid) != call.body["request_uuid"] {
                return Err(ErrorData::internal_error("核心回执与创建请求不匹配", None));
            }
            Projection::new(json!({
                "object_id": receipt.request_uuid,
                "request_uuid": receipt.request_uuid,
                "lit": false,
                "state_version": receipt.state_version,
            }))
        }
        OutputKind::FocusList => {
            let r: FocusChainsResponse = read(value)?;
            let mut p = Projection::new(json!({"chain_count":r.chains.len()}));
            p.paginated = true;
            p.next = r.next.map(|n| json!(n));
            for s in r.chains {
                p.page_row(focus(&s, privacy), json!(focus_id(&s)));
            }
            p
        }
        OutputKind::Focus => {
            let r: FocusGetResponse = read(value)?;
            Projection::new(focus(&r.state, privacy))
        }
        OutputKind::History => history(read(value)?, privacy),
        OutputKind::Policies => {
            let r: PolicyLibraryResponse = read(value)?;
            let mut p = Projection::new(json!({"policy_count":r.policies.len()}));
            p.paginated = true;
            p.next = r.next.map(|n| json!(n));
            for s in r.policies {
                p.page_row(policy(&s, privacy), json!(s.definition.id));
            }
            p
        }
        OutputKind::PolicyTree => {
            let r: PolicyTreeResponse = read(value)?;
            let mut p = Projection::new(json!({
                "policy_count":r.nodes.len(),
                "lit_today":r.lit_today,
                "date":r.logical_day.date,
            }));
            p.paginated = true;
            let mut started = call.after.is_none();
            for row in r.nodes {
                if !started {
                    if Some(json!(row.policy.definition.id)) == call.after {
                        started = true;
                    }
                    continue;
                }
                let mut v = policy(&row.policy, privacy);
                v["depth"] = json!(row.depth);
                p.page_row(v, json!(row.policy.definition.id));
            }
            if !started {
                return Err(invalid("国策树游标已失效，请从第一页重新查询"));
            }
            p
        }
        OutputKind::Review => review(read(value)?, privacy),
        OutputKind::Evaluate => {
            let r: PolicyEvaluateResponse = read(value)?;
            let mut p = Projection::new(json!({"suggestion_count":r.suggestions.len()}));
            p.paginated = true;
            p.next = r.next.map(|n| json!(n));
            for s in r.suggestions {
                p.page_row(suggestion(&s, privacy), json!(s.policy));
            }
            p
        }
        OutputKind::Selfreg => {
            let r: SelfregPageResponse = read(value)?;
            let mut p = Projection::new(json!({
                "date":r.review.logical_day.date,
                "chain_count":r.chains.chains.len(),
                "policy_count":r.library.policies.len(),
                "lit_count":r.library.policies.iter().filter(|p|p.lit).count(),
                "history_complete":r.review.history_complete,
                "focus_event_count":r.history.events.len(),
                "policy_event_count":r.policy_history.events.len(),
            }));
            p.truncated = r.chains.next.is_some()
                || r.library.next.is_some()
                || r.history.next.is_some()
                || r.policy_history.next.is_some();
            for s in r.chains.chains {
                p.row(json!({
                    "kind":"focus",
                    "state":focus(&s,privacy),
                }));
            }
            for row in r.review.policies {
                p.row(json!({
                    "kind":"policy_review",
                    "policy":policy(&row.policy,privacy),
                    "result":row.result,
                    "suggestions":row.suggestions.iter().map(|s|suggestion(s,privacy)).collect::<Vec<_>>(),
                }));
            }
            p
        }
    };
    p.after = call.after.clone();
    if !matches!(call.output, OutputKind::Day | OutputKind::Range) {
        p.cap(call.top_n);
    }
    Ok(p)
}
