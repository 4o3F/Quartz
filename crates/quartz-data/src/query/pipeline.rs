//! Pure, resumable boundary sweep and day/timeline aggregation.

use super::{
    calendar::DayCalendar,
    classification::{ClassificationId, Classifier, ExtractedTitle, QueryCategoryRef},
    documents::{DocumentDuration, DocumentIdentity},
    input::{
        Availability, CaptureLevel, ClockSegment, FactId, ForegroundKind, InputRow,
        QueryAnnotation, QueryRange,
    },
};
use quartz_protocol::query::{
    ApplicationId, ApplicationRank, CategoryRef, DayMetrics, QueryStopReason, TimelineDetail,
    TimelineSegment, WebsiteRank,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    sync::Arc,
};

/// Bounds each compute turn independently of the size of the query range.
pub(crate) const QUERY_BATCH_ROWS: usize = 256;
use quartz_domain::{
    capture::{GapReason, StopReason},
    domain_name::DomainName,
    facts::{ClockSegmentId, Foreground, SpanDuration},
};
/// Reuses typical daily buffers while releasing allocations from oversized days.
const RETAINED_DAILY_ROWS: usize = 4096;
/// Annotation and offline buffers normally contain much fewer entries than facts.
const RETAINED_DAILY_ANNOTATIONS: usize = 256;
const HOUR_MS: f64 = 3_600_000.0;
/// Minimum continuous active dwell required to count an application switch.
const SWITCH_MIN_DWELL_MS: i64 = 2_000;
#[derive(Debug, snafu::Snafu)]
pub enum DeriveSegmentsError {
    #[snafu(display("capture row has no enclosing clock segment"))]
    MissingClock,
    #[snafu(display("capture row has invalid segment-local boundaries"))]
    InvalidSpan,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ClockOrder {
    start: i64,
    id: ClockSegmentId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Activity {
    Active,
    ActiveOverride(quartz_protocol::annotations::AnnotationId),
    // 03 section 5.1 names this activity OfflineActivity.
    OfflineActivity(quartz_protocol::annotations::AnnotationId),
    Idle,
    NoForeground,
    Excluded,
    Stopped { reasons: Vec<StopReason> },
    CoreOffline,
    Gap { reason: GapReason },
}
impl Activity {
    pub(super) fn is_captured_active(&self) -> bool {
        matches!(self, Self::Active | Self::ActiveOverride(_))
    }
    pub(super) fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Active | Self::ActiveOverride(_) | Self::OfflineActivity(_)
        )
    }
}
#[derive(Debug, Clone)]
pub(crate) enum CategorySource {
    Annotation(quartz_protocol::annotations::AnnotationId),
    Rule(std::sync::Arc<quartz_domain::rules::ExplanationId>),
    Unclassified,
}
#[derive(Debug, Clone, Copy)]
struct ForegroundIndex(usize);
#[derive(Debug, Clone, Copy)]
struct WebIndex(usize);
#[derive(Debug, Clone)]
pub struct DerivedSegment {
    pub span: SpanDuration,
    pub clock_segment_id: Option<ClockSegmentId>,
    foreground: Option<ForegroundIndex>,
    retained_foreground: Option<ForegroundIndex>,
    web: Option<WebIndex>,
    classification: ClassificationId,
    pub activity: Activity,
    pub(super) category_source: CategorySource,
    pub interval_id: Option<FactId>,
    pub pending_idle: Option<QueryRange>,
}
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub struct SegmentFacts {
    rows: Vec<ClassifiedInput>,
    classifier: Classifier,
    scratch: PipelineScratch,
}
impl SegmentFacts {
    /// Releases daily facts before resetting the classifier for the next logical day.
    pub(super) fn into_classifier(self) -> Classifier {
        let Self {
            rows,
            mut classifier,
            scratch,
        } = self;
        drop(rows);
        drop(scratch);
        classifier.reset_day();
        classifier
    }

    pub(super) fn into_pipeline(
        self,
        range: QueryRange,
        mut segments: Vec<DerivedSegment>,
    ) -> Pipeline {
        let Self {
            mut rows,
            mut classifier,
            mut scratch,
        } = self;
        rows.clear();
        scratch.foregrounds.clear();
        scratch.annotations.clear();
        scratch.offline.clear();
        segments.clear();
        rows.shrink_to(RETAINED_DAILY_ROWS);
        segments.shrink_to(RETAINED_DAILY_ROWS);
        scratch.foregrounds.shrink_to(RETAINED_DAILY_ROWS);
        scratch.annotations.shrink_to(RETAINED_DAILY_ANNOTATIONS);
        scratch.offline.shrink_to(RETAINED_DAILY_ANNOTATIONS);
        classifier.reset_day();
        let mut pipeline = Pipeline::new(range, classifier);
        pipeline.rows = rows;
        pipeline.scratch = scratch;
        pipeline.segments = segments;
        pipeline
    }

    #[cfg(test)]
    pub(super) fn rename_category(&mut self, segment: &DerivedSegment, name: &str) {
        if let CategoryRef::Classified { category } =
            &mut self.classifier.result_mut(segment.classification).category
        {
            std::sync::Arc::make_mut(category).name = Some(name.into());
        }
    }
    pub(super) fn captured_duration_within(
        &self,
        segment: &DerivedSegment,
        range: QueryRange,
    ) -> i64 {
        self.foreground(segment)
            .expect("captured application activity has a foreground fact")
            .span
            .duration_within(range)
    }
    pub(super) fn rule_details(
        &self,
        segment: &DerivedSegment,
    ) -> Option<quartz_protocol::query::EntityClassificationRule> {
        match &segment.category_source {
            CategorySource::Rule(id) => Some(
                self.classifier
                    .rule_details(id, self.category(segment).clone()),
            ),
            CategorySource::Annotation(_) | CategorySource::Unclassified => None,
        }
    }
    pub(super) fn provides_category(&self, segment: &DerivedSegment, rule: &str) -> bool {
        matches!(&segment.category_source, CategorySource::Rule(source) if source.as_str() == rule)
    }
    pub(super) fn preview_fields(
        &self,
        segment: &DerivedSegment,
        rules: &quartz_domain::rules::CompiledRules,
    ) -> quartz_domain::rules::FieldSnapshot {
        self.fields(segment, rules.fields())
    }
    fn fields(
        &self,
        segment: &DerivedSegment,
        required: impl IntoIterator<Item = quartz_domain::rules::Field>,
    ) -> quartz_domain::rules::FieldSnapshot {
        let Some(row) = self.retained_foreground(segment) else {
            return Default::default();
        };
        let extraction = segment
            .retained_foreground
            .and_then(|index| self.rows[index.0].extraction.as_deref());
        quartz_domain::rules::FieldSnapshot::from_foreground_with_domain(
            row,
            required,
            extraction.map(|value| &value.fields),
            self.domain(segment),
        )
    }
    pub(super) fn domain(&self, segment: &DerivedSegment) -> Option<&DomainName> {
        if !self.retained_foreground(segment)?.is_retained_window() {
            return None;
        }
        self.rows[segment.web?.0].web.as_ref()?.domain.as_deref()
    }
    pub(super) fn display_domain(&self, segment: &DerivedSegment) -> Option<&str> {
        if !segment.activity.is_captured_active() || !self.foreground(segment)?.is_retained_window()
        {
            return None;
        }
        match &self.rows[segment.web?.0].input {
            InputRow::Web(row) => Some(&row.domain),
            _ => unreachable!("web index references a web fact"),
        }
    }
    pub(super) fn retained_foreground(&self, segment: &DerivedSegment) -> Option<&Foreground> {
        segment
            .retained_foreground
            .map(|index| match &self.rows[index.0].input {
                InputRow::Foreground(row) => row,
                _ => unreachable!("retained index references a foreground fact"),
            })
    }
    fn foreground(&self, segment: &DerivedSegment) -> Option<&Foreground> {
        segment
            .foreground
            .map(|index| match &self.rows[index.0].input {
                InputRow::Foreground(row) => row,
                _ => unreachable!("foreground index references foreground fact"),
            })
    }
    pub(super) fn category(&self, segment: &DerivedSegment) -> &CategoryRef {
        &self.classifier.result(segment.classification).category
    }
    pub(super) fn extraction(
        &self,
        segment: &DerivedSegment,
    ) -> quartz_protocol::query::TitleExtraction {
        let Some(index) = segment.foreground else {
            return Default::default();
        };
        let Some(extracted) = &self.rows[index.0].extraction else {
            return Default::default();
        };
        use quartz_domain::rules::ExtractionStatus;
        let fields = &extracted.fields;
        quartz_protocol::query::TitleExtraction {
            document: fields.document.clone(),
            project: fields.project.clone(),
            profile: fields.profile.clone(),
            dirty: Some(fields.dirty),
            normalized_title: fields.normalized_title.clone(),
            extractor_rule: extracted.extractor_rule.clone(),
            status: Some(match fields.status {
                ExtractionStatus::Extracted => quartz_protocol::query::ExtractionStatus::Extracted,
                ExtractionStatus::Fallback => quartz_protocol::query::ExtractionStatus::Fallback,
                ExtractionStatus::Empty => quartz_protocol::query::ExtractionStatus::Empty,
                ExtractionStatus::Unknown => quartz_protocol::query::ExtractionStatus::Unknown,
            }),
        }
    }
    pub(super) fn app(
        &self,
        segment: &DerivedSegment,
    ) -> Option<&quartz_domain::facts::ApplicationRef> {
        self.foreground(segment)
            .and_then(|row| row.visible_app().map(std::convert::AsRef::as_ref))
    }
    pub(super) fn matches_document(
        &self,
        segment: &DerivedSegment,
        identity: &DocumentIdentity,
    ) -> bool {
        self.cached_document_identity(segment)
            .is_some_and(|cached| cached.as_ref() == identity)
    }
    pub(super) fn cached_document_identity(
        &self,
        segment: &DerivedSegment,
    ) -> Option<&Arc<DocumentIdentity>> {
        self.app(segment)?;
        self.rows[segment.foreground?.0].document_identity.as_ref()
    }
    pub(super) fn document_identity(&self, segment: &DerivedSegment) -> Option<DocumentIdentity> {
        self.cached_document_identity(segment)
            .map(|identity| identity.as_ref().clone())
    }
    fn project_app(
        app: &quartz_domain::facts::ApplicationRef,
    ) -> quartz_protocol::query::ApplicationRef {
        quartz_protocol::query::ApplicationRef {
            id: ApplicationId(app.id.0),
            exe_name: app.exe_name.clone(),
            display_name: app.display_name.clone(),
            aumid: app.aumid.clone(),
        }
    }
}
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub struct DerivedSegments {
    pub segments: Vec<DerivedSegment>,
    pub facts: SegmentFacts,
}
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub(super) struct ClassifiedInput {
    input: InputRow,
    extraction: Option<std::sync::Arc<ExtractedTitle>>,
    document_identity: Option<Arc<DocumentIdentity>>,
    classification: ClassificationId,
    source: CategorySource,
    web: Option<WebContext>,
}
#[derive(Clone)]
struct WebContext {
    foreground: ForegroundIndex,
    domain: Option<Arc<DomainName>>,
}
impl std::fmt::Debug for WebContext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WebContext")
            .field("foreground", &self.foreground)
            .field("domain", &self.domain.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}
#[derive(Debug)]
enum BoundaryEdge {
    Start,
    End,
}
#[derive(Debug)]
struct Boundary {
    at: i64,
    entering: Vec<usize>,
    leaving: Vec<usize>,
}
#[derive(Debug)]
struct Sweep {
    clock: ClockSegment,
    boundaries: BTreeMap<i64, Boundary>,
    active: BTreeSet<usize>,
    previous: Option<i64>,
}
impl Sweep {
    fn range(&self) -> Option<QueryRange> {
        Some(QueryRange {
            start: *self.boundaries.first_key_value()?.0,
            end: *self.boundaries.last_key_value()?.0,
        })
    }
    fn insert(&mut self, at: i64, row: usize, edge: BoundaryEdge) {
        let boundary = self.boundaries.entry(at).or_insert_with(|| Boundary {
            at,
            entering: Vec::new(),
            leaving: Vec::new(),
        });
        match edge {
            BoundaryEdge::Start => boundary.entering.push(row),
            BoundaryEdge::End => boundary.leaving.push(row),
        }
    }
}
#[derive(Debug, Default)]
#[cfg_attr(test, derive(Clone))]
struct PipelineScratch {
    foregrounds: HashMap<FactId, ForegroundIndex>,
    annotations: Vec<usize>,
    offline: VecDeque<QueryRange>,
}

#[derive(Debug)]
pub struct Pipeline {
    range: QueryRange,
    rows: Vec<ClassifiedInput>,
    scratch: PipelineScratch,
    clocks: BTreeMap<ClockSegmentId, Sweep>,
    clock_order: BTreeSet<ClockOrder>,
    segments: Vec<DerivedSegment>,
    coverage: BTreeMap<i64, i64>,
    classifier: Classifier,
}
impl Pipeline {
    pub fn new(range: QueryRange, classifier: Classifier) -> Self {
        Self {
            range,
            classifier,
            rows: Vec::new(),
            scratch: PipelineScratch::default(),
            clocks: BTreeMap::new(),
            clock_order: BTreeSet::new(),
            segments: Vec::new(),
            coverage: BTreeMap::new(),
        }
    }
    pub(super) fn classify_rows(
        &mut self,
        rows: impl IntoIterator<Item = InputRow>,
    ) -> Vec<ClassifiedInput> {
        rows.into_iter()
            .map(|input| self.classified(input))
            .collect()
    }
    pub(super) fn classified(&mut self, input: InputRow) -> ClassifiedInput {
        let web = match &input {
            InputRow::Web(row) => {
                self.scratch
                    .foregrounds
                    .get(&row.interval_id)
                    .copied()
                    .map(|foreground| {
                        let domain = self.classifier.parse_domain(&row.domain);
                        WebContext { foreground, domain }
                    })
            }
            _ => None,
        };
        let (extraction, document_identity) = match &input {
            InputRow::Foreground(row) => self
                .classifier
                .extract_input(row)
                .map_or((None, None), |(title, document)| (Some(title), document)),
            InputRow::Web(_) => (
                web.as_ref()
                    .and_then(|web| self.rows[web.foreground.0].extraction.clone()),
                None,
            ),
            _ => (None, None),
        };
        let mut staged = ClassifiedInput {
            input,
            document_identity,
            extraction,
            classification: ClassificationId::UNCLASSIFIED,
            source: CategorySource::Unclassified,
            web,
        };
        staged.classification = match &staged.input {
            InputRow::Foreground(row) => {
                self.classifier
                    .classify(row, staged.extraction.as_deref(), None)
            }
            InputRow::Annotation(annotation) => self.classifier.annotation(annotation),
            InputRow::Web(_) => staged
                .web
                .as_ref()
                .map_or(ClassificationId::UNCLASSIFIED, |web| {
                    let InputRow::Foreground(row) = &self.rows[web.foreground.0].input else {
                        unreachable!("web context references a foreground fact")
                    };
                    self.classifier.classify(
                        row,
                        staged.extraction.as_deref(),
                        web.domain.as_deref(),
                    )
                }),
            _ => ClassificationId::UNCLASSIFIED,
        };
        staged.source = self.classifier.result(staged.classification).source.clone();
        staged
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn ingest(&mut self, input: InputRow) -> Result<(), DeriveSegmentsError> {
        let row = self.classified(input);
        self.ingest_classified(row)
    }
    pub(super) fn ingest_classified(
        &mut self,
        row: ClassifiedInput,
    ) -> Result<(), DeriveSegmentsError> {
        if let InputRow::Clock(clock) = row.input {
            if clock.end_utc_ms < clock.start_utc_ms || clock.end_mono_ms < clock.start_mono_ms {
                return Err(DeriveSegmentsError::InvalidSpan);
            }
            let start = self.range.start.max(clock.start_utc_ms);
            let end = self.range.end.min(clock.end_utc_ms);
            let mut boundaries = BTreeMap::new();
            for at in [start, end].into_iter().filter(|_| start < end) {
                boundaries.insert(
                    at,
                    Boundary {
                        at,
                        entering: Vec::new(),
                        leaving: Vec::new(),
                    },
                );
            }
            if start < end {
                self.coverage
                    .entry(start)
                    .and_modify(|until| *until = (*until).max(end))
                    .or_insert(end);
            }
            self.clock_order.insert(ClockOrder {
                start: clock.start_utc_ms,
                id: clock.id,
            });
            self.clocks.insert(
                clock.id,
                Sweep {
                    clock,
                    boundaries,
                    active: BTreeSet::new(),
                    previous: None,
                },
            );
            return Ok(());
        }
        if let InputRow::Annotation(annotation) = &row.input {
            if annotation.range.end <= annotation.range.start {
                return Err(DeriveSegmentsError::InvalidSpan);
            }
            let index = self.rows.len();
            for sweep in self.clocks.values_mut() {
                let Some(coverage) = sweep.range() else {
                    continue;
                };
                let start = annotation.range.start.max(coverage.start);
                let end = annotation.range.end.min(coverage.end);
                if start < end {
                    sweep.insert(start, index, BoundaryEdge::Start);
                    sweep.insert(end, index, BoundaryEdge::End);
                }
            }
            self.scratch.annotations.push(index);
            self.rows.push(row);
            return Ok(());
        }
        if let InputRow::Web(web) = &row.input {
            let Some(context) = &row.web else {
                return Ok(());
            };
            if web.end_utc_ms < web.start_utc_ms {
                return Err(DeriveSegmentsError::InvalidSpan);
            }
            let InputRow::Foreground(foreground) = &self.rows[context.foreground.0].input else {
                unreachable!("web context references a foreground fact")
            };
            let sweep = self
                .clocks
                .get_mut(&foreground.span.segment)
                .ok_or(DeriveSegmentsError::MissingClock)?;
            let start = web
                .start_utc_ms
                .max(foreground.span.start_utc_ms)
                .max(self.range.start)
                .max(sweep.clock.start_utc_ms);
            let end = web
                .end_utc_ms
                .min(foreground.span.end_utc_ms)
                .min(self.range.end)
                .min(sweep.clock.end_utc_ms);
            if start < end {
                let index = self.rows.len();
                sweep.insert(start, index, BoundaryEdge::Start);
                sweep.insert(end, index, BoundaryEdge::End);
                self.rows.push(row);
            }
            return Ok(());
        }
        if let Some(span) = row.input.span() {
            if span.end_mono_ms < span.start_mono_ms || span.end_utc_ms < span.start_utc_ms {
                return Err(DeriveSegmentsError::InvalidSpan);
            }
            if span.end_utc_ms == span.start_utc_ms {
                return Ok(());
            }
            let sweep = self
                .clocks
                .get_mut(&span.segment)
                .ok_or(DeriveSegmentsError::MissingClock)?;
            // Resume closes every active availability row at resume UTC, beyond the old clock.
            let availability = matches!(&row.input, InputRow::Availability { .. });
            let range = if availability {
                QueryRange {
                    start: span.start_utc_ms.max(self.range.start),
                    end: span.end_utc_ms.min(self.range.end),
                }
            } else {
                QueryRange {
                    start: span
                        .start_utc_ms
                        .max(sweep.clock.start_utc_ms)
                        .max(self.range.start),
                    end: span
                        .end_utc_ms
                        .min(sweep.clock.end_utc_ms)
                        .min(self.range.end),
                }
            };
            let start = range.start;
            let end = range.end;
            if end <= start {
                return Ok(());
            }
            if availability {
                self.coverage
                    .entry(start)
                    .and_modify(|until| *until = (*until).max(end))
                    .or_insert(end);
            }
            let index = self.rows.len();
            sweep.insert(start, index, BoundaryEdge::Start);
            sweep.insert(end, index, BoundaryEdge::End);
            if let InputRow::Foreground(foreground) = &row.input {
                self.scratch
                    .foregrounds
                    .insert(foreground.span.id, ForegroundIndex(index));
            }
            self.rows.push(row);
        }
        Ok(())
    }
    pub fn finish_input(&mut self) {
        let mut at = self.range.start;
        for (&start, &end) in &self.coverage {
            if start > at {
                self.scratch.offline.push_back(QueryRange {
                    start: at,
                    end: start,
                });
            }
            at = at.max(end);
        }
        if at < self.range.end {
            self.scratch.offline.push_back(QueryRange {
                start: at,
                end: self.range.end,
            });
        }
    }
    fn offline_segment(&self, range: QueryRange) -> DerivedSegment {
        let mut segment = DerivedSegment {
            span: SpanDuration {
                start_utc_ms: range.start,
                end_utc_ms: range.end,
                duration_ms: range.end - range.start,
            },
            clock_segment_id: None,
            foreground: None,
            retained_foreground: None,
            web: None,
            classification: ClassificationId::UNCLASSIFIED,
            activity: Activity::CoreOffline,
            category_source: CategorySource::Unclassified,
            interval_id: None,
            pending_idle: None,
        };
        for &index in &self.scratch.annotations {
            let row = &self.rows[index];
            if let InputRow::Annotation(annotation) = &row.input
                && annotation.kind == quartz_protocol::annotations::AnnotationKind::OfflineActivity
                && annotation.range.start <= range.start
                && annotation.range.end >= range.end
            {
                segment.apply_offline(annotation, row.classification);
            }
        }
        segment
    }
    /// Processes a bounded number of boundaries; returns true after the last turn.
    pub fn advance(&mut self) -> bool {
        for _ in 0..QUERY_BATCH_ROWS {
            let order = self.clock_order.first().copied();
            if let Some(range) = self
                .scratch
                .offline
                .pop_front_if(|range| order.is_none_or(|clock| range.start < clock.start))
            {
                let boundary = self
                    .scratch
                    .annotations
                    .iter()
                    .filter_map(|&index| {
                        match &self.rows[index].input {
                        InputRow::Annotation(annotation)
                            if annotation.kind
                                == quartz_protocol::annotations::AnnotationKind::OfflineActivity =>
                        {
                            Some(annotation)
                        }
                        _ => None,
                    }
                    })
                    .flat_map(|annotation| [annotation.range.start, annotation.range.end])
                    .filter(|at| *at > range.start && *at < range.end)
                    .min();
                let end = boundary.unwrap_or(range.end);
                if end < range.end {
                    self.scratch.offline.push_front(QueryRange {
                        start: end,
                        end: range.end,
                    });
                }
                self.segments.push(self.offline_segment(QueryRange {
                    start: range.start,
                    end,
                }));
                continue;
            }
            let Some(order) = order else {
                return true;
            };
            let id = order.id;
            let sweep = self.clocks.get_mut(&id).expect("selected clock exists");
            let Some(entry) = sweep.boundaries.pop_first() else {
                self.clocks.remove(&id);
                self.clock_order.remove(&order);
                continue;
            };
            let boundary = entry.1;
            if let Some(start) = sweep.previous
                && boundary.at > start
            {
                self.segments
                    .push(Self::derive(&self.rows, sweep, start, boundary.at));
            }
            for index in boundary.leaving {
                sweep.active.remove(&index);
            }
            for index in boundary.entering {
                sweep.active.insert(index);
            }
            sweep.previous = Some(boundary.at);
        }
        false
    }
    fn derive(rows: &[ClassifiedInput], sweep: &Sweep, start: i64, end: i64) -> DerivedSegment {
        let mut foreground = None;
        let mut foreground_index = None;
        let mut classification = ClassificationId::UNCLASSIFIED;
        let mut idle = false;
        let mut reasons = BTreeSet::new();
        let mut gap = None;
        let mut stopped_span = None;
        let mut gap_span = None;
        let mut category_override = None;
        let mut active_override = None;
        let mut offline_activity = None;
        let mut annotated_away = None;
        for &index in &sweep.active {
            match &rows[index].input {
                InputRow::Foreground(row) => {
                    if foreground
                        .is_none_or(|old: &super::input::Foreground| old.span.id < row.span.id)
                    {
                        foreground = Some(row);
                        foreground_index = Some(ForegroundIndex(index));
                        classification = rows[index].classification;
                    }
                }
                InputRow::Availability {
                    state: Availability::Idle,
                    ..
                } => idle = true,
                InputRow::Availability {
                    state: Availability::Stopped(reason),
                    span,
                } => {
                    reasons.insert(*reason);
                    stopped_span = Some(span);
                }
                InputRow::Gap { reason, span } => {
                    gap = Some(*reason);
                    gap_span = Some(span);
                }
                InputRow::Annotation(annotation) => {
                    use quartz_protocol::annotations::AnnotationKind;
                    match annotation.kind {
                        AnnotationKind::CategoryOverride => category_override = Some(&rows[index]),
                        AnnotationKind::ActiveOverride => active_override = Some(&rows[index]),
                        AnnotationKind::OfflineActivity => offline_activity = Some(&rows[index]),
                        AnnotationKind::Note | AnnotationKind::DismissedAway => {}
                    }
                    if annotation.kind != AnnotationKind::CategoryOverride {
                        annotated_away = Some(annotation.kind);
                    }
                }
                InputRow::Clock(_) => unreachable!("clocks are not fact rows"),
                InputRow::Web(_) => {}
            }
        }
        let web = foreground.and_then(|foreground| {
            let mut matching = sweep.active.iter().copied().filter(|&index| {
                matches!(&rows[index].input, InputRow::Web(row) if row.interval_id == foreground.span.id)
            });
            let first = matching.next()?;
            matching.next().is_none().then_some(WebIndex(first))
        });
        if let Some(index) = web {
            classification = rows[index.0].classification;
        }
        let activity = if let Some(reason) = gap {
            Activity::Gap { reason }
        } else if !reasons.is_empty() {
            Activity::Stopped {
                reasons: reasons.into_iter().collect(),
            }
        } else {
            match foreground {
                Some(row) if row.capture_level() == CaptureLevel::Excluded => Activity::Excluded,
                None => Activity::NoForeground,
                Some(row) if matches!(row.kind, ForegroundKind::NoForeground) => {
                    Activity::NoForeground
                }
                Some(_) if idle => Activity::Idle,
                Some(_) => Activity::Active,
            }
        };
        let range = QueryRange { start, end };
        let outside_clock = start >= sweep.clock.end_utc_ms || end <= sweep.clock.start_utc_ms;
        // Unbiased monotonic time excludes suspension; its wall-time extension uses UTC.
        let duration_ms = if outside_clock {
            end - start
        } else if matches!(&activity, Activity::Stopped { .. }) {
            // Resume and midnight splitting can extend availability rows beyond monotonic coverage.
            sweep.clock.duration_within(range)
        } else {
            match gap_span.or_else(|| foreground.map(|row| &row.span)) {
                Some(span) => span.duration_within(range),
                None => sweep.clock.duration_within(range),
            }
        };
        let mut segment = DerivedSegment {
            span: SpanDuration {
                start_utc_ms: start,
                end_utc_ms: end,
                duration_ms,
            },
            clock_segment_id: (!outside_clock).then_some(sweep.clock.id),
            foreground: foreground_index,
            retained_foreground: foreground_index,
            web,
            classification,
            activity,
            category_source: web
                .map(|index| index.0)
                .or_else(|| foreground_index.map(|index| index.0))
                .map_or(CategorySource::Unclassified, |index| {
                    rows[index].source.clone()
                }),
            interval_id: foreground.map(|row| row.span.id),
            pending_idle: (idle && stopped_span.is_none() && annotated_away.is_none())
                .then_some(range),
        };
        if segment.activity == Activity::Idle
            && let Some(row) = active_override
            && let InputRow::Annotation(annotation) = &row.input
        {
            segment.activity = Activity::ActiveOverride(annotation.id.clone());
            if annotation.category.is_some() {
                segment.classification = row.classification;
                segment.category_source = row.source.clone();
            }
        }
        if segment.activity.is_active() {
            if let Some(row) = category_override {
                segment.classification = row.classification;
                segment.category_source = row.source.clone();
            }
        } else if matches!(
            segment.activity,
            Activity::Idle
                | Activity::Stopped { .. }
                | Activity::Gap { .. }
                | Activity::NoForeground
        ) && let Some(row) = offline_activity
            && let InputRow::Annotation(annotation) = &row.input
        {
            segment.apply_offline(annotation, row.classification);
        }
        segment
    }
    pub fn into_segments(self) -> DerivedSegments {
        DerivedSegments {
            segments: self.segments,
            facts: SegmentFacts {
                rows: self.rows,
                classifier: self.classifier,
                scratch: self.scratch,
            },
        }
    }
}
impl DerivedSegment {
    fn apply_offline(&mut self, annotation: &QueryAnnotation, classification: ClassificationId) {
        self.activity = Activity::OfflineActivity(annotation.id.clone());
        self.classification = classification;
        self.category_source = CategorySource::Annotation(annotation.id.clone());
        self.foreground = None;
        self.interval_id = None;
    }
}
#[derive(Debug)]
pub(crate) struct DayAggregation {
    pub metrics: DayMetrics,
    pub calendar: DayCalendar,
    pub ranking: Vec<ApplicationRank>,
    pub(super) documents: Vec<DocumentDuration>,
    pub websites: Vec<WebsiteRank>,
}
#[cfg(test)]
impl DayAggregation {
    pub(crate) fn new(calendar: DayCalendar, segments: &DerivedSegments) -> Self {
        let mut builder = DayAccumulator::new(calendar);
        for segment in &segments.segments {
            builder.push(segment, &segments.facts);
        }
        builder.finish()
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
enum ActiveApplication {
    Captured(Option<ApplicationId>),
    Offline(quartz_protocol::annotations::AnnotationId),
}
#[derive(Debug)]
struct PreviousActive {
    segment: Option<ClockSegmentId>,
    end: i64,
    application: ActiveApplication,
    dwell_ms: i64,
    last_dwell: Option<ActiveApplication>,
}
#[derive(Default)]
struct WebsiteTotals(BTreeMap<String, i64>);
impl std::fmt::Debug for WebsiteTotals {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WebsiteTotals")
            .field("count", &self.0.len())
            .finish()
    }
}
#[derive(Debug)]
pub(crate) struct DayAccumulator {
    calendar: DayCalendar,
    active_ms: i64,
    switches: u32,
    ranking: BTreeMap<ApplicationId, ApplicationRank>,
    documents: BTreeMap<Arc<DocumentIdentity>, DocumentDuration>,
    websites: WebsiteTotals,
    previous: Option<PreviousActive>,
    focus_ms: i64,
    distract_ms: i64,
    unclassified_ms: i64,
    focus_run_ms: i64,
    longest_focus_ms: i64,
}
impl DayAccumulator {
    pub(crate) fn new(calendar: DayCalendar) -> Self {
        Self {
            calendar,
            active_ms: 0,
            switches: 0,
            ranking: BTreeMap::new(),
            documents: BTreeMap::new(),
            websites: WebsiteTotals::default(),
            previous: None,
            focus_ms: 0,
            distract_ms: 0,
            unclassified_ms: 0,
            focus_run_ms: 0,
            longest_focus_ms: 0,
        }
    }
    pub(crate) fn push(&mut self, segment: &DerivedSegment, facts: &SegmentFacts) {
        let current = &segment.span;
        let category = facts.category(segment);
        if !segment.activity.is_active() {
            self.focus_run_ms = 0;
            // A brief no-foreground flicker is a transit: it extends the switch chain
            // instead of breaking it, so A -> flicker -> B still counts one switch.
            match self.previous.as_mut() {
                Some(previous)
                    if matches!(segment.activity, Activity::NoForeground)
                        && current.duration_ms < SWITCH_MIN_DWELL_MS
                        && previous.segment == segment.clock_segment_id
                        && previous.end == current.start_utc_ms =>
                {
                    previous.end = current.end_utc_ms;
                }
                _ => self.previous = None,
            }
            return;
        }
        if current.duration_ms == 0 {
            return;
        }
        self.active_ms += current.duration_ms;
        let adjacent = self.previous.as_ref().is_some_and(|previous| {
            previous.segment == segment.clock_segment_id && previous.end == current.start_utc_ms
        });
        match category.tendency() {
            quartz_protocol::CategoryTendency::Focus => {
                self.focus_ms += current.duration_ms;
                if !adjacent {
                    self.focus_run_ms = 0;
                }
                self.focus_run_ms += current.duration_ms;
                self.longest_focus_ms = self.longest_focus_ms.max(self.focus_run_ms);
            }
            quartz_protocol::CategoryTendency::Distraction => {
                self.distract_ms += current.duration_ms;
                self.focus_run_ms = 0;
            }
            quartz_protocol::CategoryTendency::Neutral => self.focus_run_ms = 0,
        }
        if *category == CategoryRef::Unclassified {
            self.unclassified_ms += current.duration_ms;
        }
        if let Some(app) = facts.app(segment) {
            let id = ApplicationId(app.id.0);
            self.ranking
                .entry(id)
                .or_insert_with(|| ApplicationRank {
                    app: SegmentFacts::project_app(app),
                    active_ms: 0,
                })
                .active_ms += current.duration_ms;
        }
        if let Some(identity) = facts.cached_document_identity(segment) {
            self.documents
                .entry(identity.clone())
                .or_insert_with(|| DocumentDuration {
                    identity: identity.as_ref().clone(),
                    active_ms: 0,
                })
                .active_ms += current.duration_ms;
        }
        if let Some(domain) = facts.display_domain(segment) {
            *self.websites.0.entry(domain.to_owned()).or_insert(0) += current.duration_ms;
        }
        let app = match &segment.activity {
            Activity::OfflineActivity(id) => ActiveApplication::Offline(id.clone()),
            _ => ActiveApplication::Captured(facts.app(segment).map(|app| ApplicationId(app.id.0))),
        };
        let previous = self.previous.take().filter(|_| adjacent);
        let dwell_ms = previous
            .as_ref()
            .filter(|old| old.application == app)
            .map_or(0, |old| old.dwell_ms)
            .saturating_add(current.duration_ms)
            .min(SWITCH_MIN_DWELL_MS);
        let mut last_dwell = previous.and_then(|old| old.last_dwell);
        if dwell_ms >= SWITCH_MIN_DWELL_MS && last_dwell.as_ref() != Some(&app) {
            if last_dwell.is_some() {
                self.switches += 1;
            }
            last_dwell = Some(app.clone());
        }
        self.previous = Some(PreviousActive {
            segment: segment.clock_segment_id,
            end: current.end_utc_ms,
            application: app,
            dwell_ms,
            last_dwell,
        });
        for hour in &mut self.calendar.hours {
            let range = QueryRange {
                start: current.start_utc_ms.max(hour.start_utc_ms),
                end: current.end_utc_ms.min(hour.end_utc_ms),
            };
            if range.end > range.start {
                let duration_ms = segment.duration_within(range);
                match hour
                    .categories
                    .iter_mut()
                    .find(|bucket| bucket.category == *category)
                {
                    Some(bucket) => bucket.duration_ms += duration_ms,
                    None => hour
                        .categories
                        .push(quartz_protocol::query::CategoryDuration {
                            category: category.clone(),
                            duration_ms,
                        }),
                }
            }
        }
    }
    fn ratio(&self, duration_ms: i64) -> f64 {
        use num_traits::ToPrimitive;
        if self.active_ms == 0 {
            0.0
        } else {
            duration_ms.to_f64().expect("duration fits f64")
                / self.active_ms.to_f64().expect("active duration fits f64")
        }
    }
    pub(crate) fn finish(self) -> DayAggregation {
        let focus_ratio = self.ratio(self.focus_ms);
        let distract_ratio = self.ratio(self.distract_ms);
        let mut ranking: Vec<_> = self.ranking.into_values().collect();
        ranking.sort_by(|left, right| {
            right
                .active_ms
                .cmp(&left.active_ms)
                .then(left.app.id.cmp(&right.app.id))
        });
        let mut documents: Vec<_> = self.documents.into_values().collect();
        documents.sort_by(|left, right| {
            right
                .active_ms
                .cmp(&left.active_ms)
                .then(left.identity.cmp(&right.identity))
        });
        let mut websites: Vec<_> = self
            .websites
            .0
            .into_iter()
            .filter(|(_, active_ms)| *active_ms > 0)
            .map(|(domain, active_ms)| WebsiteRank { domain, active_ms })
            .collect();
        websites.sort_by(|left, right| {
            right
                .active_ms
                .cmp(&left.active_ms)
                .then_with(|| left.domain.cmp(&right.domain))
        });
        DayAggregation {
            documents,
            websites,
            metrics: DayMetrics {
                active_ms: self.active_ms,
                focus_ratio,
                distract_ratio,
                unclassified_ms: self.unclassified_ms,
                longest_focus_ms: self.longest_focus_ms,
                switches_per_hour: if self.active_ms == 0 {
                    0.0
                } else {
                    f64::from(self.switches) * HOUR_MS
                        / num_traits::ToPrimitive::to_f64(&self.active_ms)
                            .expect("i64 duration fits f64")
                },
            },
            calendar: self.calendar,
            ranking,
        }
    }
}

#[derive(Debug, Default)]
pub struct TimelineProjection {
    segments: Vec<TimelineSegment>,
    last_identity: Option<DocumentIdentity>,
    last_title: Option<String>,
}
#[cfg(test)]
std::thread_local! { pub(super) static PROJECTED_SEGMENTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
impl TimelineProjection {
    pub fn project(
        segment: &DerivedSegment,
        facts: &SegmentFacts,
        detail: TimelineDetail,
    ) -> TimelineSegment {
        #[cfg(test)]
        PROJECTED_SEGMENTS.update(|count| count + 1);
        TimelineSegment {
            domain: (detail != TimelineDetail::Category)
                .then(|| facts.display_domain(segment))
                .flatten()
                .map(str::to_owned),
            extraction: (detail != TimelineDetail::Category).then(|| facts.extraction(segment)),
            document_ref: None,
            start_utc_ms: segment.span.start_utc_ms,
            end_utc_ms: segment.span.end_utc_ms,
            duration_ms: segment.span.duration_ms,
            clock_segment_id: segment
                .clock_segment_id
                .map(|id| quartz_protocol::query::ClockSegmentId(id.0)),
            activity: match &segment.activity {
                Activity::Active => quartz_protocol::query::Activity::Active,
                Activity::ActiveOverride(annotation) => {
                    quartz_protocol::query::Activity::ActiveOverride {
                        annotation: annotation.clone(),
                    }
                }
                Activity::OfflineActivity(annotation) => {
                    quartz_protocol::query::Activity::OfflineActivity {
                        annotation: annotation.clone(),
                    }
                }
                Activity::Idle => quartz_protocol::query::Activity::Idle,
                Activity::NoForeground => quartz_protocol::query::Activity::NoForeground,
                Activity::Excluded => quartz_protocol::query::Activity::Excluded,
                Activity::CoreOffline => quartz_protocol::query::Activity::Stopped {
                    reasons: vec![QueryStopReason::CoreOffline],
                },
                Activity::Stopped { reasons } => quartz_protocol::query::Activity::Stopped {
                    reasons: reasons
                        .iter()
                        .map(|reason| match reason {
                            StopReason::Locked => QueryStopReason::Locked,
                            StopReason::Disconnected => QueryStopReason::Disconnected,
                            StopReason::Suspended => QueryStopReason::Suspended,
                            StopReason::Paused => QueryStopReason::Paused,
                        })
                        .collect(),
                },
                Activity::Gap { reason } => quartz_protocol::query::Activity::Gap {
                    reason: match reason {
                        GapReason::EventOverload => {
                            quartz_protocol::query::QueryGapReason::EventOverload
                        }
                        GapReason::WriteQueueOverload => {
                            quartz_protocol::query::QueryGapReason::WriteQueueOverload
                        }
                        GapReason::DatabaseError => {
                            quartz_protocol::query::QueryGapReason::DatabaseError
                        }
                    },
                },
            },
            category: facts.category(segment).clone(),
            category_source: match &segment.category_source {
                CategorySource::Unclassified => {
                    quartz_protocol::query::CategorySource::Unclassified
                }
                CategorySource::Annotation(annotation) => {
                    quartz_protocol::query::CategorySource::Annotation {
                        annotation: annotation.clone(),
                    }
                }
                CategorySource::Rule(rule) => quartz_protocol::query::CategorySource::Rule {
                    rule: rule
                        .as_str()
                        .parse()
                        .expect("domain revision satisfies wire grammar"),
                },
            },
            app: if detail == TimelineDetail::Category {
                None
            } else {
                facts.app(segment).map(SegmentFacts::project_app)
            },
            window_instance: if detail != TimelineDetail::Category
                && matches!(
                    segment.activity,
                    Activity::Active | Activity::ActiveOverride(_)
                ) {
                facts
                    .foreground(segment)
                    .and_then(Foreground::visible_window_instance)
                    .map(|id| {
                        quartz_protocol::query::WindowInstanceRef::from_stored_id(
                            quartz_protocol::facts::WindowInstanceId(id.0),
                        )
                    })
            } else {
                None
            },
            title: if detail == TimelineDetail::Raw {
                facts
                    .foreground(segment)
                    .and_then(|row| row.visible_title())
                    .map(str::to_owned)
            } else {
                None
            },
        }
    }
    pub(crate) fn push(
        &mut self,
        segment: &DerivedSegment,
        facts: &SegmentFacts,
        detail: TimelineDetail,
        pixel_ms: u64,
    ) {
        self.push_projected(
            Self::project(segment, facts, detail),
            segment,
            facts,
            detail,
            pixel_ms,
        );
    }
    fn push_projected(
        &mut self,
        current: TimelineSegment,
        segment: &DerivedSegment,
        facts: &SegmentFacts,
        detail: TimelineDetail,
        pixel_ms: u64,
    ) {
        let identity = DocumentIdentity::from_segment(&current);
        let raw_title = facts
            .foreground(segment)
            .and_then(Foreground::visible_title);
        let same_identity = self.last_identity == identity;
        let same_title = self.last_title.as_deref() == raw_title;
        self.last_identity = identity;
        self.last_title = raw_title.map(str::to_owned);
        if let Some(last) = self.segments.last_mut()
            && last.end_utc_ms == current.start_utc_ms
            && last.clock_segment_id == current.clock_segment_id
            && last.activity == current.activity
            && last.category.id() == current.category.id()
            && (last.category_source == current.category_source
                || (detail == TimelineDetail::Category
                    && !matches!(
                        last.category_source,
                        quartz_protocol::query::CategorySource::Annotation { .. }
                    )
                    && !matches!(
                        current.category_source,
                        quartz_protocol::query::CategorySource::Annotation { .. }
                    )))
            && last.domain == current.domain
            && last.app == current.app
            && last.window_instance == current.window_instance
            && (detail == TimelineDetail::Category || same_identity)
            && (detail != TimelineDetail::Raw
                || (same_title && last.extraction == current.extraction))
            && (detail != TimelineDetail::App || self.last_identity.is_some() || same_title)
            && ((detail == TimelineDetail::App
                && current.window_instance.is_some()
                && self.last_identity.is_some())
                || u64::try_from(current.end_utc_ms - last.start_utc_ms)
                    .is_ok_and(|width| width < pixel_ms))
        {
            if last.category_source != current.category_source {
                last.category_source = quartz_protocol::query::CategorySource::Mixed;
            }
            last.extraction = current.extraction;
            last.end_utc_ms = current.end_utc_ms;
            last.duration_ms = last
                .duration_ms
                .checked_add(current.duration_ms)
                .expect("adjacent slices stay within one clock segment");
            return;
        }
        self.segments.push(current);
    }
    pub(crate) fn into_segments(self) -> Vec<TimelineSegment> {
        self.segments
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_day_reuses_allocations_and_releases_previous_facts() {
        let mut pipeline = Pipeline::new(
            QueryRange { start: 0, end: 10 },
            crate::query::tests::classifier(&[]),
        );
        pipeline
            .ingest(InputRow::Clock(ClockSegment {
                id: ClockSegmentId(1),
                start_utc_ms: 0,
                end_utc_ms: 10,
                start_mono_ms: 0,
                end_mono_ms: 10,
            }))
            .expect("clock");
        pipeline
            .ingest(crate::query::tests::classified_window(
                1,
                0,
                10,
                "editor.exe",
            ))
            .expect("foreground");
        pipeline.finish_input();
        while !pipeline.advance() {}
        let rows_capacity = pipeline.rows.capacity();
        let segments_capacity = pipeline.segments.capacity();
        let foreground_capacity = pipeline.scratch.foregrounds.capacity();
        let witness = Arc::downgrade(
            pipeline.rows[0]
                .document_identity
                .as_ref()
                .expect("document"),
        );
        let derived = pipeline.into_segments();
        let mut next = derived
            .facts
            .into_pipeline(QueryRange { start: 10, end: 20 }, derived.segments);
        assert!(witness.upgrade().is_none());
        assert!(next.rows.is_empty());
        assert!(next.segments.is_empty());
        assert!(next.scratch.foregrounds.is_empty());
        assert_eq!(next.rows.capacity(), rows_capacity);
        assert_eq!(next.segments.capacity(), segments_capacity);
        assert_eq!(next.scratch.foregrounds.capacity(), foreground_capacity);
        next.finish_input();
        while !next.advance() {}
        let next = next.into_segments();
        assert_eq!(next.segments.len(), 1);
        assert!(matches!(next.segments[0].activity, Activity::CoreOffline));
    }
}
