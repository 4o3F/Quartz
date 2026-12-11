use quartz_schema::rules::{PolicyPredicate, RuleApp, RuleCondition, RuleSetEntry};
use serde_json::{Value, json};

use super::unsigned_minutes;

pub(super) fn diagnostic_path(path: &str) -> String {
    let mut safe = String::new();
    for part in path.split('.') {
        if !safe.is_empty() {
            safe.push('.');
        }
        let field_end = part.find('[').unwrap_or(part.len());
        let field = &part[..field_end];
        if !matches!(
            field,
            "format"
                | "set"
                | "key"
                | "kind"
                | "name"
                | "parent"
                | "description"
                | "precedent"
                | "rule"
                | "override"
                | "disable"
                | "entry"
                | "label"
                | "priority"
                | "id"
                | "target"
                | "reason"
                | "match"
                | "when"
                | "caps"
                | "predicate"
                | "category"
                | "app"
                | "pattern"
                | "preset"
                | "window_title"
                | "web"
                | "detector"
                | "languages"
                | "verified"
                | "label_key"
                | "field"
                | "op"
                | "value"
                | "case_sensitive"
                | "negate"
        ) {
            if !path.is_empty() {
                safe.push_str("<field>");
            }
            break;
        }
        safe.push_str(field);
        let mut indices = &part[field_end..];
        while !indices.is_empty() {
            if !indices.starts_with('[') {
                safe.push_str("<field>");
                return safe;
            }
            let Some(end) = indices.find(']') else {
                safe.push_str("<field>");
                return safe;
            };
            let index = &indices[1..end];
            if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
                safe.push_str("<field>");
                return safe;
            }
            safe.push_str(&indices[..=end]);
            indices = &indices[end + 1..];
        }
    }
    safe
}

fn rule_condition(c: &RuleCondition) -> Value {
    json!({
        "field":c.field,
        "op":c.op,
        "value":c.value,
        "case_sensitive":c.case_sensitive,
        "negate":c.negate,
    })
}
pub(super) fn rule_entry(e: &RuleSetEntry) -> Value {
    let c = &e.content;
    let conditions = c
        .when
        .as_ref()
        .map(|list| list.iter().map(rule_condition).collect::<Vec<_>>());
    let predicate = c.predicate.as_ref().map(|p| match p {
        PolicyPredicate::DurationLimit {
            start,
            end,
            max_duration_ms,
        } => json!({
            "kind":"duration_limit",
            "start":start,
            "end":end,
            "max_duration_minutes":unsigned_minutes(*max_duration_ms),
        }),
        PolicyPredicate::AnchorAbsence {
            anchor,
            within_minutes,
        } => json!({
            "kind":"anchor_absence",
            "anchor":anchor,
            "within_minutes":within_minutes,
        }),
        PolicyPredicate::ActiveTime {
            edge,
            comparison,
            time,
        } => json!({
            "kind":"active_time",
            "edge":edge,
            "comparison":comparison,
            "time":time,
        }),
        PolicyPredicate::ContinuousLimit {
            start,
            end,
            max_duration_ms,
            max_gap_ms,
        } => json!({
            "kind":"continuous_limit",
            "start":start,
            "end":end,
            "max_duration_minutes":unsigned_minutes(*max_duration_ms),
            "max_gap_minutes":max_gap_ms.map(unsigned_minutes),
        }),
    });
    json!({
        "entry_kind":e.entry_kind,
        "state":e.state,
        "id":c.id,
        "target":c.target,
        "reason":c.reason,
        "label":c.label,
        "priority":c.priority,
        "category":c.category,
        "match":c.r#match,
        "when":conditions,
        "predicate":predicate,
        "detector":c.detector,
        "languages":c.languages,
        "verified":c.verified,
        "label_key":c.label_key,
        "app":c.app.as_ref().map(|app|match app { RuleApp::Action(action)=>json!(action), RuleApp::Conditions(conditions)=>json!(conditions.iter().map(rule_condition).collect::<Vec<_>>()), }),
        "pattern":c.pattern,
        "window_title":c.window_title,
        "web":c.web,
        "caps":c.caps.as_ref().map(|caps|json!({"continuous_minutes":caps.continuous_ms.map(|v|unsigned_minutes(v.get())), "cumulative_minutes":caps.cumulative_ms.map(|v|unsigned_minutes(v.get()))})),
        "provenance":e.provenance.iter().map(|p|json!({"key":p.key, "version":p.version, "id":p.id})).collect::<Vec<_>>(),
    })
}
