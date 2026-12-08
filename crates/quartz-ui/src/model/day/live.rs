//! Protocol projections retain core day aggregates and application identities.
#[cfg(feature = "preview")]
mod preview;

use super::{Day, DaySource, Derived};
use crate::{
    model::{
        AppId, AppInfo, AwayLabel, Category, CategoryId, ClassificationSource, ClockAnomaly,
        DaySummary, DocumentId, DocumentMeta, Glyph, HourlyBar, MainBlock, RankLabel, RankRow,
        Segment, SegmentId, Share, StateBlock, StateKind, TimeOfDay, TimeSpan,
        summary::CategoryTotal,
    },
    request::{DayData, UtcRange},
};
use jiff::civil::Date;
use num_traits::ToPrimitive as _;
use quartz_schema::{self as wire, query::CategoryRef};
use std::{collections::BTreeMap, time::Duration};

#[derive(Debug, Clone, PartialEq, Eq, snafu::Snafu)]
#[snafu(display("could not map the core day response"))]
pub(crate) struct BuildLiveDayError;
/// Protocol document identity and visible attribution retained for the live details sidebar.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LiveDocumentInfo {
    pub(crate) document_ref: wire::query::DocumentRef,
    pub(crate) label: RankLabel,
    pub(crate) project: Option<String>,
    pub(crate) profile: Option<String>,
    pub(crate) app_name: Option<String>,
    pub(crate) app_exe: Option<String>,
}
impl std::fmt::Debug for LiveDocumentInfo {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveDocumentInfo")
            .field("document_ref", &self.document_ref)
            .field("hidden", &matches!(self.label, RankLabel::HiddenDocument))
            .field("has_project", &self.project.is_some())
            .field("has_profile", &self.profile.is_some())
            .field("has_app_name", &self.app_name.is_some())
            .finish()
    }
}
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LiveDay {
    pub(super) apps_ranking: Vec<RankRow>,
    pub(super) documents_ranking: Vec<RankRow>,
    pub(super) websites_ranking: Vec<RankRow>,
    pub(super) ranking_truncated: bool,
    pub(super) timeline_truncated: bool,
    app_ids: BTreeMap<AppId, wire::query::ApplicationId>,
    documents: BTreeMap<DocumentId, LiveDocumentInfo>,
    reference_range: Option<wire::query::ReferenceRange>,
    bounds: UtcRange,
    pending: Vec<PendingAwaySpan>,
    switches_per_hour: u64,
    zone: jiff::tz::TimeZone,
}
/// A validated pending interval in the model's elapsed day coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PendingAwaySpan {
    pub(crate) span: TimeSpan,
    pub(crate) duration: Duration,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CategoryKey {
    Unclassified,
    Classified(wire::query::CategoryId),
}
struct Mapping {
    categories: Vec<Category>,
    category_ids: BTreeMap<CategoryKey, CategoryId>,
    apps: Vec<AppInfo>,
    app_ids: BTreeMap<wire::query::ApplicationId, AppId>,
    bounds: UtcRange,
}
impl Mapping {
    fn duration(value: i64) -> Result<Duration, BuildLiveDayError> {
        Ok(Duration::from_millis(
            u64::try_from(value).map_err(|_| BuildLiveDayError)?,
        ))
    }
    fn category(&mut self, value: &CategoryRef) -> Result<CategoryId, BuildLiveDayError> {
        let key = match value {
            CategoryRef::Unclassified => CategoryKey::Unclassified,
            CategoryRef::Classified { category } => CategoryKey::Classified(category.id),
        };
        if let Some(id) = self.category_ids.get(&key) {
            return Ok(*id);
        }
        let id =
            CategoryId::new(u16::try_from(self.categories.len()).map_err(|_| BuildLiveDayError)?);
        let category = match value {
            CategoryRef::Unclassified => Category::uncategorized(id),
            CategoryRef::Classified { category } => {
                let display = crate::model::live_details::CategoryDisplay::from_protocol(value)
                    .map_err(|_| BuildLiveDayError)?;
                Category {
                    id,
                    name: display.name,
                    color: display.color,
                    tendency: category.tendency,
                }
            }
        };
        self.categories.push(category);
        self.category_ids.insert(key, id);
        Ok(id)
    }
    fn app(&mut self, value: &wire::query::ApplicationRef) -> Result<AppId, BuildLiveDayError> {
        if let Some(id) = self.app_ids.get(&value.id) {
            return Ok(*id);
        }
        let id = AppId::new(u16::try_from(self.apps.len()).map_err(|_| BuildLiveDayError)?);
        self.apps.push(AppInfo {
            id,
            name: value.display_name.clone(),
            short_name: value.display_name.clone(),
            exe: value.exe_name.clone().unwrap_or_default(),
            glyph: Glyph::Terminal,
        });
        self.app_ids.insert(value.id, id);
        Ok(id)
    }
    fn span(&self, start: i64, end: i64) -> Result<TimeSpan, BuildLiveDayError> {
        let time = |value: i64| -> Result<TimeOfDay, BuildLiveDayError> {
            if value < self.bounds.start || value > self.bounds.end {
                return Err(BuildLiveDayError);
            }
            let elapsed = value
                .checked_sub(self.bounds.start)
                .ok_or(BuildLiveDayError)?;
            let elapsed = u32::try_from(elapsed).map_err(|_| BuildLiveDayError)?;
            Ok(TimeOfDay::from_elapsed_millis(elapsed))
        };
        TimeSpan::try_new(time(start)?, time(end)?).map_err(|_| BuildLiveDayError)
    }
    fn state(activity: &wire::query::Activity) -> Option<StateKind> {
        match activity {
            wire::query::Activity::Active
            | wire::query::Activity::ActiveOverride { .. }
            | wire::query::Activity::OfflineActivity { .. } => None,
            wire::query::Activity::Idle => Some(StateKind::Idle {
                preceding: None,
                away: AwayLabel::Settled,
            }),
            wire::query::Activity::NoForeground => Some(StateKind::NoForeground),
            wire::query::Activity::Excluded => Some(StateKind::Excluded),
            wire::query::Activity::Gap { .. } => Some(StateKind::CollectionGap),
            wire::query::Activity::Stopped { reasons } => {
                Some(if reasons.contains(&wire::query::QueryStopReason::Locked) {
                    StateKind::Locked
                } else if reasons.contains(&wire::query::QueryStopReason::Suspended) {
                    StateKind::Sleep
                } else {
                    StateKind::CoreStopped
                })
            }
        }
    }
    fn ratio(value: f64) -> Result<Share, BuildLiveDayError> {
        const RATIO_PRECISION: u64 = 1_000_000;
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(BuildLiveDayError);
        }
        let part = (value * RATIO_PRECISION.to_f64().ok_or(BuildLiveDayError)?)
            .round()
            .to_u64()
            .ok_or(BuildLiveDayError)?;
        Ok(Share::of(
            Duration::from_micros(part),
            Duration::from_micros(RATIO_PRECISION),
        ))
    }
}
impl Day {
    pub(crate) fn empty(date: Date) -> Self {
        Self {
            date,
            categories: Vec::new(),
            apps: Vec::new(),
            segments: Vec::new(),
            segment_index: BTreeMap::new(),
            states: Vec::new(),
            #[cfg(any(test, feature = "preview"))]
            history: BTreeMap::new(),
            #[cfg(any(test, feature = "preview"))]
            rules: Vec::new(),
            derived: Derived::default(),
            source: DaySource::Loading,
        }
    }
    pub(crate) fn from_protocol(data: DayData) -> Result<Self, BuildLiveDayError> {
        let length = data
            .bounds
            .end
            .checked_sub(data.bounds.start)
            .filter(|span| *span > 0)
            .ok_or(BuildLiveDayError)?;
        u32::try_from(length).map_err(|_| BuildLiveDayError)?;
        jiff::Timestamp::from_millisecond(data.bounds.start).map_err(|_| BuildLiveDayError)?;
        jiff::Timestamp::from_millisecond(data.bounds.end).map_err(|_| BuildLiveDayError)?;
        let first: jiff::ZonedDateTime = data
            .hours
            .first()
            .ok_or(BuildLiveDayError)?
            .local_start
            .parse()
            .map_err(|_| BuildLiveDayError)?;
        let zone = first.time_zone().clone();
        let switches_per_hour = data
            .metrics
            .switches_per_hour
            .round()
            .to_u64()
            .ok_or(BuildLiveDayError)?;
        let mut map = Mapping {
            categories: Vec::new(),
            category_ids: BTreeMap::new(),
            apps: Vec::new(),
            app_ids: BTreeMap::new(),
            bounds: data.bounds,
        };
        let pending = data
            .pending
            .iter()
            .map(|range| {
                Ok(PendingAwaySpan {
                    span: map.span(range.start_utc_ms, range.end_utc_ms)?,
                    duration: Mapping::duration(range.duration_ms)?,
                })
            })
            .collect::<Result<Vec<_>, BuildLiveDayError>>()?;
        let mut day = Self::empty(data.date);
        let mut hourly = Vec::new();
        let mut totals: BTreeMap<CategoryId, Duration> = BTreeMap::new();
        for hour in &data.hours {
            let label: jiff::ZonedDateTime =
                hour.local_start.parse().map_err(|_| BuildLiveDayError)?;
            let mut parts = Vec::new();
            for part in &hour.categories {
                let category = map.category(&part.category)?;
                let total = Mapping::duration(part.duration_ms)?;
                *totals.entry(category).or_default() += total;
                parts.push(CategoryTotal { category, total });
            }
            hourly.push(HourlyBar {
                hour: u32::try_from(label.hour()).map_err(|_| BuildLiveDayError)?,
                parts,
            });
        }
        let mut track = Vec::new();
        for segment in &data.categories {
            let span = map.span(segment.start_utc_ms, segment.end_utc_ms)?;
            if let Some(kind) = Mapping::state(&segment.activity) {
                track.push(MainBlock::State(StateBlock {
                    span,
                    kind,
                    clock: ClockAnomaly::None,
                }));
            } else {
                track.push(MainBlock::Active {
                    span,
                    category: map.category(&segment.category)?,
                });
            }
        }
        for raw in &data.raw {
            if !matches!(
                raw.activity,
                wire::query::Activity::Active | wire::query::Activity::ActiveOverride { .. }
            ) {
                continue;
            }
            let Some(app) = &raw.app else {
                continue;
            };
            let app = map.app(app)?;
            let category = map.category(&raw.category)?;
            let id =
                SegmentId::new(u32::try_from(day.segments.len()).map_err(|_| BuildLiveDayError)?);
            let source = match &raw.category_source {
                wire::query::CategorySource::Rule { rule } => {
                    ClassificationSource::ProtocolRule(rule.clone())
                }
                wire::query::CategorySource::Annotation { .. } => ClassificationSource::Manual,
                wire::query::CategorySource::Mixed => ClassificationSource::Mixed,
                wire::query::CategorySource::Unclassified => ClassificationSource::Unmatched,
            };
            day.segment_index.insert(id, day.segments.len());
            day.segments.push(Segment {
                id,
                span: map.span(raw.start_utc_ms, raw.end_utc_ms)?,
                elapsed: Mapping::duration(raw.duration_ms)?,
                app,
                category,
                title: raw.title.clone().unwrap_or_default(),
                domain: raw.domain.clone(),
                document: None,
                source,
                merged: None,
                window_instance: raw.window_instance,
            });
        }
        let mut apps_ranking = Vec::new();
        for row in &data.applications {
            let app = map.app(&row.app)?;
            apps_ranking.push(RankRow::application(
                app,
                row.app.display_name.clone(),
                Mapping::duration(row.active_ms)?,
            ));
        }
        let mut documents_ranking = Vec::with_capacity(data.documents.len());
        let mut documents = BTreeMap::new();
        for (index, row) in data.documents.iter().enumerate() {
            let id = DocumentId::new(u16::try_from(index).map_err(|_| BuildLiveDayError)?);
            let label = if row.document.trim().is_empty() {
                RankLabel::HiddenDocument
            } else {
                RankLabel::Visible(row.document.clone())
            };
            let project = row
                .project
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned);
            let profile = row
                .profile
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned);
            let app_info = map
                .app_ids
                .get(&row.app)
                .and_then(|local| map.apps.iter().find(|app| app.id == *local));
            let app_name = app_info
                .map(|app| app.name.clone())
                .filter(|name| !name.trim().is_empty());
            let app_exe = app_info
                .map(|app| app.exe.clone())
                .filter(|exe| !exe.trim().is_empty());
            let meta = DocumentMeta {
                project: project.clone(),
                profile: profile.clone(),
                app_name: app_name.clone(),
            };
            documents_ranking.push(RankRow::document(
                id,
                label.clone(),
                meta,
                Mapping::duration(row.active_ms)?,
            ));
            documents.insert(
                id,
                LiveDocumentInfo {
                    document_ref: row.document_ref.clone(),
                    label,
                    project,
                    profile,
                    app_name,
                    app_exe,
                },
            );
        }
        let mut websites_ranking = Vec::with_capacity(data.websites.len());
        for row in &data.websites {
            websites_ranking.push(RankRow::website(
                row.domain.clone(),
                Mapping::duration(row.active_ms)?,
            ));
        }
        day.categories = map.categories;
        day.apps = map.apps;
        let activity_range = track
            .iter()
            .filter(|block| matches!(block, MainBlock::Active { .. }))
            .map(MainBlock::span)
            .reduce(|span, next| {
                TimeSpan::new(span.start().min(next.start()), span.end().max(next.end()))
            });
        let mut category_totals: Vec<_> = totals
            .into_iter()
            .filter(|entry| !entry.1.is_zero())
            .map(|(category, total)| CategoryTotal { category, total })
            .collect();
        category_totals.sort_by(|left, right| {
            right
                .total
                .cmp(&left.total)
                .then(left.category.cmp(&right.category))
        });
        day.derived = Derived {
            activity_range,
            summary: DaySummary {
                active: Mapping::duration(data.metrics.active_ms)?,
                focus: Mapping::ratio(data.metrics.focus_ratio)?,
                distraction: Mapping::ratio(data.metrics.distract_ratio)?,
                unclassified: Mapping::duration(data.metrics.unclassified_ms)?,
                longest_focus_streak: Mapping::duration(data.metrics.longest_focus_ms)?,
                switches: 0,
            },
            category_totals,
            hourly,
            main_track: track,
            lanes: day.compute_lanes(),
            #[cfg(any(test, feature = "preview"))]
            rankings: super::super::ranking::Rankings::default(),
        };
        let mut app_ids = BTreeMap::new();
        for (protocol, local) in map.app_ids {
            app_ids.insert(local, protocol);
        }
        day.source = DaySource::Live(Box::new(LiveDay {
            apps_ranking,
            documents_ranking,
            websites_ranking,
            ranking_truncated: data.truncated,
            timeline_truncated: data.timeline_truncated,
            app_ids,
            documents,
            reference_range: data.reference_range,
            bounds: data.bounds,
            pending,
            switches_per_hour,
            zone,
        }));
        Ok(day)
    }
    pub(crate) fn ranking_truncated(&self) -> bool {
        match &self.source {
            DaySource::Live(live) => live.ranking_truncated,
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => false,
            DaySource::Loading => false,
        }
    }
    pub(crate) fn timeline_truncated(&self) -> bool {
        match &self.source {
            DaySource::Live(live) => live.timeline_truncated,
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => false,
            DaySource::Loading => false,
        }
    }
    pub(crate) fn protocol_app(&self, app: AppId) -> Option<wire::query::ApplicationId> {
        match &self.source {
            DaySource::Live(live) => live.app_ids.get(&app).copied(),
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => None,
            DaySource::Loading => None,
        }
    }
    pub(crate) fn protocol_document(
        &self,
        id: DocumentId,
    ) -> Option<(&wire::query::DocumentRef, wire::query::ReferenceRange)> {
        match &self.source {
            DaySource::Live(live) => Some((
                &live.documents.get(&id)?.document_ref,
                live.reference_range?,
            )),
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => None,
            DaySource::Loading => None,
        }
    }
    pub(crate) fn live_document(&self, id: DocumentId) -> Option<&LiveDocumentInfo> {
        match &self.source {
            DaySource::Live(live) => live.documents.get(&id),
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => None,
            DaySource::Loading => None,
        }
    }
    /// Rebase a retained UTC selection onto the current logical-day coordinates.
    pub(crate) fn span_for_utc(&self, range: UtcRange) -> Option<TimeSpan> {
        let DaySource::Live(live) = &self.source else {
            return None;
        };
        if range.start < live.bounds.start || range.end > live.bounds.end {
            return None;
        }
        TimeSpan::try_new(
            TimeOfDay::from_elapsed_millis(
                u32::try_from(range.start.checked_sub(live.bounds.start)?).ok()?,
            ),
            TimeOfDay::from_elapsed_millis(
                u32::try_from(range.end.checked_sub(live.bounds.start)?).ok()?,
            ),
        )
        .ok()
    }
    #[cfg(windows)]
    pub(crate) fn local_clock_at(&self, utc: i64) -> Option<jiff::civil::Time> {
        let DaySource::Live(live) = &self.source else {
            return None;
        };
        Some(
            jiff::Timestamp::from_millisecond(utc)
                .expect("validated detail timestamp")
                .to_zoned_datetime(live.zone.clone())
                .time(),
        )
    }
    pub(crate) fn switches_per_hour(&self) -> u64 {
        match &self.source {
            DaySource::Live(live) => live.switches_per_hour,
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => self.summary().switches_per_hour(),
            DaySource::Loading => self.summary().switches_per_hour(),
        }
    }
    pub(crate) fn full_span(&self) -> TimeSpan {
        match &self.source {
            DaySource::Live(live) => TimeSpan::new(
                TimeOfDay::START,
                TimeOfDay::from_elapsed_millis(
                    u32::try_from(live.bounds.end - live.bounds.start)
                        .expect("validated logical day span"),
                ),
            ),
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => TimeSpan::DAY,
            DaySource::Loading => TimeSpan::DAY,
        }
    }
    pub(crate) fn pending_ranges(&self) -> &[PendingAwaySpan] {
        match &self.source {
            DaySource::Live(live) => &live.pending,
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => &[],
            DaySource::Loading => &[],
        }
    }
    /// Converts validated day coordinates back to UTC for query and annotation intents.
    pub(crate) fn utc_range(&self, span: TimeSpan) -> Option<UtcRange> {
        let DaySource::Live(live) = &self.source else {
            return None;
        };
        Some(UtcRange {
            start: live.bounds.start + i64::from(span.start().millis()),
            end: live.bounds.start + i64::from(span.end().millis()),
        })
    }
    /// Returns the live day's date, UTC bounds (from hourly stacks), and time zone.
    pub(crate) fn live_time_context(
        &self,
    ) -> Option<crate::model::annotation_editor::DayTimeContext> {
        let DaySource::Live(live) = &self.source else {
            return None;
        };
        Some(crate::model::annotation_editor::DayTimeContext {
            date: self.date,
            bounds: live.bounds,
            zone: live.zone.clone(),
        })
    }
    pub(crate) fn local_clock(&self, time: TimeOfDay) -> Option<jiff::civil::Time> {
        let DaySource::Live(live) = &self.source else {
            return None;
        };
        Some(
            jiff::Timestamp::from_millisecond(live.bounds.start + i64::from(time.millis()))
                .expect("axis remains within the validated UTC day")
                .to_zoned_datetime(live.zone.clone())
                .time(),
        )
    }
}

#[cfg(test)]
mod tests;
