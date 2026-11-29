//! Read-only detail projections over the shared classified snapshot slices.

use super::{
    RunQueryError,
    calendar::{DayCalendar, DayStartOffset},
    documents::DocumentIdentity,
    input::QueryRange,
    pipeline::{DerivedSegment, SegmentFacts, TimelineProjection},
};
use quartz_protocol::{
    ApplicationId, ClassificationRuleId, ENTITY_DETAIL_DAYS, ENTITY_DETAIL_MAX_EXTRACTION,
    ENTITY_DETAIL_MAX_RULES, ENTITY_DETAIL_TOP_TITLES, EntityClassificationRule,
    EntityDailyDuration, EntityTitleDuration, LocalDate, QueryEntityDetailResponse,
    QuerySegmentDetailRequest, QueryVersions, TimelineDetail, TimelineSegment,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
struct EntityDay {
    range: QueryRange,
    daily: EntityDailyDuration,
}
#[derive(Debug)]
pub(super) struct EntityCalendar {
    days: Vec<EntityDay>,
    pub(super) range: QueryRange,
}
impl EntityCalendar {
    pub(super) fn in_zone(
        date: LocalDate,
        offset: DayStartOffset,
        zone: jiff::tz::TimeZone,
    ) -> Result<Self, RunQueryError> {
        let mut dates = vec![date];
        while dates.len() < ENTITY_DETAIL_DAYS {
            dates.push(dates.last().expect("ending date").yesterday()?);
        }
        let mut days = Vec::with_capacity(ENTITY_DETAIL_DAYS);
        for local_date in dates.into_iter().rev() {
            let range = DayCalendar::range_in_zone(local_date, offset, zone.clone())?;
            days.push(EntityDay {
                range,
                daily: EntityDailyDuration {
                    local_date,
                    active_ms: 0,
                },
            });
        }
        Ok(Self {
            range: QueryRange {
                start: days.first().expect("seven days").range.start,
                end: days.last().expect("seven days").range.end,
            },
            days,
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct SegmentDetailProjection {
    intervals: Vec<TimelineSegment>,
    evidence: Vec<quartz_protocol::SelfregEvidenceSegment>,
}
impl SegmentDetailProjection {
    pub(super) fn push(
        &mut self,
        segment: &DerivedSegment,
        facts: &SegmentFacts,
        request: &QuerySegmentDetailRequest,
        web: &[crate::store::query::WebInterval],
    ) {
        let interval = TimelineProjection::project(segment, facts, TimelineDetail::Raw);
        if request
            .app
            .is_some_and(|id| interval.app.as_ref().is_none_or(|app| app.id != id))
            || request
                .window_instance
                .is_some_and(|id| interval.window_instance != Some(id))
        {
            return;
        }
        if let Some(id) = segment.interval_id.and_then(|id| u64::try_from(id.0).ok()) {
            let application = interval
                .app
                .as_ref()
                .and_then(|_| facts.app(segment))
                .map(|a| a.identity_key.clone())
                .filter(|key| key.len() <= 4096);
            let rows = web
                .iter()
                .filter(|row| {
                    Some(row.interval_id) == segment.interval_id
                        && row.start_utc_ms < interval.end_utc_ms
                        && row.end_utc_ms > interval.start_utc_ms
                })
                .collect::<Vec<_>>();
            let mut edges = BTreeSet::from([interval.start_utc_ms, interval.end_utc_ms]);
            for row in &rows {
                edges.insert(row.start_utc_ms.max(interval.start_utc_ms));
                edges.insert(row.end_utc_ms.min(interval.end_utc_ms));
            }
            for pair in edges.into_iter().collect::<Vec<_>>().windows(2) {
                if self.evidence.len() >= 129 {
                    break;
                }
                self.evidence.push(quartz_protocol::SelfregEvidenceSegment {
                    fact_id: id,
                    start_utc_ms: pair[0],
                    end_utc_ms: pair[1],
                    application_identity: application.clone(),
                    domain: interval
                        .app
                        .as_ref()
                        .and_then(|_| {
                            rows.iter().find(|row| {
                                row.start_utc_ms <= pair[0] && row.end_utc_ms >= pair[1]
                            })
                        })
                        .map(|row| row.domain.clone()),
                });
            }
        }
        self.intervals.push(interval);
    }
    pub(super) fn finish(
        self,
    ) -> (
        Vec<TimelineSegment>,
        Vec<quartz_protocol::SelfregEvidenceSegment>,
    ) {
        (self.intervals, self.evidence)
    }
}

#[derive(Debug, Clone)]
pub(super) enum EntitySelection {
    App { id: ApplicationId },
    Document { identity: DocumentIdentity },
}
impl EntitySelection {
    fn matches(&self, segment: &DerivedSegment, facts: &SegmentFacts) -> bool {
        match self {
            Self::App { id } => facts.app(segment).is_some_and(|app| app.id.0 == id.0),
            Self::Document { identity } => facts.matches_document(segment, identity),
        }
    }
}
#[derive(Debug)]
pub(super) struct EntityDetailAccumulator {
    entity: EntitySelection,
    extraction: BTreeSet<quartz_protocol::EntityExtractionProvenance>,
    calendar: EntityCalendar,
    completed_days: u32,
    titles: BTreeMap<String, EntityTitleDuration>,
    rules: BTreeMap<ClassificationRuleId, EntityClassificationRule>,
}
impl EntityDetailAccumulator {
    pub(super) fn new(entity: EntitySelection, calendar: EntityCalendar) -> Self {
        Self {
            entity,
            extraction: BTreeSet::new(),
            calendar,
            completed_days: 0,
            titles: BTreeMap::new(),
            rules: BTreeMap::new(),
        }
    }
    pub(super) fn completed_days(&self) -> u32 {
        self.completed_days
    }
    pub(super) fn total_days(&self) -> u32 {
        u32::try_from(self.calendar.days.len()).expect("entity detail day count fits in u32")
    }
    pub(super) fn push(&mut self, segment: &DerivedSegment, facts: &SegmentFacts) {
        let passed = self
            .calendar
            .days
            .partition_point(|day| day.range.end <= segment.span.start_utc_ms);
        let passed = u32::try_from(passed).expect("entity detail day count fits in u32");
        self.completed_days = self.completed_days.max(passed);
        if !segment.activity.is_active()
            || segment.span.duration_ms == 0
            || !self.entity.matches(segment, facts)
        {
            return;
        }
        let interval = TimelineProjection::project(segment, facts, TimelineDetail::Raw);
        for day in &mut self.calendar.days {
            let range = QueryRange {
                start: interval.start_utc_ms.max(day.range.start),
                end: interval.end_utc_ms.min(day.range.end),
            };
            if range.start < range.end {
                day.daily.active_ms += facts.captured_duration_within(segment, range);
            }
        }
        if matches!(self.entity, EntitySelection::Document { .. })
            && let Some(extraction) = &interval.extraction
            && let Some(status) = extraction.status
        {
            self.extraction
                .insert(quartz_protocol::EntityExtractionProvenance {
                    extractor_rule: extraction.extractor_rule.clone(),
                    status,
                });
        }
        if let Some(title) = interval.title {
            self.titles
                .entry(title.clone())
                .or_insert(EntityTitleDuration {
                    title,
                    duration_ms: 0,
                })
                .duration_ms += interval.duration_ms;
        }
        if let Some(rule) = facts.rule_details(segment) {
            self.rules.entry(rule.rule.clone()).or_insert(rule);
        }
    }
    pub(super) fn finish(self, versions: QueryVersions) -> QueryEntityDetailResponse {
        let mut titles: Vec<_> = self.titles.into_values().collect();
        titles.sort_by(|left, right| {
            right
                .duration_ms
                .cmp(&left.duration_ms)
                .then(left.title.cmp(&right.title))
        });
        titles.truncate(ENTITY_DETAIL_TOP_TITLES);
        let mut truncated = false;
        let mut rules: Vec<_> = self.rules.into_values().collect();
        if rules.len() > ENTITY_DETAIL_MAX_RULES {
            rules.truncate(ENTITY_DETAIL_MAX_RULES);
            truncated = true;
        }
        let mut extraction: Vec<_> = self.extraction.into_iter().collect();
        if extraction.len() > ENTITY_DETAIL_MAX_EXTRACTION {
            extraction.truncate(ENTITY_DETAIL_MAX_EXTRACTION);
            truncated = true;
        }
        QueryEntityDetailResponse {
            daily: self
                .calendar
                .days
                .into_iter()
                .map(|day| day.daily)
                .collect(),
            titles,
            rules,
            extraction,
            versions,
            truncated,
        }
    }
}
