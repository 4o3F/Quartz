//! Protocol projections retain core day aggregates and application identities.
use super::{Day, DaySource, Derived};
use crate::{
    link::{DayData, UtcRange},
    model::{
        AppId, AppInfo, AwayLabel, Category, CategoryId, ClassificationSource, ClockAnomaly,
        DaySummary, DocumentId, DocumentMeta, Glyph, HourlyBar, MainBlock, RankLabel, RankRow,
        Segment, SegmentId, Share, StateBlock, StateKind, TimeOfDay, TimeSpan,
        summary::CategoryTotal,
    },
};
use jiff::civil::Date;
use num_traits::ToPrimitive as _;
use quartz_protocol::{self as wire, query::CategoryRef};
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
    /// Gives the shared preview fixture UTC identities for annotation and selection actions.
    #[cfg(feature = "preview")]
    pub(crate) fn into_preview_live(mut self, rankings: [Vec<RankRow>; 3]) -> Self {
        let start = self
            .date
            .at(0, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("preview date has a UTC midnight")
            .timestamp()
            .as_millisecond();
        let bounds = UtcRange {
            start,
            end: start + 86_400_000,
        };
        let reference_range = self
            .activity_range()
            .map(|span| wire::query::ReferenceRange {
                start_utc_ms: start + i64::from(span.start().millis()),
                end_utc_ms: start + i64::from(span.end().millis()),
            });
        let app_ids = self
            .apps
            .iter()
            .enumerate()
            .map(|(index, app)| {
                (
                    app.id,
                    wire::query::ApplicationId(
                        i64::try_from(index + 1).expect("preview app index fits i64"),
                    ),
                )
            })
            .collect();
        let pending = self
            .states
            .iter()
            .filter(|state| matches!(state.kind, StateKind::Idle { .. } | StateKind::Locked))
            .map(|state| PendingAwaySpan {
                span: state.span,
                duration: state.span.duration(),
            })
            .collect();
        let [apps_ranking, documents_ranking, websites_ranking] = rankings;
        self.derived.lanes.sort_by_key(|lane| {
            apps_ranking
                .iter()
                .position(|row| row.key == crate::model::RankKey::App(lane.app))
        });
        self.source = DaySource::Live(Box::new(LiveDay {
            apps_ranking,
            documents_ranking,
            websites_ranking,
            ranking_truncated: false,
            app_ids,
            documents: BTreeMap::new(),
            reference_range,
            bounds,
            pending,
            switches_per_hour: 3,
            zone: jiff::tz::TimeZone::UTC,
        }));
        self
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
mod tests {
    use super::*;
    use crate::format::Formatter;
    use crate::model::{CategoryColor, PaletteSlot, RankingKind};
    use quartz_i18n::Language;
    fn data() -> DayData {
        let category = wire::query::CategoryRef::Classified {
            category: wire::query::Category {
                id: wire::query::CategoryId(7),
                uuid: wire::query::CategoryUuid("builtin-development".into()),
                builtin_key: Some(wire::BuiltinCategory::Development),
                name: None,
                color: "cat.8".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Focus,
            }
            .into(),
        };
        let app = wire::query::ApplicationRef {
            id: wire::query::ApplicationId(91),
            exe_name: Some("editor.exe".into()),
            display_name: "Editor".into(),
            aumid: None,
        };
        let page = wire::query::QueryDayResponse {
            reference_range: None,
            documents: Vec::new(),
            metrics: wire::query::DayMetrics {
                active_ms: 4000,
                focus_ratio: 0.5,
                distract_ratio: 0.25,
                unclassified_ms: 1000,
                longest_focus_ms: 2000,
                switches_per_hour: 3.5,
            },
            hours: vec![wire::query::HourStack {
                start_utc_ms: 0,
                end_utc_ms: 86_400_000,
                local_start: "1970-01-01T00:00:00+00:00[UTC]".into(),
                categories: vec![
                    wire::query::CategoryDuration {
                        category: category.clone(),
                        duration_ms: 2000,
                    },
                    wire::query::CategoryDuration {
                        category: wire::query::CategoryRef::Unclassified,
                        duration_ms: 2000,
                    },
                ],
            }],
            applications: vec![wire::query::ApplicationRank {
                app: app.clone(),
                active_ms: 2000,
            }],
            websites: Vec::new(),
            versions: wire::query::QueryVersions("v1".into()),
            truncated: false,
        };
        let page: wire::query::QueryDayResponse =
            serde_json::from_value(serde_json::to_value(page).expect("protocol JSON"))
                .expect("typed day fixture");
        let annotation = wire::annotations::AnnotationId(
            "abcdef00-0000-4000-8000-000000000001"
                .parse()
                .expect("UUID"),
        );
        let first = wire::query::TimelineSegment {
            domain: None,
            extraction: None,
            document_ref: None,
            start_utc_ms: 1,
            end_utc_ms: 2001,
            duration_ms: 2000,
            clock_segment_id: Some(wire::query::ClockSegmentId(1)),
            activity: wire::query::Activity::ActiveOverride {
                annotation: annotation.clone(),
            },
            category,
            category_source: wire::query::CategorySource::Annotation {
                annotation: annotation.clone(),
            },
            app: Some(app),
            title: Some("raw title".into()),
            window_instance: Some(wire::query::WindowInstanceRef::from_stored_id(
                wire::facts::WindowInstanceId(33),
            )),
        };
        let mut offline = first.clone();
        offline.start_utc_ms = 2001;
        offline.end_utc_ms = 4001;
        offline.activity = wire::query::Activity::OfflineActivity { annotation };
        offline.category = wire::query::CategoryRef::Unclassified;
        offline.app = None;
        offline.title = None;
        offline.window_instance = None;
        let timeline = wire::query::QueryTimelineResponse {
            reference_range: None,
            segments: vec![first, offline],
            versions: wire::query::QueryVersions("v1".into()),
            truncated: false,
        };
        let timeline: wire::query::QueryTimelineResponse =
            serde_json::from_value(serde_json::to_value(timeline).expect("timeline JSON"))
                .expect("typed timeline fixture");
        DayData {
            date: "1970-01-01".parse().expect("date"),
            bounds: UtcRange {
                start: 0,
                end: 86_400_000,
            },
            visible: UtcRange {
                start: 0,
                end: 86_400_000,
            },
            reference_range: Some(wire::query::ReferenceRange {
                start_utc_ms: 0,
                end_utc_ms: 86_400_000,
            }),
            metrics: page.metrics,
            hours: page.hours,
            applications: page.applications,
            documents: page.documents,
            websites: page.websites,
            truncated: page.truncated,
            categories: timeline.segments.clone(),
            raw: timeline.segments,
            pending: Vec::new(),
        }
    }
    #[test]
    fn live_segment_retains_website_subject_for_details_actions() {
        let mut input = data();
        input.raw.first_mut().expect("segment").domain = Some("example.org".into());
        let day = Day::from_protocol(input).expect("day");
        assert_eq!(
            day.segments.first().expect("segment").domain.as_deref(),
            Some("example.org")
        );
    }

    #[test]
    fn projected_titles_have_no_label_or_tooltip_title_row() {
        let mut input = data();
        input.raw.first_mut().expect("raw").title = None;
        let day = Day::from_protocol(input).expect("day");
        assert_eq!(day.segments.first().expect("segment").visible_title(), None);
    }

    #[test]
    fn live_activity_range_includes_offline_activity_without_raw_application_segments() {
        let mut input = data();
        input.raw.clear();
        let day = Day::from_protocol(input).expect("day");
        assert_eq!(
            day.activity_range(),
            Some(TimeSpan::new(
                TimeOfDay::from_elapsed_millis(1),
                TimeOfDay::from_elapsed_millis(4001)
            ))
        );
    }

    #[test]
    fn live_category_totals_drop_zeros_and_sort_by_descending_duration() {
        let mut input = data();
        let hour = input.hours.first_mut().expect("hour");
        hour.categories.first_mut().expect("classified").duration_ms = 1000;
        hour.categories
            .last_mut()
            .expect("unclassified")
            .duration_ms = 3000;
        let day = Day::from_protocol(input.clone()).expect("day");
        let durations: Vec<_> = day
            .category_totals()
            .iter()
            .map(|total| total.total.as_millis())
            .collect();
        assert_eq!(durations, [3000, 1000]);
        input
            .hours
            .first_mut()
            .expect("hour")
            .categories
            .last_mut()
            .expect("unclassified")
            .duration_ms = 0;
        let day = Day::from_protocol(input).expect("day");
        assert_eq!(day.category_totals().len(), 1);
    }

    #[test]
    fn multicolored_rollback_hour_preserves_all_categories_and_exact_labels() {
        let mut data = data();
        let hour = data.hours.first_mut().expect("hour");
        hour.categories
            .first_mut()
            .expect("development")
            .duration_ms = 3_600_000;
        hour.categories
            .get_mut(1)
            .expect("second category")
            .duration_ms = 1_800_000;
        hour.categories.push(wire::query::CategoryDuration {
            category: wire::query::CategoryRef::Unclassified,
            duration_ms: 0,
        });
        let day = Day::from_protocol(data).expect("day");
        let bar = day.hourly().first().expect("hour");
        let scale = bar.chart_scale(Duration::from_hours(1));
        assert_eq!(scale, Duration::from_mins(90));
        let shares: Vec<_> = bar
            .visible_parts()
            .map(|part| part.chart_share(scale).fraction())
            .collect();
        assert_eq!(shares.len(), 2);
        assert!((shares.first().expect("first") - 2. / 3.).abs() < f32::EPSILON);
        assert!((shares.get(1).expect("second") - 1. / 3.).abs() < f32::EPSILON);
        assert!((shares.iter().sum::<f32>() - 1.).abs() < f32::EPSILON);
        let formatter = Formatter::new(Language::English);
        let label = formatter.hourly_bar(bar, &day).expect("active hour label");
        assert!(
            label.contains(&formatter.detail_duration(Duration::from_hours(1))),
            "{label}"
        );
        assert!(
            label.contains(&formatter.detail_duration(Duration::from_mins(30))),
            "{label}"
        );
        assert_eq!(
            label.matches(';').count(),
            1,
            "zero placeholders are absent: {label}"
        );
    }
    #[test]
    fn rollback_hour_saturates_chart_and_preserves_exact_accessible_duration() {
        const HOUR_MS: i64 = 3_600_000;
        let mut data = data();
        let mut first = data.raw.first().expect("foreground").clone();
        first.start_utc_ms = 0;
        first.end_utc_ms = HOUR_MS;
        first.duration_ms = HOUR_MS;
        first.clock_segment_id = Some(wire::query::ClockSegmentId(1));
        let mut repeated = first.clone();
        repeated.end_utc_ms = HOUR_MS / 2;
        repeated.duration_ms = HOUR_MS / 2;
        repeated.clock_segment_id = Some(wire::query::ClockSegmentId(2));
        data.raw = vec![first.clone(), repeated];
        data.categories = data.raw.clone();
        let total = data.raw.iter().map(|segment| segment.duration_ms).sum();
        data.metrics.active_ms = total;
        data.hours = vec![wire::query::HourStack {
            start_utc_ms: 0,
            end_utc_ms: HOUR_MS,
            local_start: "1970-01-01T00:00:00+00:00[UTC]".into(),
            categories: vec![wire::query::CategoryDuration {
                category: first.category,
                duration_ms: total,
            }],
        }];
        let day = Day::from_protocol(data).expect("rollback day");
        let bar = day.hourly().first().expect("hour");
        let part = bar.parts.first().expect("category");
        assert_eq!(part.chart_share(Duration::from_hours(1)).fraction(), 1.);
        assert_eq!(part.total, Duration::from_mins(90));
        let formatter = Formatter::new(Language::English);
        let label =
            formatter.hourly_category(bar.hour, &day.category(part.category).name, part.total);
        assert!(
            label.contains(&formatter.detail_duration(Duration::from_mins(90))),
            "{label}"
        );
    }
    #[test]
    fn authoritative_aggregates_builtin_names_unclassified_and_annotation_states() {
        let day = Day::from_protocol(data()).expect("mapped day");
        assert_eq!(day.summary().active, Duration::from_millis(4000));
        assert_eq!(day.summary().focus.percent(), 50);
        assert_eq!(day.switches_per_hour(), 4);
        let name = &day.category(CategoryId::new(0)).name;
        assert_eq!(
            Formatter::new(Language::English).category_name(name),
            "Development"
        );
        assert_eq!(
            Formatter::new(Language::SimplifiedChinese).category_name(name),
            "开发"
        );
        assert_eq!(
            day.category(CategoryId::new(0)).color,
            CategoryColor::Palette(PaletteSlot::numbered(8))
        );
        assert!(day.category(CategoryId::new(1)).is_uncategorized());
        assert_eq!(
            day.main_track().len(),
            2,
            "offline activity stays on the main track"
        );
        assert_eq!(
            day.segments.len(),
            1,
            "offline activity has no app swimlane"
        );
        let segment = day.segments.first().expect("captured segment");
        assert_eq!(segment.span.start().millis(), 1);
        assert!(segment.window_instance.is_some());
        assert_eq!(segment.title, "raw title");
        assert!(
            day.detail_request(crate::model::DetailsSubject::Segment(segment.id))
                .is_some()
        );
    }
    #[test]
    fn empty_day_and_complete_application_ranking_are_preserved() {
        let mut data = data();
        let mut second = data.applications.first().expect("app").clone();
        second.app.id = wire::query::ApplicationId(92);
        second.app.display_name = "Second app".into();
        second.active_ms = 1000;
        data.applications.push(second);
        let day = Day::from_protocol(data.clone()).expect("ranking");
        assert_eq!(day.ranking(RankingKind::Apps).len(), 2);
        assert_eq!(
            day.ranking(RankingKind::Apps).get(1).expect("second").total,
            Duration::from_millis(1000)
        );
        assert_eq!(
            day.ranking(RankingKind::Apps)
                .first()
                .expect("first")
                .dominant_category(),
            None
        );
        data.metrics.active_ms = 0;
        data.metrics.focus_ratio = 0.;
        data.metrics.distract_ratio = 0.;
        data.metrics.unclassified_ms = 0;
        data.metrics.longest_focus_ms = 0;
        data.metrics.switches_per_hour = 0.;
        data.applications.clear();
        data.categories.clear();
        data.raw.clear();
        data.hours.first_mut().expect("hours").categories.clear();
        let empty = Day::from_protocol(data).expect("empty day");
        assert!(empty.summary().active.is_zero());
        assert!(empty.main_track().is_empty());
        assert!(empty.lanes().is_empty());
    }
    #[test]
    fn logical_day_coordinates_keep_dst_and_non_midnight_local_labels() {
        const MILLIS_PER_HOUR: i64 = 3_600_000;
        struct Case {
            start: &'static str,
            hours: u32,
            elapsed_hours: u32,
            expected_hour: i8,
        }
        for case in [
            Case {
                start: "2026-11-01T00:00:00-07:00[America/Los_Angeles]",
                hours: 25,
                elapsed_hours: 2,
                expected_hour: 1,
            },
            Case {
                start: "2026-03-08T00:00:00-08:00[America/Los_Angeles]",
                hours: 23,
                elapsed_hours: 2,
                expected_hour: 3,
            },
            Case {
                start: "2026-11-21T04:00:00-08:00[America/Los_Angeles]",
                hours: 24,
                elapsed_hours: 1,
                expected_hour: 5,
            },
        ] {
            let start: jiff::ZonedDateTime = case.start.parse().expect("core local start");
            let mut input = data();
            input.date = start.date();
            input.bounds = UtcRange {
                start: start.timestamp().as_millisecond(),
                end: start.timestamp().as_millisecond() + i64::from(case.hours) * MILLIS_PER_HOUR,
            };
            input.visible = input.bounds;
            input.categories.clear();
            input.raw.clear();
            input.pending.clear();
            let hour = input.hours.first_mut().expect("hour stack");
            hour.start_utc_ms = input.bounds.start;
            hour.end_utc_ms = input.bounds.end;
            hour.local_start = case.start.into();
            let day = Day::from_protocol(input).expect("calendar mapping");
            assert_eq!(
                day.full_span().duration(),
                Duration::from_secs(u64::from(case.hours) * 3600)
            );
            let elapsed = TimeOfDay::from_elapsed_millis(
                u32::try_from(i64::from(case.elapsed_hours) * MILLIS_PER_HOUR)
                    .expect("day elapsed"),
            );
            assert_eq!(
                day.local_clock(elapsed).expect("local axis time").hour(),
                case.expected_hour
            );
        }
    }
    #[test]
    fn mapped_day_keeps_typed_pending_spans_and_explicit_source_states() {
        let fixture = Day::new(crate::model::fixture::parts()).expect("fixture");
        assert!(matches!(fixture.source(), DaySource::Fixture));
        let mut input = data();
        assert!(matches!(
            Day::empty(input.date).source(),
            DaySource::Loading
        ));
        let expected = UtcRange {
            start: 50,
            end: 250,
        };
        input.pending.push(wire::query::PendingAway {
            start_utc_ms: expected.start,
            end_utc_ms: expected.end,
            duration_ms: 150,
        });
        let day = Day::from_protocol(input).expect("typed live day");
        assert!(matches!(day.source(), DaySource::Live(_)));
        let pending = day.pending_ranges().first().expect("pending interval");
        assert_eq!(pending.span.start().millis(), 50);
        assert_eq!(pending.span.end().millis(), 250);
        assert_eq!(pending.duration, Duration::from_millis(150));
        assert_eq!(day.utc_range(pending.span), Some(expected));
        assert!(day.history.is_empty());
        assert!(day.rules.is_empty());
    }
    #[test]
    fn detail_intents_keep_protocol_app_and_window_instance_filters() {
        use crate::{link::DetailTarget, model::DetailsSubject};
        let day = Day::from_protocol(data()).expect("live day");
        let segment = day.segments.first().expect("segment");
        let request = day
            .detail_request(DetailsSubject::Segment(segment.id))
            .expect("swimlane intent");
        assert_eq!(
            request.target,
            DetailTarget::Segment {
                range: UtcRange {
                    start: 1,
                    end: 2001
                },
                app: Some(wire::query::ApplicationId(91)),
                window_instance: segment.window_instance
            }
        );
        assert_eq!(
            day.detail_request(DetailsSubject::App(segment.app))
                .expect("ranking intent")
                .target,
            DetailTarget::App(wire::query::ApplicationId(91))
        );
        assert_eq!(
            day.span_for_utc(UtcRange {
                start: 1,
                end: 2001
            }),
            Some(segment.span)
        );
        assert!(
            day.span_for_utc(UtcRange {
                start: -1,
                end: 2001
            })
            .is_none()
        );
        let span = day.main_track().first().expect("main block").span();
        assert_eq!(
            day.detail_request(DetailsSubject::MainBlock(span))
                .expect("main intent")
                .target,
            DetailTarget::Segment {
                range: day.utc_range(span).expect("core UTC"),
                app: None,
                window_instance: None
            }
        );
    }
    #[test]
    fn invalid_palette_is_rejected_on_decode_and_negative_metrics_report_mapping_errors() {
        let mut invalid = data();
        invalid.metrics.active_ms = -1;
        assert!(Day::from_protocol(invalid).is_err());
        let mut invalid = serde_json::to_value(data().hours).expect("hour JSON");
        *invalid
            .pointer_mut("/0/categories/0/category/color")
            .expect("hour category color") = serde_json::json!("#invalid");
        assert!(serde_json::from_value::<Vec<wire::query::HourStack>>(invalid).is_err());
    }
    #[test]
    fn live_day_maps_documents_in_order_with_metadata_truncation_and_details_subject() {
        use crate::{link::DetailTarget, model::DetailsSubject};
        let mut input = data();
        let ref_first = wire::query::DocumentRef::from_encoded("doc:first".into());
        let ref_second = wire::query::DocumentRef::from_encoded("doc:second".into());
        input.truncated = true;
        input.documents = vec![
            wire::query::DocumentRank {
                document_ref: ref_first.clone(),
                app: wire::query::ApplicationId(91),
                document: "main.rs".into(),
                project: Some("Quartz".into()),
                profile: None,
                active_ms: 5_000,
            },
            wire::query::DocumentRank {
                document_ref: ref_second.clone(),
                app: wire::query::ApplicationId(999),
                document: "main.rs".into(),
                project: Some("bench".into()),
                profile: Some("Work".into()),
                active_ms: 2_000,
            },
        ];
        let day = Day::from_protocol(input.clone()).expect("live day with documents");
        assert!(day.ranking_truncated());
        let rows = day.ranking(RankingKind::Documents);
        assert_eq!(rows.len(), 2);

        let first = rows.first().expect("first document");
        assert_eq!(first.label, RankLabel::Visible("main.rs".into()));
        assert_eq!(first.meta.project.as_deref(), Some("Quartz"));
        assert_eq!(first.meta.profile, None);
        assert_eq!(first.meta.app_name.as_deref(), Some("Editor"));
        assert_eq!(first.total, Duration::from_millis(5_000));
        assert_eq!(first.dominant_category(), None);
        assert!(first.parts.is_empty());

        let second = rows.get(1).expect("second document");
        assert_eq!(second.label, RankLabel::Visible("main.rs".into()));
        assert_eq!(second.meta.project.as_deref(), Some("bench"));
        assert_eq!(second.meta.profile.as_deref(), Some("Work"));
        assert_eq!(second.meta.app_name, None);
        assert_eq!(second.total, Duration::from_millis(2_000));

        let first_subject = first
            .key
            .details_subject()
            .expect("live document has details subject");
        let second_subject = second
            .key
            .details_subject()
            .expect("second live document has details subject");
        assert_ne!(first_subject, second_subject);
        let DetailsSubject::Document(first_id) = first_subject else {
            panic!("expected document details subject");
        };
        let info = day.live_document(first_id).expect("live document info");
        assert_eq!(info.app_exe.as_deref(), Some("editor.exe"));
        assert_eq!(
            day.detail_request(first_subject)
                .expect("document detail request")
                .target,
            DetailTarget::Document {
                document_ref: ref_first,
                reference_range: input.reference_range.expect("reference range"),
            }
        );

        input.reference_range = None;
        let without_range = Day::from_protocol(input).expect("day without reference range");
        assert!(without_range.detail_request(first_subject).is_none());
    }
    #[test]
    fn hidden_or_blank_document_shows_localized_hidden_label() {
        let mut input = data();
        input.documents = vec![
            wire::query::DocumentRank {
                document_ref: wire::query::DocumentRef::from_encoded("doc:empty".into()),
                app: wire::query::ApplicationId(91),
                document: String::new(),
                project: Some("   ".into()),
                profile: Some(String::new()),
                active_ms: 1_500,
            },
            wire::query::DocumentRank {
                document_ref: wire::query::DocumentRef::from_encoded("doc:spaces".into()),
                app: wire::query::ApplicationId(91),
                document: "   ".into(),
                project: None,
                profile: None,
                active_ms: 500,
            },
        ];
        let day = Day::from_protocol(input).expect("hidden document day");
        let rows = day.ranking(RankingKind::Documents);
        assert_eq!(rows.len(), 2);
        let en = Formatter::new(Language::English);
        let zh = Formatter::new(Language::SimplifiedChinese);
        for row in rows {
            assert_eq!(row.label, RankLabel::HiddenDocument);
            assert_eq!(row.meta.project, None);
            assert_eq!(row.meta.profile, None);
            assert_eq!(en.rank_label(&row.label), "Hidden document");
            assert_eq!(zh.rank_label(&row.label), "已隐藏文档");
        }
    }
    #[test]
    fn live_day_maps_websites_and_localizes_browser_sentinels() {
        let mut input = data();
        input.websites = vec![
            wire::query::WebsiteRank {
                domain: "github.com".into(),
                active_ms: 3_000,
            },
            wire::query::WebsiteRank {
                domain: "xn--mnchen-3ya.de".into(),
                active_ms: 2_000,
            },
            wire::query::WebsiteRank {
                domain: wire::browser::INTERNAL_BROWSER_DOMAIN.into(),
                active_ms: 1_000,
            },
            wire::query::WebsiteRank {
                domain: wire::browser::LOCAL_FILE_BROWSER_DOMAIN.into(),
                active_ms: 500,
            },
        ];
        let day = Day::from_protocol(input.clone()).expect("live day with websites");
        let rows = day.websites();
        assert_eq!(rows.len(), 4);
        let first = rows.first().expect("first website");
        let second = rows.get(1).expect("second website");
        let third = rows.get(2).expect("third website");
        let fourth = rows.get(3).expect("fourth website");
        assert_eq!(first.label, RankLabel::Visible("github.com".into()));
        assert_eq!(first.total, Duration::from_millis(3_000));
        assert_eq!(second.label, RankLabel::Visible("xn--mnchen-3ya.de".into()));
        assert_eq!(second.total, Duration::from_millis(2_000));
        assert_eq!(third.label, RankLabel::BrowserInternal);
        assert_eq!(third.total, Duration::from_millis(1_000));
        assert_eq!(fourth.label, RankLabel::LocalFile);
        assert_eq!(fourth.total, Duration::from_millis(500));
        assert!(rows.iter().all(|row| row.key.details_subject().is_none()));

        let en = Formatter::new(Language::English);
        let zh = Formatter::new(Language::SimplifiedChinese);
        assert_eq!(en.rank_label(&first.label), "github.com");
        assert_eq!(en.rank_label(&second.label), "xn--mnchen-3ya.de");
        assert_eq!(en.rank_label(&third.label), "Browser pages");
        assert_eq!(en.rank_label(&fourth.label), "Local files");
        assert_eq!(zh.rank_label(&third.label), "浏览器内部页面");
        assert_eq!(zh.rank_label(&fourth.label), "本地文件");

        let debug = format!("{first:?}");
        assert!(!debug.contains("github.com"), "debug must redact domains");
        assert!(Day::empty(day.date()).websites().is_empty());
        assert!(
            Day::new(crate::model::fixture::parts())
                .expect("fixture")
                .websites()
                .is_empty()
        );

        input
            .websites
            .first_mut()
            .expect("first website input")
            .active_ms = -1;
        assert!(Day::from_protocol(input).is_err());
    }
}
