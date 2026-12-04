//! Bounded two-snapshot previews over one retained SQLite read transaction.

use super::{
    JsonBytes, QueryResponse, RunQueryError,
    classification::{Classifier, QueryCategoryRef},
    day_walker::DayWalker,
    input::{InputRow, QueryRange},
    pipeline::{DerivedSegment, Pipeline, QUERY_BATCH_ROWS, SegmentFacts},
    web::{WebPurpose, needs_web_rows},
};
use crate::{
    rules::{registry::RegistryShell, write::RuleMutation},
    store::{ReadOnlyStore, query::ReadSnapshot},
};
use quartz_domain::{
    facts::{CaptureLevel, Foreground},
    rules::{self as domain, registry::RuleSnapshot},
};
use quartz_protocol::{self as wire, ErrorKind, ProtocolError};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Reserve space for the enclosing JSON response envelope (`t`, `id`, `ok`, `body`).
const PREVIEW_ENVELOPE_RESERVE_BYTES: usize = 256;
/// Maximum encoded JSON size of `RulesPreviewResponse` within the 1 MiB frame limit.
const PREVIEW_MAX_RESPONSE_BYTES: usize = wire::MAX_FRAME_LEN - PREVIEW_ENVELOPE_RESERVE_BYTES;

pub struct PreviewRequest {
    mutation: RuleMutation,
    start_date: wire::topic::LocalDate,
    end_date: wire::topic::LocalDate,
}
impl std::fmt::Debug for PreviewRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PreviewRequest")
            .field("start_date", &self.start_date)
            .field("end_date", &self.end_date)
            .finish_non_exhaustive()
    }
}
impl TryFrom<wire::rules::RulesPreviewRequest> for PreviewRequest {
    type Error = ProtocolError;

    fn try_from(request: wire::rules::RulesPreviewRequest) -> Result<Self, Self::Error> {
        request
            .validate_dates()
            .map_err(|_| ProtocolError::new(ErrorKind::InvalidRange))?;
        Ok(Self {
            mutation: request.mutation.into(),
            start_date: request.start_date,
            end_date: request.end_date,
        })
    }
}

impl PreviewRequest {
    fn check_kind(&self, snapshot: &RuleSnapshot) -> Result<(), RunQueryError> {
        let key: domain::RuleSetKey = self
            .mutation
            .target_key()?
            .parse()
            .map_err(|_| ProtocolError::new(ErrorKind::BadRequest))?;
        if let Some(entry) = snapshot.state().sets.get(&key) {
            check_preview_kind(entry.current.set.header.kind)?;
        }
        match &self.mutation {
            RuleMutation::Edit(request) | RuleMutation::Import(request) => {
                if request.text.len() <= wire::rules::MAX_RULE_TEXT_BYTES
                    && let Ok(set) = domain::RuleSet::parse(
                        "ipc-rule-set.toml",
                        &request.text,
                        domain::ParseContext {
                            origin: domain::RuleOrigin::User,
                            references: &snapshot.state().references,
                        },
                    )
                {
                    check_preview_kind(set.header.kind)?;
                }
            }
            RuleMutation::SetEnabled(_) | RuleMutation::Delete(_) => {}
        }
        Ok(())
    }
}

fn unsupported_preview_kind() -> RunQueryError {
    ProtocolError {
        kind: ErrorKind::BadRequest,
        msg: Some("previews for precedent and policy_check rules are not supported".into()),
    }
    .into()
}

fn check_preview_kind(kind: domain::RuleKind) -> Result<(), RunQueryError> {
    match kind {
        domain::RuleKind::Classification
        | domain::RuleKind::Extraction
        | domain::RuleKind::Privacy => Ok(()),
        domain::RuleKind::Precedent | domain::RuleKind::PolicyCheck => {
            Err(unsupported_preview_kind())
        }
    }
}
impl From<ProtocolError> for RunQueryError {
    fn from(error: ProtocolError) -> Self {
        Self::RejectQueryError { error }
    }
}

#[derive(Debug, Default)]
struct CategoryTotals {
    active_ms: i64,
    categories: BTreeMap<Option<wire::query::CategoryId>, wire::rules::PreviewCategoryRank>,
}
impl CategoryTotals {
    fn push(&mut self, segment: &DerivedSegment, facts: &SegmentFacts) {
        if segment.activity.is_active() && segment.span.duration_ms > 0 {
            self.active_ms += segment.span.duration_ms;
            let category = facts.category(segment);
            self.categories
                .entry(category.id())
                .or_insert_with(|| wire::rules::PreviewCategoryRank {
                    category: category.clone(),
                    active_ms: 0,
                })
                .active_ms += segment.span.duration_ms;
        }
    }
    fn finish(self) -> wire::rules::RulePreviewSideTotals {
        let mut categories: Vec<_> = self.categories.into_values().collect();
        categories.sort_by(|left, right| {
            right
                .active_ms
                .cmp(&left.active_ms)
                .then(left.category.id().cmp(&right.category.id()))
        });
        wire::rules::RulePreviewSideTotals {
            active_ms: self.active_ms,
            categories,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct SamplePrivacy {
    before: domain::PrivacyAction,
    after: domain::PrivacyAction,
    mask: domain::PrivacyAction,
}
impl SamplePrivacy {
    fn new(row: &Foreground, before: domain::PrivacyAction, after: domain::PrivacyAction) -> Self {
        let retained = HiddenFields::retention(row);
        Self {
            before: retained.merge(before),
            after: retained.merge(after),
            mask: retained.merge(before).merge(after),
        }
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SampleOrder {
    start: i64,
    clock: i64,
    fact: i64,
    rule: String,
}

#[derive(Debug)]
enum Stage {
    Read { before: Pipeline, after: Pipeline },
    ReadWeb { before: Pipeline, after: Pipeline },
    Sweep { before: Pipeline, after: Pipeline },
    Analyze(Box<AnalyzeDay>),
    Complete,
}

#[derive(Debug)]
struct AnalyzeDay {
    before: std::vec::IntoIter<DerivedSegment>,
    after: std::vec::IntoIter<DerivedSegment>,
    before_facts: SegmentFacts,
    after_facts: SegmentFacts,
}

#[derive(Debug)]
struct PreparedPreview {
    calendar: DayWalker,
    current: QueryRange,
    categories: Vec<quartz_domain::categories::Category>,
}

#[derive(Debug)]
pub struct PreviewJob {
    snapshot: ReadSnapshot,
    before: Arc<RuleSnapshot>,
    after: Arc<RuleSnapshot>,
    kind: domain::RuleKind,
    privacy_actions: BTreeMap<String, domain::PrivacyAction>,
    calendar: DayWalker,
    current: QueryRange,
    categories: Vec<quartz_domain::categories::Category>,
    stage: Stage,
    read_web: bool,
    before_totals: CategoryTotals,
    after_totals: CategoryTotals,
    document_change_count: u64,
    further_hidden_count: u64,
    statistics: BTreeMap<String, wire::rules::RulePreviewStatistics>,
    samples: BTreeMap<SampleOrder, wire::rules::RulePreviewSample>,
    samples_truncated: bool,
    #[cfg(any(windows, test, feature = "test-support"))]
    progress: super::progress::ProgressSink,
}
impl PreviewJob {
    pub fn start(
        reader: &mut Option<ReadOnlyStore>,
        request: PreviewRequest,
        registry: &RegistryShell,
    ) -> Result<Self, RunQueryError> {
        let before = registry.snapshots().load();
        request.check_kind(&before)?;
        let mut snapshot = reader
            .take()
            .ok_or(RunQueryError::ReaderUnavailable)?
            .snapshot();
        let result = Self::prepare(&mut snapshot, &request).and_then(|prepared| {
            let key: domain::RuleSetKey = request
                .mutation
                .target_key()?
                .parse()
                .map_err(|_| ProtocolError::new(ErrorKind::BadRequest))?;
            let after = request.mutation.draft(registry)?;
            let kind = after
                .state()
                .sets
                .get(&key)
                .ok_or_else(|| ProtocolError::new(ErrorKind::Internal))?
                .current
                .set
                .header
                .kind;
            check_preview_kind(kind)?;
            Ok((prepared, after, kind))
        });
        match result {
            Ok((prepared, after, kind)) => {
                let mut statistics = BTreeMap::new();
                let mut privacy_actions = BTreeMap::new();
                if let Some(resolution) = after.resolution(kind) {
                    for rule in &resolution.effective.rules {
                        let id = rule.explanation_id();
                        if let domain::RuleBody::Privacy { action, when, .. } = &rule.rule.body {
                            privacy_actions.insert(id.clone(), action.for_conditions(when));
                        }
                        statistics.insert(
                            id.clone(),
                            wire::rules::RulePreviewStatistics {
                                rule: id,
                                matched_count: 0,
                                matched_ms: 0,
                                effective_ms: 0,
                            },
                        );
                    }
                }
                let stage = Stage::Read {
                    before: Pipeline::new(
                        prepared.current,
                        Classifier::new(before.clone(), prepared.categories.clone()),
                    ),
                    after: Pipeline::new(
                        prepared.current,
                        Classifier::new(after.clone(), prepared.categories.clone()),
                    ),
                };
                let read_web = needs_web_rows(
                    before
                        .classification()
                        .fields()
                        .chain(after.classification().fields()),
                    WebPurpose::ClassificationOnly,
                );
                Ok(Self {
                    snapshot,
                    before,
                    after,
                    kind,
                    privacy_actions,
                    calendar: prepared.calendar,
                    current: prepared.current,
                    categories: prepared.categories,
                    stage,
                    read_web,
                    before_totals: CategoryTotals::default(),
                    after_totals: CategoryTotals::default(),
                    document_change_count: 0,
                    further_hidden_count: 0,
                    statistics,
                    samples: BTreeMap::new(),
                    samples_truncated: false,
                    #[cfg(any(windows, test, feature = "test-support"))]
                    progress: super::progress::ProgressSink::disabled(),
                })
            }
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
    fn prepare(
        snapshot: &mut ReadSnapshot,
        request: &PreviewRequest,
    ) -> Result<PreparedPreview, RunQueryError> {
        snapshot.begin()?;
        let settings = snapshot.settings()?;
        let zone = RunQueryError::system_time_zone(jiff::tz::TimeZone::try_system)?;
        let mut calendar = DayWalker::new(
            request.start_date,
            request.end_date,
            settings.day_start_offset,
            zone,
        )?;
        let current = calendar.next_range().expect("validated preview dates");
        Ok(PreparedPreview {
            calendar,
            current,
            categories: snapshot.categories()?,
        })
    }
    #[cfg(any(windows, test, feature = "test-support"))]
    /// Attaches the progress sink supplied by the query dispatcher.
    pub fn with_progress(mut self, progress: super::progress::ProgressSink) -> Self {
        self.progress = progress;
        self
    }
    fn report_progress(&mut self, done: u32, total: u32) {
        #[cfg(any(windows, test, feature = "test-support"))]
        self.progress.report(done, total);
        #[cfg(not(any(windows, test, feature = "test-support")))]
        let _ = (done, total);
    }
    pub fn advance(&mut self) -> Result<Option<QueryResponse>, RunQueryError> {
        match std::mem::replace(&mut self.stage, Stage::Complete) {
            Stage::Read {
                mut before,
                mut after,
            } => match self.snapshot.read_batch(self.current)? {
                Some(rows) => {
                    for input in rows {
                        let row = before.classified(input.clone());
                        before.ingest_classified(row)?;
                        let row = after.classified(input);
                        after.ingest_classified(row)?;
                    }
                    self.stage = Stage::Read { before, after };
                }
                None => {
                    before.finish_input();
                    after.finish_input();
                    self.stage = if self.read_web {
                        Stage::ReadWeb { before, after }
                    } else {
                        Stage::Sweep { before, after }
                    };
                }
            },
            Stage::ReadWeb {
                mut before,
                mut after,
            } => match self.snapshot.read_web_batch(self.current)? {
                Some(rows) => {
                    for row in rows {
                        let input = InputRow::Web(row);
                        let row = before.classified(input.clone());
                        before.ingest_classified(row)?;
                        let row = after.classified(input);
                        after.ingest_classified(row)?;
                    }
                    self.stage = Stage::ReadWeb { before, after };
                }
                None => self.stage = Stage::Sweep { before, after },
            },
            Stage::Sweep {
                mut before,
                mut after,
            } => {
                let before_done = before.advance();
                let after_done = after.advance();
                if before_done && after_done {
                    let before = before.into_segments();
                    let after = after.into_segments();
                    self.stage = Stage::Analyze(Box::new(AnalyzeDay {
                        before: before.segments.into_iter(),
                        after: after.segments.into_iter(),
                        before_facts: before.facts,
                        after_facts: after.facts,
                    }));
                } else {
                    self.stage = Stage::Sweep { before, after };
                }
            }
            Stage::Analyze(mut day) => {
                for _ in 0..QUERY_BATCH_ROWS {
                    let Some(after) = day.after.next() else {
                        if day.before.next().is_some() {
                            return Err(RunQueryError::InvalidRuleEntry);
                        }
                        let done = self.calendar.completed_days();
                        let total = self.calendar.total_days();
                        if let Some(range) = self.calendar.next_range() {
                            self.snapshot.restart_scan();
                            self.current = range;
                            self.stage = Stage::Read {
                                before: Pipeline::new(
                                    range,
                                    Classifier::new(self.before.clone(), self.categories.clone()),
                                ),
                                after: Pipeline::new(
                                    range,
                                    Classifier::new(self.after.clone(), self.categories.clone()),
                                ),
                            };
                            self.report_progress(done, total);
                            return Ok(None);
                        }
                        return Ok(Some(QueryResponse::Preview(self.build_response()?)));
                    };
                    let before = day.before.next().ok_or(RunQueryError::InvalidRuleEntry)?;
                    if (
                        before.clock_segment_id,
                        before.span.start_utc_ms,
                        before.span.end_utc_ms,
                        before.span.duration_ms,
                    ) != (
                        after.clock_segment_id,
                        after.span.start_utc_ms,
                        after.span.end_utc_ms,
                        after.span.duration_ms,
                    ) {
                        return Err(RunQueryError::InvalidRuleEntry);
                    }
                    self.before_totals.push(&before, &day.before_facts);
                    self.after_totals.push(&after, &day.after_facts);
                    if after.activity.is_active()
                        && after.span.duration_ms > 0
                        && day.before_facts.document_identity(&before)
                            != day.after_facts.document_identity(&after)
                    {
                        self.document_change_count += 1;
                    }
                    self.observe(&before, &after, &day.before_facts, &day.after_facts)?;
                }
                self.stage = Stage::Analyze(day);
            }
            Stage::Complete => return Err(RunQueryError::InvalidRuleEntry),
        }
        Ok(None)
    }
    fn observe(
        &mut self,
        before: &DerivedSegment,
        after: &DerivedSegment,
        before_facts: &SegmentFacts,
        after_facts: &SegmentFacts,
    ) -> Result<(), RunQueryError> {
        let Some(row) = after_facts.retained_foreground(after) else {
            return Ok(());
        };
        let range = QueryRange {
            start: after.span.start_utc_ms,
            end: after.span.end_utc_ms,
        };
        let duration = row.span.duration_within(range);
        let accepts_input = match self.kind {
            domain::RuleKind::Classification | domain::RuleKind::Privacy => {
                row.is_retained_window()
            }
            domain::RuleKind::Extraction => Classifier::accepts_extraction(row),
            domain::RuleKind::Precedent | domain::RuleKind::PolicyCheck => {
                return Err(unsupported_preview_kind());
            }
        };
        if !accepts_input {
            return Ok(());
        }
        let evaluation = match self.kind {
            domain::RuleKind::Classification => {
                let fields = after_facts.preview_fields(after, self.after.classification());
                self.after.classification().evaluate(&fields)
            }
            domain::RuleKind::Extraction => {
                self.after
                    .extraction()
                    .evaluate(&domain::FieldSnapshot::from_foreground(
                        row,
                        self.after
                            .extraction()
                            .fields()
                            .chain([domain::Field::RawTitle, domain::Field::DisplayName]),
                        None,
                    ))
            }
            domain::RuleKind::Privacy => self.evaluate_privacy(row, self.after.privacy()),
            domain::RuleKind::Precedent | domain::RuleKind::PolicyCheck => {
                return Err(unsupported_preview_kind());
            }
        };
        let after_action = (self.kind == domain::RuleKind::Privacy).then_some(evaluation.privacy);
        let hidden = match after_action {
            Some(action) => HiddenFields::new(row, action),
            None => HiddenFields::default(),
        };
        if self.kind == domain::RuleKind::Privacy && !hidden.fields.is_empty() {
            self.further_hidden_count += 1;
        }
        let mut sample_privacy = None;
        for outcome in evaluation.rules {
            if outcome.status == domain::RuleStatus::DidNotMatch {
                continue;
            }
            let participating = if self.kind == domain::RuleKind::Privacy {
                self.privacy_participation(&outcome.rule_id, &hidden, evaluation.privacy)
            } else {
                HiddenFields::default()
            };
            let contribution = match self.kind {
                domain::RuleKind::Classification => {
                    after_facts.provides_category(after, &outcome.rule_id)
                }
                domain::RuleKind::Extraction => {
                    outcome.status == domain::RuleStatus::Selected
                        && after_facts.app(after).is_some()
                }
                domain::RuleKind::Privacy => !participating.fields.is_empty(),
                domain::RuleKind::Precedent | domain::RuleKind::PolicyCheck => {
                    return Err(unsupported_preview_kind());
                }
            };
            let statistics = self
                .statistics
                .get_mut(&outcome.rule_id)
                .expect("evaluation belongs to draft rules");
            statistics.matched_count += 1;
            statistics.matched_ms += duration;
            let active = match self.kind {
                domain::RuleKind::Privacy => after.activity.is_captured_active(),
                domain::RuleKind::Classification | domain::RuleKind::Extraction => {
                    after.activity.is_active()
                }
                domain::RuleKind::Precedent | domain::RuleKind::PolicyCheck => {
                    return Err(unsupported_preview_kind());
                }
            };
            if active && duration > 0 && contribution {
                statistics.effective_ms += duration;
            }
            if self.accepts_sample(row, range.start, &outcome.rule_id) {
                let privacy =
                    *sample_privacy.get_or_insert_with(|| self.sample_privacy(row, after_action));
                let before_output =
                    self.output(before, before_facts, privacy.before, privacy.mask)?;
                let after_output = self.output(after, after_facts, privacy.after, privacy.mask)?;
                let order = SampleOrder {
                    start: range.start,
                    clock: row.span.segment.0,
                    fact: row.span.id.get(),
                    rule: outcome.rule_id.clone(),
                };
                let inserted = self
                    .samples
                    .insert(
                        order,
                        wire::rules::RulePreviewSample {
                            start_utc_ms: range.start,
                            end_utc_ms: range.end,
                            clock_segment_id: wire::query::ClockSegmentId(row.span.segment.0),
                            rule: outcome.rule_id,
                            before: before_output,
                            after: after_output,
                        },
                    )
                    .is_none();
                if inserted && self.samples.len() > wire::rules::PREVIEW_MAX_SAMPLES {
                    self.samples.pop_last();
                    self.samples_truncated = true;
                }
            } else {
                self.samples_truncated = true;
            }
        }
        Ok(())
    }
    fn evaluate_privacy(
        &self,
        row: &Foreground,
        rules: &domain::CompiledRules,
    ) -> domain::Evaluation {
        let fields = domain::FieldSnapshot::from_foreground(row, rules.fields(), None);
        rules.evaluate(&fields)
    }
    fn sample_privacy(
        &self,
        row: &Foreground,
        after_action: Option<domain::PrivacyAction>,
    ) -> SamplePrivacy {
        let current = self.evaluate_privacy(row, self.before.privacy()).privacy;
        let draft = after_action.unwrap_or(current);
        SamplePrivacy::new(row, current, draft)
    }
    fn accepts_sample(&self, row: &Foreground, start: i64, rule: &str) -> bool {
        if self.samples.len() < wire::rules::PREVIEW_MAX_SAMPLES {
            return true;
        }
        self.samples.last_key_value().is_some_and(|(last, _)| {
            last.start
                .cmp(&start)
                .then(last.clock.cmp(&row.span.segment.0))
                .then(last.fact.cmp(&row.span.id.get()))
                .then(last.rule.as_str().cmp(rule))
                .is_gt()
        })
    }
    fn privacy_participation(
        &self,
        id: &str,
        hidden: &HiddenFields,
        final_action: domain::PrivacyAction,
    ) -> HiddenFields {
        let action = self
            .privacy_actions
            .get(id)
            .expect("privacy outcome belongs to draft");
        HiddenFields {
            fields: hidden
                .fields
                .iter()
                .copied()
                .filter(|field| match field {
                    HiddenField::App => action.app == final_action.app,
                    HiddenField::Title => action.window_title == final_action.window_title,
                })
                .collect(),
        }
    }
    fn output(
        &self,
        segment: &DerivedSegment,
        facts: &SegmentFacts,
        privacy: domain::PrivacyAction,
        mask: domain::PrivacyAction,
    ) -> Result<wire::rules::RulePreviewOutput, RunQueryError> {
        Ok(match self.kind {
            domain::RuleKind::Classification => wire::rules::RulePreviewOutput::Classification {
                category: if mask.app == domain::Action::Drop {
                    wire::query::CategoryRef::Unclassified
                } else {
                    facts.category(segment).clone()
                },
            },
            domain::RuleKind::Extraction => wire::rules::RulePreviewOutput::Extraction {
                extraction: if mask.app == domain::Action::Drop
                    || mask.window_title == domain::Action::Drop
                {
                    Default::default()
                } else {
                    facts.extraction(segment)
                },
            },
            domain::RuleKind::Privacy => wire::rules::RulePreviewOutput::Privacy {
                app: match privacy.app {
                    domain::Action::Keep => wire::rules::RuleAction::Keep,
                    domain::Action::Drop => wire::rules::RuleAction::Drop,
                },
                window_title: match privacy.window_title {
                    domain::Action::Keep => wire::rules::RuleAction::Keep,
                    domain::Action::Drop => wire::rules::RuleAction::Drop,
                },
                web: match privacy.web {
                    domain::WebAction::Full => wire::rules::RuleWebAction::Full,
                    domain::WebAction::DomainOnly => wire::rules::RuleWebAction::DomainOnly,
                    domain::WebAction::None => wire::rules::RuleWebAction::None,
                },
            },
            domain::RuleKind::Precedent | domain::RuleKind::PolicyCheck => {
                return Err(unsupported_preview_kind());
            }
        })
    }
    fn build_response(&mut self) -> Result<wire::rules::RulesPreviewResponse, RunQueryError> {
        let response = wire::rules::RulesPreviewResponse {
            rules: std::mem::take(&mut self.statistics).into_values().collect(),
            totals: wire::rules::RulePreviewTotals {
                before: std::mem::take(&mut self.before_totals).finish(),
                after: std::mem::take(&mut self.after_totals).finish(),
            },
            document_change_count: self.document_change_count,
            further_hidden_count: self.further_hidden_count,
            samples: std::mem::take(&mut self.samples).into_values().collect(),
            samples_truncated: self.samples_truncated,
        };
        fit_to_frame(response, PREVIEW_MAX_RESPONSE_BYTES)
    }
    pub fn finish(self) -> Result<ReadOnlyStore, RunQueryError> {
        Ok(self.snapshot.finish()?)
    }
}

fn fit_to_frame(
    mut response: wire::rules::RulesPreviewResponse,
    max_bytes: usize,
) -> Result<wire::rules::RulesPreviewResponse, RunQueryError> {
    if JsonBytes::measure(&response)? <= max_bytes {
        return Ok(response);
    }
    let samples = std::mem::take(&mut response.samples);
    response.samples_truncated = true;
    let mut used = JsonBytes::measure(&response)?;
    if used <= max_bytes {
        for sample in samples {
            let sample_bytes = JsonBytes::measure(&sample)? + 1;
            if used.saturating_add(sample_bytes) > max_bytes {
                break;
            }
            used += sample_bytes;
            response.samples.push(sample);
        }
    } else {
        let rules = std::mem::take(&mut response.rules);
        let mut used = JsonBytes::measure(&response)?;
        for rule in rules {
            let rule_bytes = JsonBytes::measure(&rule)? + 1;
            if used.saturating_add(rule_bytes) > max_bytes {
                break;
            }
            used += rule_bytes;
            response.rules.push(rule);
        }
    }
    Ok(response)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum HiddenField {
    App,
    Title,
}
#[derive(Debug, Default)]
struct HiddenFields {
    fields: BTreeSet<HiddenField>,
}
impl HiddenFields {
    fn retention(row: &Foreground) -> domain::PrivacyAction {
        let mut action = domain::PrivacyAction::default();
        match row.capture_level() {
            CaptureLevel::Full => {}
            CaptureLevel::TitleHidden => action.window_title = domain::Action::Drop,
            CaptureLevel::Excluded => action.app = domain::Action::Drop,
        }
        domain::PrivacyAction::default().merge(action)
    }
    fn new(row: &Foreground, action: domain::PrivacyAction) -> Self {
        let mut fields = BTreeSet::new();
        if row.visible_app().is_some() && action.app == domain::Action::Drop {
            fields.insert(HiddenField::App);
        }
        if row.capture_level() == CaptureLevel::Full
            && row.visible_title().is_some()
            && action.window_title == domain::Action::Drop
        {
            fields.insert(HiddenField::Title);
        }
        Self { fields }
    }
}

#[cfg(test)]
mod tests;
