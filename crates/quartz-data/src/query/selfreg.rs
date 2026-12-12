use super::fact_sweep::FactSweepDriver;
use super::{
    RunQueryError,
    classification::{Classifier, QueryCategoryRef},
    input::QueryRange,
    pipeline::{
        Activity, DerivedSegment, DerivedSegments, Pipeline, QUERY_BATCH_ROWS, SegmentFacts,
    },
    web::{WebPurpose, needs_web_rows},
};
use crate::store::{ReadOnlyStore, query::ReadSnapshot};
use jiff::{
    civil::{Date, Time},
    tz::TimeZone,
};
use quartz_domain::rules::{
    self, CompiledRules, EffectiveRule, EffectiveRules, Field, MatchMode, RuleBody, RuleKind,
    RuleProvenance, RuleTarget,
    registry::{ActiveEdge, PolicyPredicate, RuleSnapshot, TimeComparison},
};
use quartz_domain::selfreg::{
    common::LogicalDay,
    rsip::{PolicyCheckRef, SettlementResult},
    signal::{ObjectId, UtcMillis},
};
use quartz_domain::text::NfcText;
use serde::Serialize;
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
};

#[derive(Debug, Clone)]
pub struct PolicyCheck {
    pub policy: ObjectId,
    pub configuration_version: u64,
    pub check: PolicyCheckRef,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownReason {
    CoverageGap,
    CaptureStopped,
    MissingFacts,
    HiddenFields,
    MissingAnchor,
    OutsideLogicalDay,
    MissingRule,
    NoActivity,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Evidence {
    pub first_fact: Option<i64>,
    pub last_fact: Option<i64>,
    pub duration_ms: u64,
    pub active_time: Option<UtcMillis>,
}
impl Evidence {
    fn push(&mut self, segment: &DerivedSegment, range: QueryRange) -> Result<(), RunQueryError> {
        let duration = u64::try_from(segment.duration_within(range))
            .map_err(|_| RunQueryError::InvalidRange)?;
        self.duration_ms = self
            .duration_ms
            .checked_add(duration)
            .ok_or(RunQueryError::InvalidRange)?;
        if let Some(id) = segment.interval_id {
            let id = id.get();
            self.first_fact = Some(self.first_fact.map_or(id, |first| first.min(id)));
            self.last_fact = Some(self.last_fact.map_or(id, |last| last.max(id)));
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    pub policy: ObjectId,
    pub configuration_version: u64,
    pub check: PolicyCheckRef,
    pub day: LogicalDay,
    pub result: SettlementResult,
    pub evidence: Evidence,
    pub unknown: Vec<UnknownReason>,
}

struct Day {
    logical: LogicalDay,
    range: QueryRange,
    date: Date,
    start_time: Time,
    zone: TimeZone,
}
impl Day {
    fn new(logical: LogicalDay, zone: TimeZone) -> Result<Self, RunQueryError> {
        let range = QueryRange {
            start: logical.start.get(),
            end: logical.end.get(),
        };
        if range.end <= range.start
            || i128::from(range.end) - i128::from(range.start) > 2 * 86_400_000
        {
            return Err(RunQueryError::InvalidRange);
        }
        let date = logical.date;
        let start = jiff::Timestamp::from_millisecond(range.start)?.to_zoned_datetime(zone.clone());
        let end = jiff::Timestamp::from_millisecond(range.end)?.to_zoned_datetime(zone.clone());
        if start.date() != date || end.date() != date.tomorrow()? {
            return Err(RunQueryError::InvalidRange);
        }
        Ok(Self {
            logical,
            range,
            date,
            start_time: start.time(),
            zone,
        })
    }
    fn clock(value: &str) -> Result<Time, RunQueryError> {
        value
            .parse::<Time>()
            .map_err(|_| RunQueryError::InvalidRuleEntry)
    }
    fn at(&self, date: Date, time: Time) -> Result<i64, RunQueryError> {
        Ok(date
            .to_datetime(time)
            .to_zoned_datetime(self.zone.clone())?
            .timestamp()
            .as_millisecond())
    }
    fn threshold(&self, value: &str) -> Result<i64, RunQueryError> {
        let time = Self::clock(value)?;
        self.at(
            if time < self.start_time {
                self.date.tomorrow()?
            } else {
                self.date
            },
            time,
        )
    }
    fn window(&self, start: &str, end: &str) -> Result<Vec<QueryRange>, RunQueryError> {
        let start = Self::clock(start)?;
        let end = Self::clock(end)?;
        if start == end {
            return Err(RunQueryError::InvalidRuleEntry);
        }
        let mut ranges = Vec::new();
        for date in [self.date.yesterday()?, self.date, self.date.tomorrow()?] {
            let range = QueryRange {
                start: self.at(date, start)?.max(self.range.start),
                end: self
                    .at(if end < start { date.tomorrow()? } else { date }, end)?
                    .min(self.range.end),
            };
            if range.start < range.end {
                ranges.push(range);
            }
        }
        ranges.sort_by_key(|range| range.start);
        Ok(ranges)
    }
}

type Specification = (PolicyPredicate, MatchMode, CompiledRules);
type PreparedCheck = (PolicyCheck, Option<Specification>);

fn compile(
    reference: &PolicyCheckRef,
    snapshot: &RuleSnapshot,
) -> Result<Option<Specification>, RunQueryError> {
    let Ok(target) = reference.full_name.parse::<RuleTarget>() else {
        return Ok(None);
    };
    let Some(set) = snapshot.state().sets().get(target.set_key()) else {
        return Ok(None);
    };
    if set.current.enabled != rules::Enablement::Enabled
        || set.deletion != rules::registry::RuleSetDeletion::Active
    {
        return Ok(None);
    }
    let Some(version) = set.versions.get(&reference.version) else {
        return Ok(None);
    };
    let header = version.header.as_ref().unwrap_or(&set.current.set.header);
    if header.kind != RuleKind::PolicyCheck {
        return Ok(None);
    }
    let entry = snapshot
        .resolution(RuleKind::PolicyCheck)
        .and_then(|resolution| {
            resolution.effective.rules.iter().find(|entry| {
                entry.explanation_id() == format!("{}@{}", reference.full_name, reference.version)
            })
        })
        .cloned()
        .or_else(|| {
            version
                .content
                .rule
                .iter()
                .find(|rule| rule.id == target.rule_id().as_str())
                .map(|rule| EffectiveRule {
                    full_id: reference.full_name.clone(),
                    rule: rule.clone(),
                    provenance: RuleProvenance {
                        defining_set: target.set_key().to_string(),
                        defining_version: reference.version,
                        overrides: Vec::new(),
                    },
                    depth: 0,
                    preorder: 0,
                    file_order: 0,
                })
        });
    let Some(entry) = entry else {
        return Ok(None);
    };
    let RuleBody::PolicyCheck {
        predicate,
        mode,
        when,
    } = &entry.rule.body
    else {
        return Ok(None);
    };
    predicate
        .validate()
        .map_err(|_| RunQueryError::InvalidRuleEntry)?;
    let predicate = predicate.clone();
    // An omitted filter selects every active segment, including with match = "any".
    let mode = if when.is_empty() {
        MatchMode::All
    } else {
        *mode
    };
    let compiled = EffectiveRules {
        kind: RuleKind::PolicyCheck,
        rules: vec![entry],
        suppressed: Vec::new(),
        version_hash: version.content_hash(),
    }
    .compile()
    .map_err(|_| RunQueryError::InvalidRuleEntry)?;
    Ok(Some((predicate, mode, compiled)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Match {
    Yes,
    No,
    Unknown,
}
fn matches(
    rules: &CompiledRules,
    mode: MatchMode,
    segment: &DerivedSegment,
    facts: &SegmentFacts,
) -> Match {
    let mut fields = facts.preview_fields(segment, rules);
    if let quartz_schema::query::CategoryRef::Classified { category } = facts.category(segment) {
        fields
            .text
            .insert(Field::Category, NfcText::new(&category.uuid.0));
    } else {
        fields
            .text
            .insert(Field::Category, NfcText::new("unclassified"));
    }
    let tendency = match facts.category(segment).tendency() {
        quartz_schema::CategoryTendency::Focus => "focus",
        quartz_schema::CategoryTendency::Neutral => "neutral",
        quartz_schema::CategoryTendency::Distraction => "distraction",
    };
    fields.text.insert(Field::Tendency, NfcText::new(tendency));
    fields.text.insert(Field::Activity, NfcText::new("active"));
    let evaluation = rules.evaluate(&fields);
    let Some(outcome) = evaluation.rules.first() else {
        return Match::Unknown;
    };
    match mode {
        MatchMode::All
            if outcome
                .conditions
                .iter()
                .any(|condition| condition.present && !condition.matched) =>
        {
            Match::No
        }
        MatchMode::Any
            if outcome
                .conditions
                .iter()
                .any(|condition| condition.present && condition.matched) =>
        {
            Match::Yes
        }
        _ if outcome
            .conditions
            .iter()
            .any(|condition| !condition.present) =>
        {
            Match::Unknown
        }
        MatchMode::All => Match::Yes,
        MatchMode::Any => Match::No,
    }
}
fn uncertainty(segment: &DerivedSegment) -> Option<UnknownReason> {
    match &segment.activity {
        Activity::Gap { .. } => Some(UnknownReason::CoverageGap),
        Activity::Stopped { .. } | Activity::CoreOffline => Some(UnknownReason::CaptureStopped),
        Activity::Excluded => Some(UnknownReason::HiddenFields),
        Activity::NoForeground | Activity::OfflineActivity(_) if segment.interval_id.is_none() => {
            Some(UnknownReason::MissingFacts)
        }
        _ => None,
    }
}
fn overlap(segment: &DerivedSegment, range: QueryRange) -> Option<QueryRange> {
    let range = QueryRange {
        start: range.start.max(segment.span.start_utc_ms),
        end: range.end.min(segment.span.end_utc_ms),
    };
    (range.start < range.end).then_some(range)
}

#[derive(Default)]
struct ContinuousState {
    run_clock: Option<quartz_types::ClockSegmentId>,
    run_range_index: Option<usize>,
    run_end: Option<i64>,
    run_evidence: Evidence,
    longest: Evidence,
}

impl ContinuousState {
    fn push(
        &mut self,
        range_index: usize,
        segment: &DerivedSegment,
        range: QueryRange,
        max_gap_ms: Option<u64>,
    ) -> Result<(), RunQueryError> {
        let max_gap = i64::try_from(max_gap_ms.unwrap_or(0)).unwrap_or(i64::MAX);
        let continues = self.run_range_index == Some(range_index)
            && self.run_clock == segment.clock_segment_id
            && self.run_end.is_some_and(|prev_end| {
                range.start >= prev_end && range.start - prev_end <= max_gap
            });
        if !continues {
            self.run_evidence = Evidence::default();
        }
        self.run_evidence.push(segment, range)?;
        self.run_clock = segment.clock_segment_id;
        self.run_range_index = Some(range_index);
        self.run_end = Some(range.end);
        if self.run_evidence.duration_ms > self.longest.duration_ms {
            self.longest = self.run_evidence.clone();
        }
        Ok(())
    }
}

struct Accumulator {
    request: PolicyCheck,
    specification: Option<Specification>,
    ranges: Vec<QueryRange>,
    anchor: Option<i64>,
    threshold: Option<i64>,
    evidence: Evidence,
    continuous: ContinuousState,
    unknown: BTreeSet<UnknownReason>,
}
impl Accumulator {
    fn new(
        request: PolicyCheck,
        day: &Day,
        specification: Option<Specification>,
        first_active: Option<i64>,
        first_unknown: Option<(i64, UnknownReason)>,
    ) -> Result<Self, RunQueryError> {
        let mut value = Self {
            request,
            specification,
            ranges: Vec::new(),
            anchor: None,
            threshold: None,
            evidence: Evidence::default(),
            continuous: ContinuousState::default(),
            unknown: BTreeSet::new(),
        };
        match value
            .specification
            .as_ref()
            .map(|(predicate, _, _)| predicate)
        {
            None => {
                value.unknown.insert(UnknownReason::MissingRule);
            }
            Some(PolicyPredicate::DurationLimit { start, end, .. }) => {
                value.ranges = day.window(start, end)?
            }
            Some(PolicyPredicate::AnchorAbsence {
                anchor,
                within_minutes,
            }) => {
                value.anchor = if anchor == "first_active" {
                    first_active
                } else {
                    None
                };
                if let Some(at) = value.anchor {
                    if let Some((unknown, reason)) = first_unknown
                        && unknown < at
                    {
                        value.unknown.insert(reason);
                    }
                    let end = at
                        .checked_add(i64::from(*within_minutes) * 60_000)
                        .ok_or(RunQueryError::InvalidRange)?;
                    if end > day.range.end {
                        value.unknown.insert(UnknownReason::OutsideLogicalDay);
                    }
                    value.ranges.push(QueryRange {
                        start: at,
                        end: end.min(day.range.end),
                    });
                } else {
                    value.unknown.insert(UnknownReason::MissingAnchor);
                }
            }
            Some(PolicyPredicate::ActiveTime { time, .. }) => {
                value.threshold = Some(day.threshold(time)?);
                if value
                    .threshold
                    .is_some_and(|at| at < day.range.start || at > day.range.end)
                {
                    value.unknown.insert(UnknownReason::OutsideLogicalDay);
                }
                value.ranges.push(day.range);
            }
            Some(PolicyPredicate::ContinuousLimit { start, end, .. }) => match (start, end) {
                (Some(start), Some(end)) => value.ranges = day.window(start, end)?,
                (None, None) => value.ranges.push(day.range),
                _ => return Err(RunQueryError::InvalidRuleEntry),
            },
        }
        Ok(value)
    }
    fn push(
        &mut self,
        segment: &DerivedSegment,
        facts: &SegmentFacts,
    ) -> Result<(), RunQueryError> {
        let Some((predicate, mode, rules)) = &self.specification else {
            return Ok(());
        };
        for (range_index, window) in self.ranges.iter().enumerate() {
            let Some(range) = overlap(segment, *window) else {
                continue;
            };
            if let Some(reason) = uncertainty(segment) {
                self.unknown.insert(reason);
                continue;
            }
            if !segment.activity.is_active() || segment.duration_within(range) == 0 {
                continue;
            }
            match matches(rules, *mode, segment, facts) {
                Match::No => continue,
                Match::Unknown => {
                    self.unknown.insert(UnknownReason::HiddenFields);
                    continue;
                }
                Match::Yes => {}
            }
            if let PolicyPredicate::ContinuousLimit { max_gap_ms, .. } = predicate {
                self.continuous
                    .push(range_index, segment, range, *max_gap_ms)?;
                continue;
            }
            self.evidence.push(segment, range)?;
            if let PolicyPredicate::ActiveTime { edge, .. } = predicate {
                let at = match edge {
                    ActiveEdge::First => range.start,
                    ActiveEdge::Last => range.end,
                };
                self.evidence.active_time = Some(UtcMillis::new(self.evidence.active_time.map_or(
                    at,
                    |old| match edge {
                        ActiveEdge::First => old.get().min(at),
                        ActiveEdge::Last => old.get().max(at),
                    },
                )));
            }
        }
        Ok(())
    }
    fn finish(mut self, day: &Day) -> Suggestion {
        let satisfied = match self
            .specification
            .as_ref()
            .map(|(predicate, _, _)| predicate)
        {
            Some(PolicyPredicate::DurationLimit {
                max_duration_ms, ..
            }) => self.evidence.duration_ms <= *max_duration_ms,
            Some(PolicyPredicate::AnchorAbsence { .. }) => self.evidence.duration_ms == 0,
            Some(PolicyPredicate::ActiveTime { comparison, .. }) => {
                match (self.evidence.active_time, self.threshold) {
                    (Some(at), Some(threshold)) => match comparison {
                        TimeComparison::Before => at.get() < threshold,
                        TimeComparison::After => at.get() > threshold,
                    },
                    _ => {
                        self.unknown.insert(UnknownReason::NoActivity);
                        false
                    }
                }
            }
            Some(PolicyPredicate::ContinuousLimit {
                max_duration_ms, ..
            }) => {
                self.evidence = self.continuous.longest;
                self.evidence.duration_ms <= *max_duration_ms
            }
            None => false,
        };
        Suggestion {
            policy: self.request.policy,
            configuration_version: self.request.configuration_version,
            check: self.request.check,
            day: day.logical.clone(),
            result: if !self.unknown.is_empty() {
                SettlementResult::Pending
            } else if satisfied {
                SettlementResult::Satisfied
            } else {
                SettlementResult::Unsatisfied
            },
            evidence: self.evidence,
            unknown: self.unknown.into_iter().collect(),
        }
    }
}

struct Analysis {
    derived: DerivedSegments,
    requests: VecDeque<PreparedCheck>,
    first_active: Option<i64>,
    first_unknown: Option<(i64, UnknownReason)>,
    cursor: usize,
    current: Option<Accumulator>,
    results: Vec<Suggestion>,
}
enum Stage {
    Scan(Box<FactSweepDriver>),
    Index(Box<Analysis>),
    Evaluate(Box<Analysis>),
    Complete,
}
pub struct PolicyCheckJob {
    snapshot: ReadSnapshot,
    day: Day,
    requests: VecDeque<PreparedCheck>,
    read_web: bool,
    stage: Stage,
}
impl std::fmt::Debug for PolicyCheckJob {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PolicyCheckJob")
            .field("day", &self.day.logical)
            .finish_non_exhaustive()
    }
}
impl PolicyCheckJob {
    pub fn start(
        reader: &mut Option<ReadOnlyStore>,
        day: LogicalDay,
        zone: TimeZone,
        rules: Arc<RuleSnapshot>,
        requests: Vec<PolicyCheck>,
    ) -> Result<Self, RunQueryError> {
        let day = Day::new(day, zone)?;
        let mut required_fields: BTreeSet<_> = rules.classification().fields().collect();
        let requests: VecDeque<_> = requests
            .into_iter()
            .map(|request| {
                let specification = compile(&request.check, &rules)?;
                if let Some((_, _, compiled)) = &specification {
                    required_fields.extend(compiled.fields());
                }
                Ok((request, specification))
            })
            .collect::<Result<_, RunQueryError>>()?;
        let read_web = needs_web_rows(required_fields, WebPurpose::ClassificationOnly);
        let mut snapshot = reader
            .take()
            .ok_or(RunQueryError::ReaderUnavailable)?
            .snapshot();
        let prepare = snapshot
            .begin()
            .and_then(|()| snapshot.categories())
            .map_err(RunQueryError::from);
        match prepare {
            Ok(categories) => Ok(Self {
                snapshot,
                stage: Stage::Scan(Box::new(FactSweepDriver::new(Pipeline::new(
                    day.range,
                    Classifier::new(rules.clone(), categories),
                )))),
                day,
                requests,
                read_web,
            }),
            Err(error) => {
                *reader = Some(
                    snapshot
                        .finish()
                        .map_err(|source| RunQueryError::Cleanup { source })?,
                );
                Err(error)
            }
        }
    }
    pub fn advance(&mut self) -> Result<Option<Vec<Suggestion>>, RunQueryError> {
        match std::mem::replace(&mut self.stage, Stage::Complete) {
            Stage::Scan(driver) => {
                self.stage = match driver.step(&mut self.snapshot, self.day.range, self.read_web)? {
                    std::ops::ControlFlow::Continue(driver) => Stage::Scan(driver),
                    std::ops::ControlFlow::Break(derived) => Stage::Index(Box::new(Analysis {
                        derived: derived.primary,
                        requests: std::mem::take(&mut self.requests),
                        first_active: None,
                        first_unknown: None,
                        cursor: 0,
                        current: None,
                        results: Vec::new(),
                    })),
                };
            }
            Stage::Index(mut analysis) => {
                let end = analysis
                    .cursor
                    .saturating_add(QUERY_BATCH_ROWS)
                    .min(analysis.derived.segments.len());
                for segment in &analysis.derived.segments[analysis.cursor..end] {
                    if segment.activity.is_active() && segment.span.duration_ms > 0 {
                        let at = segment.span.start_utc_ms;
                        analysis.first_active =
                            Some(analysis.first_active.map_or(at, |old| old.min(at)));
                    }
                    if let Some(reason) = uncertainty(segment)
                        && analysis
                            .first_unknown
                            .is_none_or(|(at, _)| segment.span.start_utc_ms < at)
                    {
                        analysis.first_unknown = Some((segment.span.start_utc_ms, reason));
                    }
                }
                analysis.cursor = end;
                if end == analysis.derived.segments.len() {
                    analysis.cursor = 0;
                    self.stage = Stage::Evaluate(analysis);
                } else {
                    self.stage = Stage::Index(analysis);
                }
            }
            Stage::Evaluate(mut analysis) => {
                if analysis.current.is_none() {
                    let Some((request, specification)) = analysis.requests.pop_front() else {
                        return Ok(Some(analysis.results));
                    };
                    analysis.current = Some(Accumulator::new(
                        request,
                        &self.day,
                        specification,
                        analysis.first_active,
                        analysis.first_unknown,
                    )?);
                    self.stage = Stage::Evaluate(analysis);
                    return Ok(None);
                }
                let end = analysis
                    .cursor
                    .saturating_add(QUERY_BATCH_ROWS)
                    .min(analysis.derived.segments.len());
                if let Some(current) = &mut analysis.current {
                    for segment in &analysis.derived.segments[analysis.cursor..end] {
                        current.push(segment, &analysis.derived.facts)?;
                    }
                }
                analysis.cursor = end;
                if end == analysis.derived.segments.len() {
                    if let Some(current) = analysis.current.take() {
                        analysis.results.push(current.finish(&self.day));
                    }
                    analysis.cursor = 0;
                }
                self.stage = Stage::Evaluate(analysis);
            }
            Stage::Complete => return Err(RunQueryError::AdvanceQueryError),
        }
        Ok(None)
    }
    pub fn finish(self) -> Result<ReadOnlyStore, RunQueryError> {
        Ok(self.snapshot.finish()?)
    }
}

#[cfg(test)]
mod tests;
