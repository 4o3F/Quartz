use quartz_schema::{
    selfreg::{
        FocusActivity, FocusDefinitionView, FocusObjectState, FocusPhase, FocusTaskSpecView,
        FocusTaskState, PolicyEvaluationModeView, PolicyReviewResponse, PolicyState,
        PolicySuggestion, ProtocolObjectId, SelfregHistoryResponse, SelfregRuleReferenceView,
    },
    settings::McpPrivacy,
};
use serde_json::{Value, json};

use super::{detailed, projection::Projection, unsigned_minutes};

pub(super) fn focus_id(s: &FocusObjectState) -> &ProtocolObjectId {
    match &s.definition {
        FocusDefinitionView::Chain { definition } => &definition.id,
        FocusDefinitionView::Reservation { definition } => &definition.id,
    }
}
fn focus_task(task: &FocusTaskState, privacy: McpPrivacy) -> Value {
    let mut row = json!({
        "started_at":task.started_at,
        "deadline":task.deadline,
        "duration_minutes":match &task.task {FocusTaskSpecView::Fixed {duration_ms}=>Some(unsigned_minutes(duration_ms.get())),FocusTaskSpecView::Open=>None},
    });
    if detailed(privacy) {
        row["goal"] = json!(task.goal);
        row["unit_type"] = json!(task.unit_type);
    }
    row
}
pub(super) fn focus(s: &FocusObjectState, privacy: McpPrivacy) -> Value {
    let phase = match &s.phase {
        FocusPhase::Ready => json!({"kind":"ready"}),
        FocusPhase::Running { task } => json!({
            "kind":"running",
            "task":focus_task(task,privacy),
        }),
        FocusPhase::Waiting { reservation } => {
            json!({
                "kind":"waiting",
                "stage":reservation.stage,
                "deadline":reservation.deadline,
                "count":reservation.count,
            })
        }
        FocusPhase::AwaitingJudgment { active } => match active {
            FocusActivity::Task { task } => {
                json!({
                    "kind":"awaiting_judgment",
                    "task":focus_task(task,privacy),
                })
            }
            FocusActivity::Reservation { reservation } => {
                json!({
                    "kind":"awaiting_judgment",
                    "stage":reservation.stage,
                    "deadline":reservation.deadline,
                })
            }
        },
    };
    let mut row = json!({
        "object_id":focus_id(s),
        "generation":s.generation,
        "node_number":s.node_number,
        "archived":s.archived,
        "phase":phase,
        "pending_count":s.pending.len(),
        "precedent_count":s.precedents.len(),
        "history_complete":s.history_complete,
        "requires_confirmation":s.requires_confirmation,
    });
    match &s.definition {
        FocusDefinitionView::Chain { definition: d } => {
            row["kind"] = json!("chain");
            row["duration_minutes"] = json!(match &d.task {
                FocusTaskSpecView::Fixed { duration_ms } =>
                    Some(unsigned_minutes(duration_ms.get())),
                FocusTaskSpecView::Open => None,
            });
            row["grace_minutes"] = json!(unsigned_minutes(d.monitor.grace_ms.get()));
            if detailed(privacy) {
                row["name"] = json!(d.name);
                row["marker"] = json!(d.marker);
                row["default_unit_type"] = json!(d.default_unit_type);
            }
        }
        FocusDefinitionView::Reservation { definition: d } => {
            row["kind"] = json!("reservation");
            row["target_chain"] = json!(d.target_chain);
            row["stage_count"] = json!(d.stages.len());
            row["per_count_minutes"] = json!(d.per_count_ms.map(|v| unsigned_minutes(v.get())));
        }
    }
    row
}
pub(super) fn policy(s: &PolicyState, privacy: McpPrivacy) -> Value {
    let mut row = json!({
        "object_id":s.definition.id,
        "kind":s.definition.kind,
        "parent":s.parent,
        "lit":s.lit,
        "archived":s.archived,
        "internalized_days":s.internalized_days,
        "strength":s.strength,
        "latest_satisfied":s.latest_satisfied,
        "failed":s.failed,
        "generation":s.generation,
        "member_of":s.member_of,
        "frozen_range_count":s.frozen_ranges.len(),
    });
    if let Some(group) = &s.group {
        row["group"] = json!({
            "tolerance":group.tolerance,
            "member_count":group.members.len(),
        });
    }
    if detailed(privacy) {
        row["name"] = json!(s.definition.name);
        row["description"] = json!(s.definition.description);
        row["strengthenable"] = json!(s.definition.strengthenable);
        row["evaluation"] = match &s.definition.evaluation {
            PolicyEvaluationModeView::Manual => json!({"kind":"manual"}),
            PolicyEvaluationModeView::Automatic { check } => {
                json!({
                    "kind":"automatic",
                    "check":rule_reference(check),
                })
            }
            PolicyEvaluationModeView::AutomaticSuggestion { check } => {
                json!({
                    "kind":"automatic_suggestion",
                    "check":rule_reference(check),
                })
            }
        };
    }
    row
}
fn rule_reference(r: &SelfregRuleReferenceView) -> Value {
    json!({
        "full_name":r.full_name,
        "version":r.version,
    })
}
fn unknown_reason(value: &str) -> &'static str {
    match value {
        "missing_facts" => "missing_facts",
        "incomplete_history" => "incomplete_history",
        "missing_rule" => "missing_rule",
        "missing_anchor" => "missing_anchor",
        "coverage_gap" => "coverage_gap",
        "capture_stopped" => "capture_stopped",
        "hidden_fields" => "hidden_fields",
        "outside_logical_day" => "outside_logical_day",
        "no_activity" => "no_activity",
        _ => "unknown",
    }
}
pub(super) fn suggestion(s: &PolicySuggestion, privacy: McpPrivacy) -> Value {
    let mut row = json!({
        "object_id":s.policy,
        "configuration_version":s.configuration_version,
        "date":s.logical_day.date,
        "result":s.result,
        "evidence_minutes":unsigned_minutes(s.evidence.duration_ms),
        "active_time_utc_ms":s.evidence.active_time,
        "unknown_reasons":s.unknown.iter().map(|r|unknown_reason(r)).collect::<Vec<_>>(),
    });
    if detailed(privacy) {
        row["check"] = json!(s.check.as_ref().map(rule_reference));
    }
    row
}
pub(super) fn review(r: PolicyReviewResponse, privacy: McpPrivacy) -> Projection {
    let mut p = Projection::new(json!({
        "date":r.logical_day.date,
        "history_complete":r.history_complete,
        "policy_count":r.policies.len(),
    }));
    for e in r.policies {
        p.row(json!({
            "policy":policy(&e.policy,privacy),
            "result":e.result,
            "strength_reset":e.strength_reset,
            "suggestions":e.suggestions.iter().map(|s|suggestion(s,privacy)).collect::<Vec<_>>(),
        }));
    }
    p
}
pub(super) fn history(r: SelfregHistoryResponse, privacy: McpPrivacy) -> Projection {
    let mut p = Projection::new(json!({
        "history_complete":r.history_complete,
        "event_count":r.events.len(),
    }));
    p.paginated = true;
    p.next = r.next.map(|n| json!(n));
    for e in r.events {
        let mut row = json!({
            "event_id":e.id,
            "object_id":e.object,
            "kind":e.payload.kind(),
            "at":e.at,
            "date":e.logical_day.date,
            "result":e.payload.policy_result(),
        });
        if detailed(privacy) {
            for field in ["explanation", "reason", "text", "goal"] {
                if let Some(text) = e
                    .payload
                    .data
                    .pointer(&format!("/event/{field}"))
                    .and_then(Value::as_str)
                {
                    row[field] = json!(text);
                }
            }
        }
        p.page_row(row, json!(e.id));
    }
    p
}
