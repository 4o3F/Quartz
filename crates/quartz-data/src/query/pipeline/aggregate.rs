//! Daily metrics, dwell tracking, and ranked totals.

#[cfg(test)]
use super::arena::DerivedSegments;
use super::arena::{Activity, DerivedSegment, SegmentFacts};
use crate::query::{
    calendar::DayCalendar,
    classification::QueryCategoryRef,
    documents::{DocumentDuration, DocumentIdentity},
    input::QueryRange,
};
use quartz_domain::facts::ClockSegmentId;
use quartz_schema::query::{ApplicationId, ApplicationRank, CategoryRef, DayMetrics, WebsiteRank};
use std::{collections::BTreeMap, sync::Arc};
const HOUR_MS: f64 = 3_600_000.0;
const SWITCH_MIN_DWELL_MS: i64 = 2_000;

#[derive(Debug)]
pub(crate) struct DayAggregation {
    pub metrics: DayMetrics,
    pub calendar: DayCalendar,
    pub ranking: Vec<ApplicationRank>,
    pub(in crate::query) documents: Vec<DocumentDuration>,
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
    Offline(quartz_schema::annotations::AnnotationId),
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
        self.push_category(current.duration_ms, category, adjacent);
        self.push_rankings(segment, facts);
        self.push_switch(segment, facts, adjacent);
        self.push_hours(segment, category);
    }
    fn push_category(&mut self, duration_ms: i64, category: &CategoryRef, adjacent: bool) {
        match category.tendency() {
            quartz_schema::CategoryTendency::Focus => {
                self.focus_ms += duration_ms;
                if !adjacent {
                    self.focus_run_ms = 0;
                }
                self.focus_run_ms += duration_ms;
                self.longest_focus_ms = self.longest_focus_ms.max(self.focus_run_ms);
            }
            quartz_schema::CategoryTendency::Distraction => {
                self.distract_ms += duration_ms;
                self.focus_run_ms = 0;
            }
            quartz_schema::CategoryTendency::Neutral => self.focus_run_ms = 0,
        }
        if *category == CategoryRef::Unclassified {
            self.unclassified_ms += duration_ms;
        }
    }
    fn push_rankings(&mut self, segment: &DerivedSegment, facts: &SegmentFacts) {
        let current = &segment.span;
        if let Some(app) = facts.app(segment) {
            let id = app.id;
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
    }
    fn push_switch(&mut self, segment: &DerivedSegment, facts: &SegmentFacts, adjacent: bool) {
        let current = &segment.span;
        let app = match &segment.activity {
            Activity::OfflineActivity(id) => ActiveApplication::Offline(id.clone()),
            _ => ActiveApplication::Captured(facts.app(segment).map(|app| app.id)),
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
    }
    fn push_hours(&mut self, segment: &DerivedSegment, category: &CategoryRef) {
        let current = &segment.span;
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
                        .push(quartz_schema::query::CategoryDuration {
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
