//! Clock boundaries and resumable segment derivation.

use super::{
    DeriveSegmentsError, QUERY_BATCH_ROWS,
    arena::{
        self, Activity, CategorySource, ClassifiedInput, DerivedSegment, DerivedSegments,
        ForegroundIndex, PipelineScratch, RowIndex, SegmentFacts, WebContext, WebIndex,
    },
};
use crate::query::{
    classification::{ClassificationId, Classifier},
    input::{Availability, CaptureLevel, ClockSegment, ForegroundKind, InputRow, QueryRange},
};
use quartz_domain::facts::{ClockSegmentId, SpanDuration};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(test)]
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ClockOrder {
    start: i64,
    id: ClockSegmentId,
}

#[derive(Debug)]
enum BoundaryEdge {
    Start,
    End,
}
#[derive(Debug)]
struct Boundary {
    at: i64,
    entering: Vec<RowIndex>,
    leaving: Vec<RowIndex>,
}
#[derive(Debug)]
struct Sweep {
    clock: ClockSegment,
    boundaries: BTreeMap<i64, Boundary>,
    active: BTreeSet<RowIndex>,
    previous: Option<i64>,
}
impl Sweep {
    fn range(&self) -> Option<QueryRange> {
        Some(QueryRange {
            start: *self.boundaries.first_key_value()?.0,
            end: *self.boundaries.last_key_value()?.0,
        })
    }
    fn insert(&mut self, at: i64, row: RowIndex, edge: BoundaryEdge) {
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
    pub(super) fn with_buffers(
        range: QueryRange,
        classifier: Classifier,
        rows: Vec<ClassifiedInput>,
        scratch: PipelineScratch,
        segments: Vec<DerivedSegment>,
    ) -> Self {
        Self {
            rows,
            scratch,
            segments,
            ..Self::new(range, classifier)
        }
    }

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
    pub(in crate::query) fn classify_rows(
        &mut self,
        rows: impl IntoIterator<Item = InputRow>,
    ) -> Vec<ClassifiedInput> {
        rows.into_iter()
            .map(|input| self.classified(input))
            .collect()
    }
    pub(in crate::query) fn classified(&mut self, input: InputRow) -> ClassifiedInput {
        let web = match &input {
            InputRow::Web(row) => {
                self.scratch
                    .foregrounds
                    .get(&row.interval_id)
                    .copied()
                    .map(|foreground| {
                        let parsed = self.classifier.parse_web_host(&row.domain);
                        WebContext {
                            foreground,
                            domain: parsed.domain,
                            web_kind: parsed.web_kind,
                        }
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
                    .and_then(|web| arena::fact(&self.rows, web.foreground.0).extraction.clone()),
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
                    .classify_with_web(row, staged.extraction.as_deref(), None, None)
            }
            InputRow::Annotation(annotation) => self.classifier.annotation(annotation),
            InputRow::Web(_) => staged
                .web
                .as_ref()
                .map_or(ClassificationId::UNCLASSIFIED, |web| {
                    let Some(row) = arena::fact(&self.rows, web.foreground.0).foreground() else {
                        return ClassificationId::UNCLASSIFIED;
                    };
                    self.classifier.classify_with_web(
                        row,
                        staged.extraction.as_deref(),
                        web.domain.as_deref(),
                        web.web_kind,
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
    pub(in crate::query) fn ingest_classified(
        &mut self,
        row: ClassifiedInput,
    ) -> Result<(), DeriveSegmentsError> {
        match &row.input {
            InputRow::Clock(clock) => return self.ingest_clock(clock.clone()),
            InputRow::Annotation(_) => return self.ingest_annotation(row),
            InputRow::Web(_) => return self.ingest_web(row),
            _ => {}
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
            let index = RowIndex(self.rows.len());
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
    fn ingest_clock(&mut self, clock: ClockSegment) -> Result<(), DeriveSegmentsError> {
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
        Ok(())
    }
    fn ingest_annotation(&mut self, row: ClassifiedInput) -> Result<(), DeriveSegmentsError> {
        let InputRow::Annotation(annotation) = &row.input else {
            return Err(DeriveSegmentsError::InvalidSpan);
        };
        if annotation.range.end <= annotation.range.start {
            return Err(DeriveSegmentsError::InvalidSpan);
        }
        let index = RowIndex(self.rows.len());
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
        Ok(())
    }
    fn ingest_web(&mut self, row: ClassifiedInput) -> Result<(), DeriveSegmentsError> {
        let InputRow::Web(web) = &row.input else {
            return Err(DeriveSegmentsError::InvalidSpan);
        };
        let Some(context) = &row.web else {
            return Ok(());
        };
        if web.end_utc_ms < web.start_utc_ms {
            return Err(DeriveSegmentsError::InvalidSpan);
        }
        let foreground = arena::fact(&self.rows, context.foreground.0)
            .foreground()
            .ok_or(DeriveSegmentsError::InvalidSpan)?;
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
            let index = RowIndex(self.rows.len());
            sweep.insert(start, index, BoundaryEdge::Start);
            sweep.insert(end, index, BoundaryEdge::End);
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
            let row = arena::fact(&self.rows, index);
            if let InputRow::Annotation(annotation) = &row.input
                && annotation.kind == quartz_schema::annotations::AnnotationKind::OfflineActivity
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
                    .filter_map(|&index| match &arena::fact(&self.rows, index).input {
                        InputRow::Annotation(annotation)
                            if annotation.kind
                                == quartz_schema::annotations::AnnotationKind::OfflineActivity =>
                        {
                            Some(annotation)
                        }
                        _ => None,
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
        let ActiveFacts {
            foreground,
            foreground_index,
            mut classification,
            idle,
            reasons,
            gap,
            stopped_span,
            gap_span,
            category_override,
            active_override,
            offline_activity,
            annotated_away,
        } = ActiveFacts::collect(rows, &sweep.active);
        let web = foreground.and_then(|foreground| {
            let mut matching = sweep.active.iter().copied().filter(|&index| {
                matches!(&arena::fact(rows, index).input, InputRow::Web(row) if row.interval_id == foreground.span.id)
            });
            let first = matching.next()?;
            matching.next().is_none().then_some(WebIndex(first))
        });
        if let Some(index) = web {
            classification = arena::fact(rows, index.0).classification;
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
        let duration_ms = Self::duration_within(
            sweep,
            range,
            &activity,
            outside_clock,
            gap_span.or_else(|| foreground.map(|row| &row.span)),
        );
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
                    arena::fact(rows, index).source.clone()
                }),
            interval_id: foreground.map(|row| row.span.id),
            pending_idle: (idle && stopped_span.is_none() && annotated_away.is_none())
                .then_some(range),
        };
        segment.apply_annotations(active_override, category_override, offline_activity);
        segment
    }
    fn duration_within(
        sweep: &Sweep,
        range: QueryRange,
        activity: &Activity,
        outside_clock: bool,
        span: Option<&quartz_domain::facts::FactSpan>,
    ) -> i64 {
        let QueryRange { start, end } = range;
        if outside_clock {
            end - start
        } else if matches!(&activity, Activity::Stopped { .. }) {
            // Resume and midnight splitting can extend availability rows beyond monotonic coverage.
            sweep.clock.duration_within(range)
        } else {
            match span {
                Some(span) => span.duration_within(range),
                None => sweep.clock.duration_within(range),
            }
        }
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
    fn apply_annotations(
        &mut self,
        active_override: Option<&ClassifiedInput>,
        category_override: Option<&ClassifiedInput>,
        offline_activity: Option<&ClassifiedInput>,
    ) {
        if self.activity == Activity::Idle
            && let Some(row) = active_override
            && let InputRow::Annotation(annotation) = &row.input
        {
            self.activity = Activity::ActiveOverride(annotation.id.clone());
            if annotation.category.is_some() {
                self.classification = row.classification;
                self.category_source = row.source.clone();
            }
        }
        if self.activity.is_active() {
            if let Some(row) = category_override {
                self.classification = row.classification;
                self.category_source = row.source.clone();
            }
        } else if matches!(
            self.activity,
            Activity::Idle
                | Activity::Stopped { .. }
                | Activity::Gap { .. }
                | Activity::NoForeground
        ) && let Some(row) = offline_activity
            && let InputRow::Annotation(annotation) = &row.input
        {
            self.apply_offline(annotation, row.classification);
        }
    }
}

#[derive(Debug)]
struct ActiveFacts<'a> {
    foreground: Option<&'a crate::query::input::Foreground>,
    foreground_index: Option<ForegroundIndex>,
    classification: ClassificationId,
    idle: bool,
    reasons: BTreeSet<quartz_domain::capture::StopReason>,
    gap: Option<quartz_domain::capture::GapReason>,
    stopped_span: Option<&'a quartz_domain::facts::FactSpan>,
    gap_span: Option<&'a quartz_domain::facts::FactSpan>,
    category_override: Option<&'a ClassifiedInput>,
    active_override: Option<&'a ClassifiedInput>,
    offline_activity: Option<&'a ClassifiedInput>,
    annotated_away: Option<quartz_schema::annotations::AnnotationKind>,
}
impl<'a> ActiveFacts<'a> {
    fn collect(rows: &'a [ClassifiedInput], indices: &BTreeSet<RowIndex>) -> Self {
        let mut active = Self {
            foreground: None,
            foreground_index: None,
            classification: ClassificationId::UNCLASSIFIED,
            idle: false,
            reasons: BTreeSet::new(),
            gap: None,
            stopped_span: None,
            gap_span: None,
            category_override: None,
            active_override: None,
            offline_activity: None,
            annotated_away: None,
        };
        for &index in indices {
            let fact = arena::fact(rows, index);
            match &fact.input {
                InputRow::Foreground(row) => {
                    if active
                        .foreground
                        .is_none_or(|old: &crate::query::input::Foreground| {
                            old.span.id < row.span.id
                        })
                    {
                        active.foreground = Some(row);
                        active.foreground_index = Some(ForegroundIndex(index));
                        active.classification = fact.classification;
                    }
                }
                InputRow::Availability {
                    state: Availability::Idle,
                    ..
                } => active.idle = true,
                InputRow::Availability {
                    state: Availability::Stopped(reason),
                    span,
                } => {
                    active.reasons.insert(*reason);
                    active.stopped_span = Some(span);
                }
                InputRow::Gap { reason, span } => {
                    active.gap = Some(*reason);
                    active.gap_span = Some(span);
                }
                InputRow::Annotation(annotation) => {
                    use quartz_schema::annotations::AnnotationKind;
                    match annotation.kind {
                        AnnotationKind::CategoryOverride => active.category_override = Some(fact),
                        AnnotationKind::ActiveOverride => active.active_override = Some(fact),
                        AnnotationKind::OfflineActivity => active.offline_activity = Some(fact),
                        AnnotationKind::Note | AnnotationKind::DismissedAway => {}
                    }
                    if annotation.kind != AnnotationKind::CategoryOverride {
                        active.annotated_away = Some(annotation.kind);
                    }
                }
                InputRow::Clock(_) | InputRow::Web(_) => {}
            }
        }
        active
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
            arena::fact(&pipeline.rows, RowIndex(0))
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
        assert!(matches!(
            next.segments.as_slice(),
            [DerivedSegment {
                activity: Activity::CoreOffline,
                ..
            }]
        ));
    }
}
