use super::{
    RunQueryError,
    classification::{Classifier, QueryCategoryRef},
    input::QueryRange,
    pipeline::{Activity, DerivedSegments, Pipeline, QUERY_BATCH_ROWS},
};
use crate::store::{
    ReadOnlyStore,
    query::{ReadSnapshot, WebInterval},
    selfreg::TaskWindow,
};
use quartz_domain::rules::registry::RuleSnapshot;
use quartz_domain::{
    rules::{
        self, CompiledRules, EffectiveRule, EffectiveRules, Field, Operator, Rule, RuleBody,
        RuleKind, RuleProvenance,
    },
    text::NfcText,
};
use quartz_protocol as wire;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, atomic::AtomicBool},
};

#[cfg(test)]
mod tests;

pub(crate) struct Input {
    pub rule: Option<Rule>,
    pub rules: Arc<RuleSnapshot>,
    pub range: QueryRange,
    pub windows: Vec<TaskWindow>,
    pub ready: Arc<AtomicBool>,
    pub response: wire::FocusPreviewAllowResponse,
}
pub(crate) struct Job {
    snapshot: ReadSnapshot,
    input: Input,
    compiled: Option<CompiledRules>,
    stage: Stage,
    web: BTreeMap<i64, Vec<WebInterval>>,
    scan: QueryRange,
    applications: BTreeMap<String, wire::PrecedentEntitySummary>,
    domains: BTreeMap<String, wire::PrecedentEntitySummary>,
    tasks: BTreeSet<String>,
    usage: BTreeMap<String, (rules::PrecedentUsage, i64)>,
}
enum Stage {
    Read(Box<Pipeline>),
    Web(Box<Pipeline>),
    Sweep(Box<Pipeline>),
    Evaluate {
        derived: Box<DerivedSegments>,
        cursor: usize,
    },
    Complete,
}
fn compile(rule: &Rule) -> Result<CompiledRules, RunQueryError> {
    EffectiveRules {
        kind: RuleKind::Precedent,
        rules: vec![EffectiveRule {
            full_id: "user.preview/rule".to_owned(),
            rule: rule.clone(),
            provenance: RuleProvenance {
                defining_set: "user.preview".to_owned(),
                defining_version: 1,
                overrides: vec![],
            },
            depth: 0,
            preorder: 0,
            file_order: 0,
        }],
        suppressed: vec![],
        version_hash: rules::Content::default().content_hash(),
    }
    .compile()
    .map_err(|_| RunQueryError::InvalidRuleEntry)
}
impl Job {
    pub(crate) fn start(
        reader: &mut Option<ReadOnlyStore>,
        input: Input,
    ) -> Result<Self, RunQueryError> {
        let compiled = input.rule.as_ref().map(compile).transpose()?;
        let mut snapshot = reader
            .take()
            .ok_or(RunQueryError::ReaderUnavailable)?
            .snapshot();
        let prepared = snapshot.begin().and_then(|()| snapshot.categories());
        let categories = match prepared {
            Ok(v) => v,
            Err(e) => {
                *reader = Some(
                    snapshot
                        .finish()
                        .map_err(|source| RunQueryError::Cleanup { source })?,
                );
                return Err(e.into());
            }
        };
        let scan_start = input
            .windows
            .iter()
            .map(|w| w.start)
            .min()
            .unwrap_or(input.range.start)
            .min(input.range.start);
        let scan = QueryRange {
            start: scan_start,
            end: next_day(scan_start, input.range.end),
        };
        let stage = Stage::Read(Box::new(Pipeline::new(
            scan,
            Classifier::new(input.rules.clone(), categories),
        )));
        Ok(Self {
            snapshot,
            input,
            compiled,
            stage,
            web: BTreeMap::new(),
            scan,
            applications: Default::default(),
            domains: Default::default(),
            tasks: Default::default(),
            usage: Default::default(),
        })
    }
    pub(crate) fn ready(&self) -> Arc<AtomicBool> {
        self.input.ready.clone()
    }
    pub(crate) fn advance(
        &mut self,
    ) -> Result<Option<wire::FocusPreviewAllowResponse>, RunQueryError> {
        if self.compiled.is_none() || self.input.windows.is_empty() {
            if self.compiled.is_some() {
                self.input.response.missing_facts = 1;
            }
            return self.checked_response().map(Some);
        }
        match std::mem::replace(&mut self.stage, Stage::Complete) {
            Stage::Read(mut pipeline) => match self.snapshot.read_batch(self.scan)? {
                Some(rows) => {
                    for row in pipeline.classify_rows(rows) {
                        pipeline.ingest_classified(row)?;
                    }
                    self.stage = Stage::Read(pipeline);
                }
                None => {
                    pipeline.finish_input();
                    self.stage = Stage::Web(pipeline);
                }
            },
            Stage::Web(pipeline) => match self.snapshot.read_web_batch(self.scan)? {
                Some(rows) => {
                    for row in rows {
                        self.web.entry(row.interval_id.0).or_default().push(row);
                    }
                    self.stage = Stage::Web(pipeline);
                }
                None => {
                    self.stage = Stage::Sweep(pipeline);
                }
            },
            Stage::Sweep(mut pipeline) => {
                if pipeline.advance() {
                    self.stage = Stage::Evaluate {
                        derived: Box::new(pipeline.into_segments()),
                        cursor: 0,
                    };
                } else {
                    self.stage = Stage::Sweep(pipeline);
                }
            }
            Stage::Evaluate { derived, cursor } => {
                let end = (cursor + QUERY_BATCH_ROWS).min(derived.segments.len());
                for segment in &derived.segments[cursor..end] {
                    self.evaluate(segment, &derived.facts)?;
                }
                if end < derived.segments.len() {
                    self.stage = Stage::Evaluate {
                        derived,
                        cursor: end,
                    };
                } else if self.scan.end < self.input.range.end {
                    self.scan = QueryRange {
                        start: self.scan.end,
                        end: next_day(self.scan.end, self.input.range.end),
                    };
                    self.snapshot.restart_scan();
                    self.web.clear();
                    self.stage = Stage::Read(Box::new(Pipeline::new(
                        self.scan,
                        derived.facts.into_classifier(),
                    )));
                } else {
                    self.finish_result();
                    return self.checked_response().map(Some);
                }
            }
            Stage::Complete => return Err(RunQueryError::AdvanceQueryError),
        }
        Ok(None)
    }
    fn evaluate(
        &mut self,
        segment: &super::pipeline::DerivedSegment,
        facts: &super::pipeline::SegmentFacts,
    ) -> Result<(), RunQueryError> {
        let compiled = self
            .compiled
            .as_ref()
            .ok_or(RunQueryError::InvalidRuleEntry)?;
        let RuleBody::Precedent { mode, when, caps } = &self
            .input
            .rule
            .as_ref()
            .ok_or(RunQueryError::InvalidRuleEntry)?
            .body
        else {
            return Err(RunQueryError::InvalidRuleEntry);
        };
        let mut base = facts.preview_fields(segment, compiled);
        let category = facts.category(segment);
        let name = match &category {
            wire::CategoryRef::Classified { category } => category.uuid.0.as_str(),
            _ => "unclassified",
        };
        base.text.insert(Field::Category, NfcText::new(name));
        base.text.insert(
            Field::Tendency,
            NfcText::new(match category.tendency() {
                wire::CategoryTendency::Focus => "focus",
                wire::CategoryTendency::Neutral => "neutral",
                wire::CategoryTendency::Distraction => "distraction",
            }),
        );
        base.text.insert(
            Field::Activity,
            NfcText::new(if segment.activity.is_active() {
                "active"
            } else {
                "idle"
            }),
        );
        let apps = facts.app(segment).map(|a| {
            a.exe_name
                .clone()
                .or_else(|| a.aumid.clone())
                .unwrap_or_else(|| a.id.0.to_string())
        });
        let rows: Vec<_> = segment
            .interval_id
            .and_then(|id| self.web.get(&id.0))
            .into_iter()
            .flatten()
            .filter(|row| {
                row.start_utc_ms < segment.span.end_utc_ms
                    && row.end_utc_ms > segment.span.start_utc_ms
            })
            .collect();
        for window in &self.input.windows {
            let start = window.start.max(segment.span.start_utc_ms);
            let end = window.end.min(segment.span.end_utc_ms);
            if start >= end {
                continue;
            }
            if matches!(
                segment.activity,
                Activity::Gap { .. }
                    | Activity::CoreOffline
                    | Activity::Stopped { .. }
                    | Activity::Excluded
            ) || segment.interval_id.is_none()
            {
                self.input.response.missing_facts += 1;
                continue;
            }
            let mut boundaries = BTreeSet::from([start, end]);
            if start < self.input.range.start && self.input.range.start < end {
                boundaries.insert(self.input.range.start);
            }
            for row in &rows {
                let a = row.start_utc_ms.max(start);
                let b = row.end_utc_ms.min(end);
                if a < b {
                    boundaries.insert(a);
                    boundaries.insert(b);
                }
            }
            let boundaries: Vec<_> = boundaries.into_iter().collect();
            for pair in boundaries.windows(2) {
                let range = QueryRange {
                    start: pair[0],
                    end: pair[1],
                };
                let mut fields = base.clone();
                let domain = rows
                    .iter()
                    .find(|row| row.start_utc_ms <= range.start && row.end_utc_ms >= range.end)
                    .map(|row| row.domain.as_str());
                fields.domain = domain
                    .map(quartz_domain::domain_name::DomainName::parse)
                    .transpose()
                    .map_err(|_| RunQueryError::InvalidRuleEntry)?;
                let evaluation = compiled.evaluate(&fields);
                let Some(outcome) = evaluation.rules.first() else {
                    return Err(RunQueryError::InvalidRuleEntry);
                };
                let selected = match mode {
                    rules::MatchMode::All => {
                        outcome.conditions.iter().all(|c| c.present && c.matched)
                    }
                    rules::MatchMode::Any => {
                        outcome.conditions.iter().any(|c| c.present && c.matched)
                    }
                };
                if !selected {
                    if outcome.conditions.iter().any(|c| !c.present) {
                        self.input.response.missing_facts += 1;
                    }
                    continue;
                }
                let duration_ms: u64 = segment
                    .duration_within(range)
                    .try_into()
                    .map_err(|_| RunQueryError::InvalidRange)?;
                let (usage, last_end) = self.usage.entry(window.task.clone()).or_default();
                if *last_end != range.start {
                    usage.interrupt();
                }
                let allowed_ms = usage.consume(caps.unwrap_or_default(), duration_ms);
                *last_end = range.end;
                if range.end <= self.input.range.start {
                    continue;
                }
                self.input.response.capped_duration_ms += duration_ms.saturating_sub(allowed_ms);
                if allowed_ms == 0 {
                    continue;
                }
                let duration_ms = allowed_ms;
                self.input.response.matched_duration_ms += duration_ms;
                self.input.response.matched_segments += 1;
                self.tasks.insert(window.task.clone());
                if let Some(app) = &apps {
                    entity(
                        &mut self.applications,
                        app,
                        duration_ms,
                        when,
                        EntityKind::Application,
                        &fields,
                    );
                }
                if let Some(domain) = domain {
                    entity(
                        &mut self.domains,
                        domain,
                        duration_ms,
                        when,
                        EntityKind::Domain,
                        &fields,
                    );
                }
                if self.input.response.samples.len() < 50 {
                    let id = segment
                        .interval_id
                        .ok_or(RunQueryError::InvalidRuleEntry)?
                        .0
                        .try_into()
                        .map_err(|_| RunQueryError::InvalidRuleEntry)?;
                    self.input.response.samples.push(wire::FocusPreviewSample {
                        duration_ms,
                        evidence: wire::SelfregEvidenceView::Facts {
                            fact_kind: wire::SelfregFactKind::Foreground,
                            first: id,
                            last: id,
                        },
                    });
                } else {
                    self.input.response.truncated = true;
                }
            }
        }
        Ok(())
    }
    fn finish_result(&mut self) -> wire::FocusPreviewAllowResponse {
        self.input.response.matched_tasks = self.tasks.len() as u64;
        self.input.response.applications = self.applications.keys().take(100).cloned().collect();
        self.input.response.domains = self.domains.keys().take(100).cloned().collect();
        self.input.response.application_summaries =
            self.applications.values().take(100).cloned().collect();
        self.input.response.domain_summaries = self.domains.values().take(100).cloned().collect();
        self.input.response.truncated |= self.applications.len() > 100 || self.domains.len() > 100;
        self.input.response.clone()
    }
    fn checked_response(&self) -> Result<wire::FocusPreviewAllowResponse, RunQueryError> {
        if serde_json::to_vec(&self.input.response)
            .map_err(|source| RunQueryError::Encode { source })?
            .len()
            > super::QUERY_MAX_RESPONSE_BYTES
        {
            return Err(RunQueryError::PageTooLarge);
        }
        Ok(self.input.response.clone())
    }
    pub(crate) fn finish(self) -> Result<ReadOnlyStore, RunQueryError> {
        self.snapshot
            .finish()
            .map_err(|source| RunQueryError::Cleanup { source })
    }
}
enum EntityKind {
    Application,
    Domain,
}
fn entity(
    map: &mut BTreeMap<String, wire::PrecedentEntitySummary>,
    name: &str,
    duration_ms: u64,
    conditions: &[rules::Condition],
    kind: EntityKind,
    fields: &rules::FieldSnapshot,
) {
    let explicit = conditions.iter().any(|c| {
        !c.negate
            && match kind {
                EntityKind::Application => {
                    matches!(
                        c.field,
                        Field::ExeName | Field::IdentityKey | Field::DisplayName
                    ) && c.op == Operator::Equals
                        && fields
                            .text
                            .get(&c.field)
                            .is_some_and(|value| c.value.eq_ignore_ascii_case(value.as_str()))
                }
                EntityKind::Domain => {
                    c.field == Field::Domain
                        && c.op == Operator::DomainSuffix
                        && (name == c.value
                            || name
                                .strip_suffix(&c.value)
                                .is_some_and(|prefix| prefix.ends_with('.')))
                }
            }
    });
    let row = map
        .entry(name.to_owned())
        .or_insert_with(|| wire::PrecedentEntitySummary {
            name: name.to_owned(),
            duration_ms: 0,
            segments: 0,
            explicitly_mentioned: explicit,
        });
    row.duration_ms += duration_ms;
    row.segments += 1;
}

fn next_day(start: i64, end: i64) -> i64 {
    start
        .div_euclid(86_400_000)
        .checked_add(1)
        .and_then(|day| day.checked_mul(86_400_000))
        .unwrap_or(end)
        .min(end)
}
