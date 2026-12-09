use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use quartz_schema::{
    categories::CategoriesListResponse,
    query::{
        Activity, ApplicationId, ApplicationRef, CategoryEntity, CategoryRef, DocumentRef,
        QueryDayResponse, QueryEntityDetailResponse, QueryRangeResponse, QueryTimelineResponse,
        QueryUnclassifiedResponse, RangeDimension, RangeEntity, ReferenceRange, WorkEntity,
    },
    rules::{
        PolicyPredicate, RuleApp, RuleCondition, RuleSetEntry, RuleSetsGetResponse,
        RuleSetsTreeResponse, RulesTextExportResponse, RulesTextValidateResponse,
    },
    selfreg::{
        FocusActivity, FocusChainsResponse, FocusDefinitionView, FocusGetResponse,
        FocusObjectState, FocusPhase, FocusTaskSpecView, FocusTaskState, PolicyEvaluateResponse,
        PolicyEvaluationModeView, PolicyLibraryResponse, PolicyReviewResponse, PolicyState,
        PolicySuggestion, PolicyTreeResponse, ProtocolObjectId, SelfregHistoryResponse,
        SelfregPageResponse, SelfregRuleReferenceView,
    },
    settings::McpPrivacy,
    status::CoreStatusResponse,
};
use rmcp::{ErrorData, model::CallToolResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::tools::{ToolCall, invalid};

const HANDLE_CAPACITY: usize = 128;
const HANDLE_PLACEHOLDER: &str = "doc-18446744073709551615";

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
    Selfreg,
    FocusList,
    Focus,
    History,
    Policies,
    PolicyTree,
    Review,
    Evaluate,
}

#[derive(Debug)]
struct DocumentHandle {
    id: String,
    reference: DocumentRef,
    range: ReferenceRange,
    created: Instant,
}
#[derive(Debug, Default)]
pub(crate) struct Handles {
    documents: VecDeque<DocumentHandle>,
    next: u64,
}
impl Handles {
    pub fn clear(&mut self) {
        self.documents.clear();
    }
    fn expire(&mut self) {
        self.documents
            .retain(|h| h.created.elapsed() < Duration::from_secs(600));
    }
    fn insert(&mut self, reference: &DocumentRef, range: Option<ReferenceRange>) -> Option<String> {
        let range = range?;
        self.expire();
        if let Some(index) = self
            .documents
            .iter()
            .position(|h| h.reference == *reference && h.range == range)
        {
            let mut handle = self.documents.remove(index)?;
            handle.created = Instant::now();
            let id = handle.id.clone();
            self.documents.push_back(handle);
            return Some(id);
        }
        if self.documents.len() == HANDLE_CAPACITY {
            self.documents.pop_front();
        }
        self.next = self.next.checked_add(1)?;
        let id = format!("doc-{}", self.next);
        self.documents.push_back(DocumentHandle {
            id: id.clone(),
            reference: reference.clone(),
            range,
            created: Instant::now(),
        });
        Some(id)
    }
    pub fn resolve(&mut self, id: &str) -> Result<(DocumentRef, ReferenceRange), ErrorData> {
        self.expire();
        self.documents
            .iter()
            .find(|h| h.id == id)
            .map(|h| (h.reference.clone(), h.range))
            .ok_or_else(|| invalid("文档句柄已失效，请重新查询文档榜单"))
    }
}

#[derive(Debug, Serialize)]
struct ResultBody<'a> {
    privacy: McpPrivacy,
    truncated: bool,
    returned_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_after: Option<&'a Value>,
    summary: &'a Value,
    items: Vec<&'a Value>,
}
#[derive(Debug)]
struct Row {
    value: Value,
    cursor: Option<Value>,
    document: Option<PendingDocument>,
}
#[derive(Debug)]
struct PendingDocument {
    reference: DocumentRef,
    range: ReferenceRange,
    nested: bool,
}
#[derive(Debug)]
pub(crate) struct Projection {
    summary: Value,
    rows: Vec<Row>,
    truncated: bool,
    next: Option<Value>,
    after: Option<Value>,
    paginated: bool,
    indivisible: bool,
}
impl Projection {
    fn new(summary: Value) -> Self {
        Self {
            summary,
            rows: vec![],
            truncated: false,
            next: None,
            after: None,
            paginated: false,
            indivisible: false,
        }
    }
    fn row(&mut self, value: Value) {
        self.rows.push(Row {
            value,
            cursor: None,
            document: None,
        });
    }
    fn document_row(
        &mut self,
        mut value: Value,
        reference: &DocumentRef,
        range: Option<ReferenceRange>,
        nested: bool,
    ) {
        let document = range.map(|range| {
            if nested {
                value["entity"]["document_id"] = json!(HANDLE_PLACEHOLDER);
            } else {
                value["document_id"] = json!(HANDLE_PLACEHOLDER);
            }
            PendingDocument {
                reference: reference.clone(),
                range,
                nested,
            }
        });
        self.rows.push(Row {
            value,
            cursor: None,
            document,
        });
    }
    fn work_row(&mut self, value: Value, entity: &WorkEntity, range: Option<ReferenceRange>) {
        if let WorkEntity::Document { document_ref, .. } = entity {
            self.document_row(value, document_ref, range, true);
        } else {
            self.row(value);
        }
    }
    fn page_row(&mut self, value: Value, cursor: Value) {
        self.rows.push(Row {
            value,
            cursor: Some(cursor),
            document: None,
        });
    }
    fn cap(&mut self, limit: usize) {
        if self.rows.len() > limit {
            self.rows.truncate(limit);
            self.truncated = true;
            if self.paginated {
                self.next = self
                    .rows
                    .last()
                    .and_then(|r| r.cursor.clone())
                    .or_else(|| self.after.clone());
            }
        }
    }
    pub fn finish(
        mut self,
        privacy: McpPrivacy,
        budget: usize,
        handles: &mut Handles,
    ) -> Result<CallToolResult, ErrorData> {
        let mut documents = 0;
        let limit = self
            .rows
            .iter()
            .position(|row| {
                documents += usize::from(row.document.is_some());
                documents > HANDLE_CAPACITY
            })
            .unwrap_or(self.rows.len());
        self.cap(limit);
        // Metadata below is encoded with a `null` summary placeholder; swap its size for the
        // real summary's. The placeholder is part of that encoding, so the subtraction cannot
        // underflow even when the summary is shorter than `null` (for example `{}`).
        let summary_bytes = wire_value_size(&self.summary)?;
        let placeholder_bytes = wire_value_size(&Value::Null)?;
        let mut items_bytes = 0;
        let mut retained = None;
        for count in 0..=self.rows.len() {
            if count > 0 {
                items_bytes += wire_value_size(&self.rows[count - 1].value)?;
                if count > 1 {
                    items_bytes += 2;
                }
            }
            if (self.indivisible && count < self.rows.len())
                || (self.paginated && count == 0 && !self.rows.is_empty())
            {
                continue;
            }
            let next = if self.paginated && count < self.rows.len() {
                self.rows[..count]
                    .last()
                    .and_then(|row| row.cursor.as_ref())
                    .or(self.after.as_ref())
            } else {
                self.next.as_ref()
            };
            let metadata = CallToolResult::structured(json!(ResultBody {
                privacy,
                truncated: self.truncated || count < self.rows.len(),
                returned_count: count,
                next_after: next,
                summary: &Value::Null,
                items: vec![],
            }));
            let size = serde_json::to_vec(&metadata)
                .map_err(|_| invalid("结果编码失败"))?
                .len()
                - placeholder_bytes
                + summary_bytes
                + items_bytes;
            if size <= budget {
                retained = Some(count);
            }
        }
        let retained = retained.ok_or_else(|| {
            if self.paginated && !self.rows.is_empty() {
                invalid("一条分页记录已超过 byte_budget，请提高预算")
            } else {
                invalid("完整结果超过 byte_budget，请提高预算或缩小查询范围")
            }
        })?;
        self.cap(retained);
        for row in &mut self.rows {
            if let Some(document) = &row.document {
                let id = handles
                    .insert(&document.reference, Some(document.range))
                    .ok_or_else(|| invalid("文档句柄签发失败"))?;
                if document.nested {
                    row.value["entity"]["document_id"] = json!(id);
                } else {
                    row.value["document_id"] = json!(id);
                }
            }
        }
        let body = ResultBody {
            privacy,
            truncated: self.truncated,
            returned_count: self.rows.len(),
            next_after: self.next.as_ref(),
            summary: &self.summary,
            items: self.rows.iter().map(|r| &r.value).collect(),
        };
        let result = CallToolResult::structured(json!(body));
        if serde_json::to_vec(&result)
            .map_err(|_| invalid("结果编码失败"))?
            .len()
            > budget
        {
            return Err(invalid(
                "完整结果超过 byte_budget，请提高预算或缩小查询范围",
            ));
        }
        Ok(result)
    }
}

fn wire_value_size(value: &Value) -> Result<usize, ErrorData> {
    let encoded = serde_json::to_string(value).map_err(|_| invalid("结果编码失败"))?;
    Ok(encoded.len() * 2
        + encoded
            .bytes()
            .filter(|&byte| matches!(byte, b'"' | b'\\'))
            .count())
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

#[derive(Debug, Serialize)]
struct CategoryOutput {
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    uuid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    builtin_key: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tendency: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}
fn category(value: &CategoryRef, privacy: McpPrivacy) -> CategoryOutput {
    match value {
        CategoryRef::Unclassified => CategoryOutput {
            kind: "unclassified",
            uuid: None,
            builtin_key: None,
            tendency: None,
            name: None,
        },
        CategoryRef::Classified { category: c } => CategoryOutput {
            kind: "classified",
            uuid: Some(c.uuid.0.clone()),
            builtin_key: Some(json!(c.builtin_key)),
            tendency: Some(json!(c.tendency)),
            name: if detailed(privacy) {
                c.name.clone()
            } else {
                None
            },
        },
    }
}
#[derive(Debug, Serialize)]
struct AppOutput<'a> {
    id: ApplicationId,
    exe_name: &'a Option<String>,
    display_name: &'a str,
}
fn app(value: &ApplicationRef) -> AppOutput<'_> {
    AppOutput {
        id: value.id,
        exe_name: &value.exe_name,
        display_name: &value.display_name,
    }
}
fn work(value: &WorkEntity, privacy: McpPrivacy) -> Option<Value> {
    match value {
        WorkEntity::App {
            id,
            exe_name,
            display_name,
        } => Some(json!({
            "kind":"app",
            "id":id,
            "exe_name":exe_name,
            "display_name":display_name,
        })),
        WorkEntity::Document {
            app,
            document,
            project,
            profile,
            ..
        } if detailed(privacy) => Some(json!({
            "kind":"document",
            "app_id":app,
            "document":document,
            "project":project,
            "profile":profile,
        })),
        WorkEntity::Website { domain } if detailed(privacy) => Some(json!({
            "kind":"website",
            "domain":domain,
        })),
        _ => None,
    }
}
fn detail_reference_range(
    reference: Option<ReferenceRange>,
    call: &ToolCall,
    time_zone: &str,
    offset_minutes: i64,
) -> Option<ReferenceRange> {
    let reference = reference?;
    let end_date = crate::tools::date(call.body["end_date"].as_str()?).ok()?;
    let start_date = end_date.checked_add(jiff::Span::new().days(-7)).ok()?;
    let zone = jiff::tz::TimeZone::get(time_zone).ok()?;
    let boundary = |date: quartz_schema::topic::LocalDate| {
        Some(
            date.at(0, 0, 0, 0)
                .checked_add(jiff::Span::new().minutes(offset_minutes))
                .ok()?
                .to_zoned_datetime(zone.clone())
                .ok()?
                .timestamp()
                .as_millisecond(),
        )
    };
    (reference.start_utc_ms <= boundary(start_date)? && reference.end_utc_ms >= boundary(end_date)?)
        .then_some(reference)
}

fn diagnostic_path(path: &str) -> String {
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

fn activity(value: &Activity) -> Value {
    match value {
        Activity::Active => json!({"kind":"active"}),
        Activity::ActiveOverride { .. } => json!({"kind":"active_override"}),
        Activity::OfflineActivity { .. } => json!({"kind":"offline_activity"}),
        Activity::Idle => json!({"kind":"idle"}),
        Activity::NoForeground => json!({"kind":"no_foreground"}),
        Activity::Excluded => json!({"kind":"excluded"}),
        Activity::Stopped { reasons } => json!({
            "kind":"stopped",
            "reasons":reasons,
        }),
        Activity::Gap { reason } => json!({
            "kind":"gap",
            "reason":reason,
        }),
    }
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
                "total_unclassified_minutes":minutes(r.items.iter().map(|x| x.active_ms).sum()),
            }));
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

fn day(r: QueryDayResponse, call: &ToolCall, privacy: McpPrivacy) -> Projection {
    let m = r.metrics;
    let mut p = Projection::new(json!({
        "active_minutes":minutes(m.active_ms),
        "focus_ratio":m.focus_ratio,
        "distract_ratio":m.distract_ratio,
        "unclassified_minutes":minutes(m.unclassified_ms),
        "longest_focus_minutes":minutes(m.longest_focus_ms),
        "switches_per_hour":m.switches_per_hour,
        "application_count":r.applications.len(),
    }));
    p.truncated = r.truncated || r.applications.len() > call.top_n;
    let mut apps = r.applications;
    apps.sort_by_key(|a| std::cmp::Reverse(a.active_ms));
    for a in apps.into_iter().take(call.top_n) {
        p.row(json!({
            "kind":"app",
            "app":app(&a.app),
            "active_minutes":minutes(a.active_ms),
        }));
    }
    let mut totals = std::collections::BTreeMap::<String, (CategoryOutput, i64)>::new();
    for hour in &r.hours {
        for c in &hour.categories {
            let c_out = category(&c.category, privacy);
            let key = c_out.uuid.clone().unwrap_or_default();
            let row = totals.entry(key).or_insert((c_out, 0));
            row.1 += c.duration_ms;
        }
        if call.include_hours {
            p.row(json!({
                "kind":"hour",
                "start_utc_ms":hour.start_utc_ms,
                "end_utc_ms":hour.end_utc_ms,
                "local_start":hour.local_start,
                "categories":hour.categories.iter().map(|c| json!({"category":category(&c.category,privacy), "duration_minutes":minutes(c.duration_ms)})).collect::<Vec<_>>(),
            }));
        }
    }
    let mut categories: Vec<_> = totals.into_values().collect();
    categories.sort_by_key(|c| std::cmp::Reverse(c.1));
    p.truncated |= categories.len() > call.top_n;
    for (c, ms) in categories.into_iter().take(call.top_n) {
        p.row(json!({
            "kind":"category",
            "category":c,
            "duration_minutes":minutes(ms),
        }));
    }
    if detailed(privacy) {
        p.truncated |= r.documents.len() > call.top_n || r.websites.len() > call.top_n;
        let mut documents = r.documents;
        documents.sort_by_key(|d| std::cmp::Reverse(d.active_ms));
        for d in documents.into_iter().take(call.top_n) {
            p.document_row(
                json!({
                    "kind":"document",
                    "app_id":d.app,
                    "document":d.document,
                    "project":d.project,
                    "profile":d.profile,
                    "active_minutes":minutes(d.active_ms),
                }),
                &d.document_ref,
                r.reference_range,
                false,
            );
        }
        let mut websites = r.websites;
        websites.sort_by_key(|w| std::cmp::Reverse(w.active_ms));
        for w in websites.into_iter().take(call.top_n) {
            p.row(json!({
                "kind":"website",
                "domain":w.domain,
                "active_minutes":minutes(w.active_ms),
            }));
        }
    }
    p
}
fn range(r: QueryRangeResponse, call: &ToolCall, privacy: McpPrivacy) -> Projection {
    let document_range = detail_reference_range(
        r.reference_range,
        call,
        &r.time_zone,
        r.day_start_offset_min,
    );
    let totals: Vec<_> = r
        .buckets
        .iter()
        .map(|b| {
            json!({
                "start_date":b.start_date,
                "end_date":b.end_date,
                "active_minutes":minutes(b.active_ms),
            })
        })
        .collect();
    let mut p = Projection::new(json!({
        "time_zone":r.time_zone,
        "day_start_offset_minutes":r.day_start_offset_min,
        "total_active_minutes":minutes(r.buckets.iter().map(|b|b.active_ms).sum()),
        "buckets":totals,
    }));
    p.truncated = r.truncated;
    for b in r.buckets {
        for dimension in [
            RangeDimension::Category,
            RangeDimension::App,
            RangeDimension::Document,
        ] {
            let mut groups: Vec<_> = b
                .groups
                .iter()
                .filter(|g| g.dimension == dimension)
                .collect();
            groups.sort_by_key(|g| std::cmp::Reverse(g.active_ms));
            if dimension == RangeDimension::Document && !detailed(privacy) {
                continue;
            }
            p.truncated |= groups.len() > call.top_n;
            for g in groups.into_iter().take(call.top_n) {
                let entity = match &g.entity {
                    RangeEntity::Category(CategoryEntity::Category { category: c }) => {
                        Some(json!(category(c, privacy)))
                    }
                    RangeEntity::Work(w) => work(w, privacy),
                };
                if let Some(entity) = entity {
                    let value = json!({
                        "start_date":b.start_date,
                        "dimension":dimension,
                        "entity":entity,
                        "active_minutes":minutes(g.active_ms),
                    });
                    match &g.entity {
                        RangeEntity::Work(w) => p.work_row(value, w, document_range),
                        RangeEntity::Category(_) => p.row(value),
                    }
                }
            }
        }
    }
    p
}
fn timeline(r: QueryTimelineResponse, privacy: McpPrivacy) -> Projection {
    let mut p = Projection::new(json!({
        "segment_count":r.segments.len(),
        "total_duration_minutes":minutes(r.segments.iter().map(|s|s.duration_ms).sum()),
    }));
    p.truncated = r.truncated;
    for s in r.segments {
        let mut row = json!({
            "start_utc_ms":s.start_utc_ms,
            "end_utc_ms":s.end_utc_ms,
            "duration_minutes":minutes(s.duration_ms),
            "activity":activity(&s.activity),
            "category":category(&s.category,privacy),
            "app":s.app.as_ref().map(app),
        });
        if detailed(privacy) {
            row["title"] = json!(s.title);
            row["domain"] = json!(s.domain);
            if let Some(e) = s.extraction {
                row["extraction"] = json!({
                    "document":e.document,
                    "project":e.project,
                    "profile":e.profile,
                    "dirty":e.dirty,
                    "normalized_title":e.normalized_title,
                    "status":e.status,
                });
            }
        }
        p.row(row);
    }
    p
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
fn rule_entry(e: &RuleSetEntry) -> Value {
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
fn focus_id(s: &FocusObjectState) -> &ProtocolObjectId {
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
fn focus(s: &FocusObjectState, privacy: McpPrivacy) -> Value {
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
fn policy(s: &PolicyState, privacy: McpPrivacy) -> Value {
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
fn suggestion(s: &PolicySuggestion, privacy: McpPrivacy) -> Value {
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
fn review(r: PolicyReviewResponse, privacy: McpPrivacy) -> Projection {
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
fn history(r: SelfregHistoryResponse, privacy: McpPrivacy) -> Projection {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools;

    fn day_fixture() -> QueryDayResponse {
        read(json!({
            "reference_range":{"start_utc_ms":-518400000, "end_utc_ms":86400000},
            "metrics":{"active_ms":123456, "focus_ratio":0.5, "distract_ratio":0.2, "unclassified_ms":60000, "longest_focus_ms":65432, "switches_per_hour":2.0},
            "applications":[{"app":{"id":1, "exe_name":"code.exe", "display_name":"Code", "aumid":null}, "active_ms":123456}],
            "documents":[{"document_ref":"SECRET_REFERENCE", "app":1, "document":"SECRET_DOCUMENT", "project":"SECRET_PROJECT", "profile":"SECRET_PROFILE", "active_ms":1000}],
            "websites":[{"domain":"SECRET_DOMAIN", "active_ms":1000}],
            "hours":[{"start_utc_ms":0, "end_utc_ms":3600000, "local_start":"00:00", "categories":[{"category":{"kind":"classified", "id":1, "uuid":"11111111-1111-4111-8111-111111111111", "builtin_key":null, "name":"SECRET_CATEGORY", "color":"neutral", "tendency":"neutral"}, "duration_ms":123456}]}],
            "versions":"v",
            "truncated":false,
        }))
        .expect("day fixture")
    }
    #[test]
    fn aggregate_output_has_no_titles_domains_or_document_refs() {
        let mut handles = Handles::default();
        let call = tools::parse(
            "day_summary",
            json!({
                "date":"2026-01-01",
                "include_hours":true,
            }),
        )
        .expect("args");
        let result = project(&call, json!(day_fixture()), McpPrivacy::Aggregate)
            .expect("projection")
            .finish(McpPrivacy::Aggregate, 24576, &mut handles)
            .expect("budget");
        let encoded = serde_json::to_string(&result).expect("json");
        for marker in [
            "SECRET_REFERENCE",
            "SECRET_DOCUMENT",
            "SECRET_PROJECT",
            "SECRET_PROFILE",
            "SECRET_DOMAIN",
            "SECRET_CATEGORY",
            "document_ref",
        ] {
            assert!(!encoded.contains(marker), "{marker}");
        }
        let call = tools::parse(
            "timeline",
            json!({
                "start_utc_ms":0,
                "end_utc_ms":1000,
            }),
        )
        .expect("timeline");
        let r: QueryTimelineResponse = read(json!({
            "segments":[{"start_utc_ms":0, "end_utc_ms":1000, "duration_ms":1000, "clock_segment_id":null, "activity":{"kind":"active"}, "category":{"kind":"unclassified"}, "category_source":{"kind":"unclassified"}, "title":"SECRET_TITLE", "domain":"SECRET_DOMAIN", "document_ref":"SECRET_REFERENCE", "extraction":{"document":"SECRET_DOCUMENT", "project":"SECRET_PROJECT", "profile":"SECRET_PROFILE"}}],
            "versions":"v",
        }))
        .expect("timeline fixture");
        let result = project(&call, json!(r), McpPrivacy::Aggregate)
            .expect("projection")
            .finish(McpPrivacy::Aggregate, 24576, &mut handles)
            .expect("budget");
        let encoded = serde_json::to_string(&result).expect("json");
        assert!(!encoded.contains("SECRET_"));
        assert!(!encoded.contains("document_ref"));
        assert!(handles.documents.is_empty());
    }
    #[test]
    fn byte_budget_includes_final_result() {
        let mut p = Projection::new(json!({"total_minutes":123.45}));
        for _ in 0..100 {
            p.row(json!({"title":"x".repeat(100)}));
        }
        let result = p
            .finish(McpPrivacy::Detailed, 4096, &mut Handles::default())
            .expect("bounded");
        assert!(serde_json::to_vec(&result).expect("json").len() <= 4096);
        let v = result.structured_content.expect("structured");
        assert_eq!(v["truncated"], true);
        assert_eq!(v["summary"]["total_minutes"], json!(123.45));
    }
    #[test]
    fn byte_budget_counts_escaped_text_and_keeps_largest_prefix() {
        let mut p = Projection::new(json!({"summary":"引号\"、反斜杠\\、换行\n"}));
        for i in 0..1000 {
            p.row(json!({"id":i,"text":"中文\"\\\n".repeat(10)}));
        }
        let original: Vec<Value> = p.rows.iter().map(|row| row.value.clone()).collect();
        let summary = p.summary.clone();
        let result = p
            .finish(McpPrivacy::Detailed, 4096, &mut Handles::default())
            .expect("budget");
        assert!(serde_json::to_vec(&result).expect("json").len() <= 4096);
        let body = result.structured_content.expect("structured");
        let count = body["items"].as_array().expect("items").len();
        assert!(count > 0 && count < original.len());
        let next = CallToolResult::structured(json!({
            "privacy":"detailed","truncated":true,"returned_count":count+1,
            "summary":summary,"items":&original[..count+1],
        }));
        assert!(serde_json::to_vec(&next).expect("json").len() > 4096);
    }

    #[test]
    fn trimming_preserves_cursor() {
        let mut p = Projection::new(json!({"total_count":100}));
        p.paginated = true;
        p.next = Some(json!(100));
        p.after = Some(json!(0));
        for id in 1..=100 {
            p.page_row(
                json!({
                    "event_id":id,
                    "text":"x".repeat(100),
                }),
                json!(id),
            );
        }
        let result = p
            .finish(McpPrivacy::Detailed, 4096, &mut Handles::default())
            .expect("bounded")
            .structured_content
            .expect("structured");
        let last = result["items"]
            .as_array()
            .expect("items")
            .last()
            .expect("last");
        assert_eq!(result["next_after"], last["event_id"]);
        assert_eq!(result["summary"]["total_count"], 100);
    }
    #[test]
    fn rule_text_never_partial() {
        let mut p = Projection::new(json!({"text":"规则".repeat(5000)}));
        p.indivisible = true;
        assert!(
            p.finish(McpPrivacy::Detailed, 4096, &mut Handles::default())
                .is_err()
        );
    }
    #[test]
    fn handles_expire_are_bounded_and_clear_on_disconnect() {
        let mut handles = Handles::default();
        let range = Some(ReferenceRange {
            start_utc_ms: 0,
            end_utc_ms: 1,
        });
        let first = handles
            .insert(&DocumentRef::from_encoded("private-0".into()), range)
            .expect("handle");
        for i in 1..=128 {
            handles.insert(&DocumentRef::from_encoded(format!("private-{i}")), range);
        }
        assert_eq!(handles.documents.len(), 128);
        assert!(handles.resolve(&first).is_err());
        let id = handles.documents.back().expect("last").id.clone();
        handles.documents.back_mut().expect("last").created =
            Instant::now() - Duration::from_secs(601);
        assert!(handles.resolve(&id).is_err());
        let id = handles.documents.front().expect("first").id.clone();
        handles.clear();
        assert!(handles.resolve(&id).is_err());
    }
    #[test]
    fn aggregate_rule_policy_and_history_projections_exclude_free_text() {
        let id = "11111111-1111-4111-8111-111111111111";
        let policy = json!({
            "definition":{"version":1, "id":id, "name":"SECRET_NAME", "description":"SECRET_DESCRIPTION", "kind":"passive", "evaluation":{"kind":"automatic", "check":{"full_name":"SECRET_CHECK", "version":1}}, "strengthenable":"SECRET_STRENGTH"},
            "configuration_version":1,
            "generation":1,
            "parent":null,
            "lit":true,
            "archived":false,
            "internalized_days":2,
        });
        let day = json!({
            "date":"2026-01-01",
            "start_utc_ms":0,
            "end_utc_ms":86400000,
        });
        let cases = [
            (
                "list_policies",
                json!({}),
                json!({
                    "policies":[policy],
                    "next":null,
                    "version":1,
                }),
            ),
            (
                "list_rule_sets",
                json!({"kind":"classification"}),
                json!({
                    "kind":"classification",
                    "effective_version":"SECRET_VERSION",
                    "nodes":[{"key":"SECRET_KEY", "name":"SECRET_NAME", "parent":null, "version":1, "enabled":true, "sibling_order":0, "source":"user", "counts":{"added":1, "overridden":0, "disabled":0}, "warnings":[]}],
                    "versions":"v",
                    "truncated":false,
                }),
            ),
            (
                "get_rule_set",
                json!({"key":"user.rules"}),
                json!({
                    "key":"SECRET_KEY",
                    "name":"SECRET_NAME",
                    "version":1,
                    "parent_version":null,
                    "entries":[{"entry_kind":"rule", "state":"effective", "provenance":[], "content":{"id":"SECRET_ID", "label":"SECRET_LABEL", "reason":"SECRET_REASON", "when":[{"field":"title.raw", "op":"contains", "value":"SECRET_CONDITION", "case_sensitive":false, "negate":false}]}}],
                    "versions":"v",
                    "truncated":false,
                }),
            ),
            (
                "selfreg_history",
                json!({"kind":"policy"}),
                json!({
                    "events":[{"payload":{"version":1, "data":{"event":{"kind":"policy_settled", "result":"unknown", "explanation":"SECRET_EXPLANATION", "reason":"SECRET_REASON", "document_ref":"SECRET_REFERENCE"}}}, "id":1, "object":id, "kind":"SECRET_EVENT_KIND", "at":1000, "logical_day":day, "configuration_version":1, "generation":1, "source":{"kind":"user"}, "evidence":{"kind":"none"}}],
                    "next":null,
                    "version":1,
                    "history_complete":true,
                }),
            ),
        ];
        for (name, args, fixture) in cases {
            let call = tools::parse(name, args).expect("args");
            let result = project(&call, fixture, McpPrivacy::Aggregate)
                .expect("schema projection")
                .finish(McpPrivacy::Aggregate, 24576, &mut Handles::default())
                .expect("budget");
            let encoded = serde_json::to_string(&result).expect("json");
            assert!(!encoded.contains("SECRET_"), "{name}");
            assert!(!encoded.contains("document_ref"), "{name}");
        }
    }

    #[test]
    fn aggregate_validation_redacts_unknown_field_names() {
        let private = "https://private.example/path";
        let call = tools::parse(
            "validate_rules",
            json!({
                "key":"user.rules",
                "text":r#"format = "quartz-rules/1"
"https://private.example/path" = true
[set]
key = "user.rules"
kind = "classification"
name = "Test"
"#,
            }),
        )
        .expect("args");
        let result = project(
            &call,
            json!({
                "valid":false,
                "diagnostics":[{"code":"key","path":private,
                    "params":{"unknown":private},"location":{"line":2,"column":1}}],
                "truncated":false,
            }),
            McpPrivacy::Aggregate,
        )
        .expect("projection")
        .finish(McpPrivacy::Aggregate, 24576, &mut Handles::default())
        .expect("budget");
        assert!(
            !serde_json::to_string(&result)
                .expect("json")
                .contains(private)
        );
        let body = result.structured_content.expect("structured");
        assert_eq!(
            body["items"][0],
            json!({"code":"key","path":"<field>","line":2,"column":1})
        );
        assert_eq!(
            diagnostic_path("rule[2].when[1].value"),
            "rule[2].when[1].value"
        );
        assert_eq!(
            diagnostic_path("rule[2].https://private.example/path"),
            "rule[2].<field>"
        );
        assert_eq!(diagnostic_path("rule[private]"), "rule<field>");
    }

    fn unclassified_documents(count: usize, name_size: usize) -> Value {
        json!({
            "time_zone":"UTC",
            "day_start_offset_min":0,
            "reference_range":{"start_utc_ms":0,"end_utc_ms":604_800_000},
            "items":(0..count).map(|i| json!({
                "entity":{"kind":"document","document_ref":format!("private-{i}"),
                    "app":1,"document":"x".repeat(name_size),"project":null,"profile":null},
                "active_ms":(count-i)*1000,"sample_ranges":[],
            })).collect::<Vec<_>>(),
            "versions":"test",
        })
    }

    #[test]
    fn top_twenty_of_two_hundred_document_handles_all_resolve() {
        let call = tools::parse(
            "unclassified",
            json!({
                "start_date":"1970-01-01","end_date":"1970-01-08","group_by":"document","top_n":20,
            }),
        )
        .expect("args");
        let mut handles = Handles::default();
        let projection = project(&call, unclassified_documents(200, 10), McpPrivacy::Detailed)
            .expect("projection");
        assert!(handles.documents.is_empty());
        let body = projection
            .finish(McpPrivacy::Detailed, 24576, &mut handles)
            .expect("budget")
            .structured_content
            .expect("structured");
        let rows = body["items"].as_array().expect("items");
        assert_eq!(rows.len(), 20);
        assert_eq!(handles.next, 20);
        for (i, row) in rows.iter().enumerate() {
            let id = row["entity"]["document_id"].as_str().expect("handle");
            assert_eq!(
                json!(handles.resolve(id).expect("resolve").0.as_str()),
                json!(format!("private-{i}"))
            );
        }
    }

    #[test]
    fn byte_budget_issues_only_retained_document_handles() {
        let call = tools::parse(
            "unclassified",
            json!({
                "start_date":"1970-01-01","end_date":"1970-01-08","group_by":"document","top_n":20,
            }),
        )
        .expect("args");
        let mut handles = Handles::default();
        let result = project(
            &call,
            unclassified_documents(200, 500),
            McpPrivacy::Detailed,
        )
        .expect("projection")
        .finish(McpPrivacy::Detailed, 4096, &mut handles)
        .expect("budget");
        assert!(serde_json::to_vec(&result).expect("encoded").len() <= 4096);
        let body = result.structured_content.expect("structured");
        let rows = body["items"].as_array().expect("items");
        assert!(!rows.is_empty() && rows.len() < 20);
        assert_eq!(handles.documents.len(), rows.len());
        for row in rows {
            assert!(
                handles
                    .resolve(row["entity"]["document_id"].as_str().expect("handle"))
                    .is_ok()
            );
        }
    }

    #[test]
    fn response_handle_capacity_preserves_reused_and_new_handles() {
        let mut handles = Handles::default();
        let range = Some(ReferenceRange {
            start_utc_ms: 0,
            end_utc_ms: 604_800_000,
        });
        let reference = DocumentRef::from_encoded("private-0".into());
        let first = handles.insert(&reference, range).expect("first");
        for i in 1..HANDLE_CAPACITY {
            handles
                .insert(&DocumentRef::from_encoded(format!("old-{i}")), range)
                .expect("old");
        }
        let mut p = Projection::new(json!({}));
        for i in 0..200 {
            p.document_row(
                json!({"kind":"document"}),
                &DocumentRef::from_encoded(format!("private-{i}")),
                range,
                false,
            );
        }
        let body = p
            .finish(McpPrivacy::Detailed, 65536, &mut handles)
            .expect("budget")
            .structured_content
            .expect("structured");
        let rows = body["items"].as_array().expect("items");
        assert_eq!(rows.len(), HANDLE_CAPACITY);
        assert_eq!(rows[0]["document_id"], json!(first));
        assert_eq!(body["truncated"], json!(true));
        for row in rows {
            assert!(
                handles
                    .resolve(row["document_id"].as_str().expect("handle"))
                    .is_ok()
            );
        }
    }

    #[test]
    fn short_unclassified_range_has_names_without_handles() {
        let call = tools::parse(
            "unclassified",
            json!({
                "start_date":"1970-01-01","end_date":"1970-01-07","group_by":"document",
            }),
        )
        .expect("args");
        let mut fixture = unclassified_documents(1, 10);
        fixture["reference_range"]["end_utc_ms"] = json!(518_400_000);
        let mut handles = Handles::default();
        let body = project(&call, fixture, McpPrivacy::Detailed)
            .expect("projection")
            .finish(McpPrivacy::Detailed, 24576, &mut handles)
            .expect("budget")
            .structured_content
            .expect("structured");
        assert_eq!(body["items"][0]["entity"]["document"], json!("xxxxxxxxxx"));
        assert!(body["items"][0]["entity"].get("document_id").is_none());
        assert!(handles.documents.is_empty());
    }

    #[test]
    fn range_summary_handles_require_seven_day_coverage() {
        for (end_date, end_ms, expected_handle) in [
            ("1970-01-07", 518_400_000, false),
            ("1970-01-08", 604_800_000, true),
        ] {
            let call = tools::parse(
                "range_summary",
                json!({
                    "start_date":"1970-01-01","end_date":end_date,"dimensions":["document"],
                }),
            )
            .expect("args");
            let fixture = json!({
                "time_zone":"UTC","day_start_offset_min":0,
                "reference_range":{"start_utc_ms":0,"end_utc_ms":end_ms},
                "buckets":[{"start_date":"1970-01-01","end_date":"1970-01-02","active_ms":1000,
                    "groups":[{"dimension":"document","active_ms":1000,
                        "entity":{"kind":"document","document_ref":"private-reference","app":1,
                            "document":"document name","project":null,"profile":null}}]}],
                "versions":"test",
            });
            let mut handles = Handles::default();
            let body = project(&call, fixture, McpPrivacy::Detailed)
                .expect("projection")
                .finish(McpPrivacy::Detailed, 24576, &mut handles)
                .expect("budget")
                .structured_content
                .expect("structured");
            let entity = &body["items"][0]["entity"];
            assert_eq!(entity["document"], json!("document name"));
            assert_eq!(entity.get("document_id").is_some(), expected_handle);
            if expected_handle {
                assert!(
                    handles
                        .resolve(entity["document_id"].as_str().expect("handle"))
                        .is_ok()
                );
            } else {
                assert!(handles.documents.is_empty());
            }
        }
    }

    #[test]
    fn document_range_uses_seven_logical_days_across_dst_and_offset() {
        for (end, start, end_at) in [
            ("2026-03-09", "2026-03-02T08:30:00Z", "2026-03-09T07:30:00Z"),
            ("2026-11-02", "2026-10-26T07:30:00Z", "2026-11-02T08:30:00Z"),
        ] {
            let call = tools::parse(
                "unclassified",
                json!({
                    "start_date":&start[..10],"end_date":end,"group_by":"document",
                }),
            )
            .expect("args");
            let reference = ReferenceRange {
                start_utc_ms: start
                    .parse::<jiff::Timestamp>()
                    .expect("start")
                    .as_millisecond(),
                end_utc_ms: end_at
                    .parse::<jiff::Timestamp>()
                    .expect("end")
                    .as_millisecond(),
            };
            assert_eq!(
                detail_reference_range(Some(reference), &call, "America/Los_Angeles", 30),
                Some(reference)
            );
            assert!(
                detail_reference_range(
                    Some(ReferenceRange {
                        start_utc_ms: reference.start_utc_ms + 1,
                        ..reference
                    }),
                    &call,
                    "America/Los_Angeles",
                    30
                )
                .is_none()
            );
        }
    }

    #[test]
    fn detailed_timeline_retains_document_name_without_handle() {
        let call = tools::parse(
            "timeline",
            json!({"start_utc_ms":0,"end_utc_ms":1000,"detail":"raw"}),
        )
        .expect("args");
        let mut handles = Handles::default();
        let body = project(&call, json!({
            "reference_range":{"start_utc_ms":0,"end_utc_ms":1000},
            "segments":[{"start_utc_ms":0,"end_utc_ms":1000,"duration_ms":1000,
                "activity":{"kind":"active"},"category":{"kind":"unclassified"},
                "category_source":{"kind":"unclassified"},"title":"title",
                "document_ref":"private-reference","extraction":{"document":"document name","project":null,"profile":null}}],
            "versions":"test",
        }), McpPrivacy::Detailed).expect("projection")
            .finish(McpPrivacy::Detailed, 24576, &mut handles).expect("budget").structured_content.expect("structured");
        assert_eq!(
            body["items"][0]["extraction"]["document"],
            json!("document name")
        );
        assert!(body["items"][0].get("document_id").is_none());
        assert!(handles.documents.is_empty());
    }

    #[test]
    fn detailed_document_output_uses_resolvable_session_handles() {
        let call = tools::parse("day_summary", json!({"date":"2026-01-01"})).expect("args");
        let mut handles = Handles::default();
        let result = project(&call, json!(day_fixture()), McpPrivacy::Detailed)
            .expect("projection")
            .finish(McpPrivacy::Detailed, 24576, &mut handles)
            .expect("budget");
        let body = result.structured_content.expect("structured");
        let doc = body["items"]
            .as_array()
            .expect("items")
            .iter()
            .find(|row| row["kind"] == "document")
            .expect("document");
        let id = doc["document_id"].as_str().expect("handle");
        assert_eq!(
            handles.resolve(id).expect("resolve").0.as_str(),
            "SECRET_REFERENCE"
        );
        assert!(!body.to_string().contains("SECRET_REFERENCE"));
        assert!(!body.to_string().contains("document_ref"));
    }
}
