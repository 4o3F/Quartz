//! Week page view model: effective week boundaries, clamped `query.range` requests, stacked
//! daily category columns, per-day focus/distraction shares, and coalesced day-event refresh.

#[cfg(feature = "preview")]
mod preview;

use std::{collections::BTreeMap, time::Duration};

use jiff::{ToSpan as _, civil::Weekday};
use quartz_schema::{self as wire, topic::LocalDate};
use snafu::Snafu;

use crate::{
    model::{
        CategoryCatalog, CategoryColor, CategoryName, LoadProgress, ProgressUpdate, QueryProgress,
        Share, Tendency, live_details::CategoryDisplay,
    },
    request::LoadDataError,
};

/// Seven calendar days in a Gregorian week.
pub(crate) const WEEK_DAY_COUNT: usize = 7;
/// Seven calendar days as a signed offset for weekday arithmetic.
const DAYS_PER_WEEK_I8: i8 = 7;
/// Seven calendar days as a signed span offset for `jiff` date arithmetic.
const DAYS_PER_WEEK_I64: i64 = 7;
/// Offset from week start to the inclusive seventh day (`start + 6 days`).
const LAST_WEEK_DAY_OFFSET: i64 = 6;
/// Seconds in one hour, used for rounding chart y-axis bounds.
const SECONDS_PER_HOUR_U64: u64 = 3_600;
/// Clean even-hour y-axis ceilings for daily stacked columns so the midpoint tick stays whole.
const CHART_SCALE_STEPS_HOURS: [u64; 8] = [1, 2, 4, 6, 8, 10, 12, 16];
/// Default y-axis ceiling when the week has no recorded activity.
const DEFAULT_EMPTY_SCALE_HOURS: u64 = 2;

/// Converts a protocol [`wire::state::Weekday`] into a `jiff` [`Weekday`].
#[must_use]
pub(crate) const fn weekday_from_protocol(weekday: wire::state::Weekday) -> Weekday {
    match weekday {
        wire::state::Weekday::Monday => Weekday::Monday,
        wire::state::Weekday::Tuesday => Weekday::Tuesday,
        wire::state::Weekday::Wednesday => Weekday::Wednesday,
        wire::state::Weekday::Thursday => Weekday::Thursday,
        wire::state::Weekday::Friday => Weekday::Friday,
        wire::state::Weekday::Saturday => Weekday::Saturday,
        wire::state::Weekday::Sunday => Weekday::Sunday,
    }
}

/// First logical date of the 7-day week containing `date` when weeks begin on `first_weekday`.
#[must_use]
pub(crate) fn week_start_for(date: LocalDate, first_weekday: Weekday) -> Option<LocalDate> {
    let offset = (date.weekday().to_monday_zero_offset() - first_weekday.to_monday_zero_offset())
        .rem_euclid(DAYS_PER_WEEK_I8);
    date.checked_sub(i64::from(offset).days()).ok()
}

/// Last inclusive logical date (`week_start + 6 days`) of the 7-day week starting at `week_start`.
#[must_use]
pub(crate) fn week_end_inclusive(week_start: LocalDate) -> Option<LocalDate> {
    week_start.checked_add(LAST_WEEK_DAY_OFFSET.days()).ok()
}

/// Whether `date` falls within the 7-day week `[week_start, week_start + 7 days)`.
#[must_use]
pub(crate) fn week_contains_date(week_start: LocalDate, date: LocalDate) -> bool {
    let Ok(week_end_exclusive) = week_start.checked_add(DAYS_PER_WEEK_I64.days()) else {
        return false;
    };
    date >= week_start && date < week_end_exclusive
}

/// Half-open `[start_date, end_date)` logical-date range for querying the week starting at
/// `week_start`, clamped so logical dates after `today` are never requested.
/// Returns `None` if the entire week lies after `today`.
#[must_use]
pub(crate) fn week_query_range(
    week_start: LocalDate,
    today: LocalDate,
) -> Option<(LocalDate, LocalDate)> {
    if week_start > today {
        return None;
    }
    let week_end_exclusive = week_start.checked_add(DAYS_PER_WEEK_I64.days()).ok()?;
    let today_exclusive = today.tomorrow().ok()?;
    let clamped_end = week_end_exclusive.min(today_exclusive);
    (week_start < clamped_end).then_some((week_start, clamped_end))
}

/// Builds a `query.range` request for the week starting at `week_start`, clamped to `today`.
#[must_use]
pub(crate) fn build_week_range_request(
    week_start: LocalDate,
    today: LocalDate,
) -> Option<wire::query::QueryRangeRequest> {
    let (start_date, end_date) = week_query_range(week_start, today)?;
    Some(wire::query::QueryRangeRequest {
        start_date,
        end_date,
        bucket: wire::query::RangeBucket::Day,
        dimensions: vec![wire::query::RangeDimension::Category],
    })
}

/// Clean y-axis ceiling for the 7-day stacked column chart.
#[must_use]
pub(crate) fn week_chart_scale(max_active: Duration) -> Duration {
    if max_active.is_zero() {
        return Duration::from_hours(DEFAULT_EMPTY_SCALE_HOURS);
    }
    for hours in CHART_SCALE_STEPS_HOURS {
        let candidate = Duration::from_hours(hours);
        if candidate >= max_active {
            return candidate;
        }
    }
    let whole_secs = max_active
        .as_secs()
        .saturating_add(u64::from(max_active.subsec_nanos() > 0));
    let ceil_hours = whole_secs.div_ceil(SECONDS_PER_HOUR_U64);
    let even_hours = ceil_hours.saturating_add(ceil_hours % 2);
    Duration::from_hours(even_hours.max(DEFAULT_EMPTY_SCALE_HOURS))
}

/// Failure when converting a `query.range` response into a [`WeekData`] view model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
pub(crate) enum BuildWeekError {
    #[snafu(display("could not compute the 7 logical dates of the week"))]
    InvalidWeekCalendar,
    #[snafu(display("range bucket reported a negative active duration"))]
    NegativeBucketDuration,
    #[snafu(display("category group reported a negative active duration"))]
    NegativeGroupDuration,
    #[snafu(display("range bucket date fell outside the requested week"))]
    UnexpectedBucketDate,
    #[snafu(display("category metadata in range response could not be mapped"))]
    InvalidCategoryDisplay,
}

/// Stable ordering key for categories observed across the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum WeekCategoryKey {
    Classified(wire::query::CategoryId),
    Unclassified,
}

/// One category appearing in the week's legend and column stacking order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WeekCategory {
    pub(crate) name: CategoryName,
    pub(crate) color: CategoryColor,
    pub(crate) total: Duration,
}

/// One non-empty category segment inside a day's stacked column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WeekDaySegment {
    /// Index into [`WeekData::categories`].
    pub(crate) category: usize,
    pub(crate) color: CategoryColor,
    pub(crate) duration: Duration,
}

/// Whether a day slot in the 7-day week is on/before today or in the future.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WeekDayKind {
    Observed,
    Future,
}

/// One day slot in the 7-day week view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WeekDay {
    pub(crate) date: LocalDate,
    pub(crate) kind: WeekDayKind,
    pub(crate) active: Duration,
    /// Stacked category segments in [`WeekData::categories`] order (bottom to top).
    pub(crate) segments: Vec<WeekDaySegment>,
    /// Focus share of active time; `None` for future days and zero-activity days.
    pub(crate) focus_share: Option<Share>,
    /// Distraction share of active time; `None` for future days and zero-activity days.
    pub(crate) distraction_share: Option<Share>,
}

/// Complete mapped data for one 7-day week.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WeekData {
    pub(crate) days: Vec<WeekDay>,
    /// Categories in legend and bottom-to-top stacking order (descending week total, tie-broken
    /// by catalog hierarchy preorder).
    pub(crate) categories: Vec<WeekCategory>,
    pub(crate) total_active: Duration,
    pub(crate) chart_scale: Duration,
    pub(crate) truncated: bool,
}

impl WeekData {
    /// Constructs an empty 7-day week with no recorded activity.
    ///
    /// # Errors
    /// Returns [`BuildWeekError::InvalidWeekCalendar`] if the 7 calendar dates overflow.
    pub(crate) fn empty(week_start: LocalDate, today: LocalDate) -> Result<Self, BuildWeekError> {
        let mut days = Vec::with_capacity(WEEK_DAY_COUNT);
        for offset in 0..DAYS_PER_WEEK_I64 {
            let date = week_start
                .checked_add(offset.days())
                .map_err(|_| BuildWeekError::InvalidWeekCalendar)?;
            let kind = if date > today {
                WeekDayKind::Future
            } else {
                WeekDayKind::Observed
            };
            days.push(WeekDay {
                date,
                kind,
                active: Duration::ZERO,
                segments: Vec::new(),
                focus_share: None,
                distraction_share: None,
            });
        }
        Ok(Self {
            days,
            categories: Vec::new(),
            total_active: Duration::ZERO,
            chart_scale: week_chart_scale(Duration::ZERO),
            truncated: false,
        })
    }

    /// Converts a `query.range` (`bucket = Day`, `dimensions = [Category]`) response and optional
    /// [`CategoryCatalog`] into the 7-day week view model.
    ///
    /// # Errors
    /// Returns [`BuildWeekError`] if durations are negative, bucket dates fall outside the week,
    /// or category display metadata is invalid.
    pub(crate) fn from_protocol(
        week_start: LocalDate,
        today: LocalDate,
        response: wire::query::QueryRangeResponse,
        catalog: Option<&CategoryCatalog>,
    ) -> Result<Self, BuildWeekError> {
        let week_end_exclusive = week_start
            .checked_add(DAYS_PER_WEEK_I64.days())
            .map_err(|_| BuildWeekError::InvalidWeekCalendar)?;

        let catalog_positions: BTreeMap<wire::Uuid, usize> = catalog
            .map(|catalog| {
                catalog
                    .items()
                    .iter()
                    .enumerate()
                    .map(|(index, item)| (item.uuid.clone(), index))
                    .collect()
            })
            .unwrap_or_default();

        struct ResolvedCatMeta {
            name: CategoryName,
            color: CategoryColor,
            tendency: Tendency,
            catalog_order: Option<usize>,
            total: Duration,
        }

        struct RawBucket {
            active: Duration,
            categories: BTreeMap<WeekCategoryKey, Duration>,
        }

        let mut category_meta: BTreeMap<WeekCategoryKey, ResolvedCatMeta> = BTreeMap::new();
        let mut buckets_by_date: BTreeMap<LocalDate, RawBucket> = BTreeMap::new();

        for bucket in response.buckets {
            if bucket.start_date < week_start || bucket.start_date >= week_end_exclusive {
                return Err(BuildWeekError::UnexpectedBucketDate);
            }
            let expected_end = bucket
                .start_date
                .tomorrow()
                .map_err(|_| BuildWeekError::InvalidWeekCalendar)?;
            if bucket.end_date != expected_end {
                return Err(BuildWeekError::UnexpectedBucketDate);
            }
            let active_ms = u64::try_from(bucket.active_ms)
                .map_err(|_| BuildWeekError::NegativeBucketDuration)?;
            // Days after `today` are always rendered empty even if a caller supplied buckets.
            if bucket.start_date > today {
                continue;
            }
            let active = Duration::from_millis(active_ms);
            let mut per_cat: BTreeMap<WeekCategoryKey, Duration> = BTreeMap::new();

            for group in bucket.groups {
                if group.dimension != wire::query::RangeDimension::Category {
                    continue;
                }
                let group_ms = u64::try_from(group.active_ms)
                    .map_err(|_| BuildWeekError::NegativeGroupDuration)?;
                let wire::query::RangeEntity::Category(wire::query::CategoryEntity::Category {
                    category,
                }) = group.entity
                else {
                    continue;
                };
                if group_ms == 0 {
                    continue;
                }
                let duration = Duration::from_millis(group_ms);
                let (key, resolved) = resolve_category(&category, catalog, &catalog_positions)?;
                let entry = category_meta.entry(key).or_insert_with(|| ResolvedCatMeta {
                    name: resolved.name,
                    color: resolved.color,
                    tendency: resolved.tendency,
                    catalog_order: resolved.catalog_order,
                    total: Duration::ZERO,
                });
                entry.total = entry.total.saturating_add(duration);
                let day_entry = per_cat.entry(key).or_insert(Duration::ZERO);
                *day_entry = day_entry.saturating_add(duration);
            }

            buckets_by_date.insert(
                bucket.start_date,
                RawBucket {
                    active,
                    categories: per_cat,
                },
            );
        }

        let mut ordered_keys: Vec<(WeekCategoryKey, ResolvedCatMeta)> = category_meta
            .into_iter()
            .filter(|(_, meta)| !meta.total.is_zero())
            .collect();
        ordered_keys.sort_by(|(left_key, left_meta), (right_key, right_meta)| {
            right_meta
                .total
                .cmp(&left_meta.total)
                .then_with(|| {
                    (left_meta.catalog_order.is_none(), left_meta.catalog_order)
                        .cmp(&(right_meta.catalog_order.is_none(), right_meta.catalog_order))
                })
                .then_with(|| left_key.cmp(right_key))
        });

        let mut categories = Vec::with_capacity(ordered_keys.len());
        let mut key_order = Vec::with_capacity(ordered_keys.len());
        for (key, meta) in ordered_keys {
            key_order.push((key, meta.color, meta.tendency));
            categories.push(WeekCategory {
                name: meta.name,
                color: meta.color,
                total: meta.total,
            });
        }

        let mut days = Vec::with_capacity(WEEK_DAY_COUNT);
        let mut total_active = Duration::ZERO;
        let mut max_day_active = Duration::ZERO;

        for offset in 0..DAYS_PER_WEEK_I64 {
            let date = week_start
                .checked_add(offset.days())
                .map_err(|_| BuildWeekError::InvalidWeekCalendar)?;
            if date > today {
                days.push(WeekDay {
                    date,
                    kind: WeekDayKind::Future,
                    active: Duration::ZERO,
                    segments: Vec::new(),
                    focus_share: None,
                    distraction_share: None,
                });
                continue;
            }
            let Some(raw) = buckets_by_date.get(&date) else {
                days.push(WeekDay {
                    date,
                    kind: WeekDayKind::Observed,
                    active: Duration::ZERO,
                    segments: Vec::new(),
                    focus_share: None,
                    distraction_share: None,
                });
                continue;
            };
            total_active = total_active.saturating_add(raw.active);
            max_day_active = max_day_active.max(raw.active);

            if raw.active.is_zero() {
                days.push(WeekDay {
                    date,
                    kind: WeekDayKind::Observed,
                    active: Duration::ZERO,
                    segments: Vec::new(),
                    focus_share: None,
                    distraction_share: None,
                });
                continue;
            }

            let mut segments = Vec::new();
            let mut focus_total = Duration::ZERO;
            let mut distraction_total = Duration::ZERO;
            for (index, &(key, color, tendency)) in key_order.iter().enumerate() {
                let Some(&duration) = raw.categories.get(&key) else {
                    continue;
                };
                if duration.is_zero() {
                    continue;
                }
                match tendency {
                    Tendency::Focus => focus_total = focus_total.saturating_add(duration),
                    Tendency::Distraction => {
                        distraction_total = distraction_total.saturating_add(duration)
                    }
                    Tendency::Neutral => {}
                }
                segments.push(WeekDaySegment {
                    category: index,
                    color,
                    duration,
                });
            }

            let focus_share = Some(Share::of(focus_total.min(raw.active), raw.active));
            let distraction_share = Some(Share::of(distraction_total.min(raw.active), raw.active));

            days.push(WeekDay {
                date,
                kind: WeekDayKind::Observed,
                active: raw.active,
                segments,
                focus_share,
                distraction_share,
            });
        }

        Ok(Self {
            days,
            categories,
            total_active,
            chart_scale: week_chart_scale(max_day_active),
            truncated: response.truncated,
        })
    }

    /// Whether no day in this week recorded any active time.
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.total_active.is_zero()
    }
}

struct ResolvedCategoryInfo {
    name: CategoryName,
    color: CategoryColor,
    tendency: Tendency,
    catalog_order: Option<usize>,
}

fn resolve_category(
    category_ref: &wire::query::CategoryRef,
    catalog: Option<&CategoryCatalog>,
    catalog_positions: &BTreeMap<wire::Uuid, usize>,
) -> Result<(WeekCategoryKey, ResolvedCategoryInfo), BuildWeekError> {
    match category_ref {
        wire::query::CategoryRef::Unclassified => Ok((
            WeekCategoryKey::Unclassified,
            ResolvedCategoryInfo {
                name: CategoryName::Uncategorized,
                color: CategoryColor::Neutral,
                tendency: Tendency::Neutral,
                catalog_order: None,
            },
        )),
        wire::query::CategoryRef::Classified { category } => {
            let key = WeekCategoryKey::Classified(category.id);
            if let Ok(uuid) = category.uuid.0.parse::<wire::Uuid>()
                && let Some(item) = catalog.and_then(|catalog| catalog.find(&uuid))
            {
                return Ok((
                    key,
                    ResolvedCategoryInfo {
                        name: item.display_name.clone(),
                        color: item.color,
                        tendency: item.tendency,
                        catalog_order: catalog_positions.get(&uuid).copied(),
                    },
                ));
            }
            let display = CategoryDisplay::from_protocol(category_ref)
                .map_err(|_| BuildWeekError::InvalidCategoryDisplay)?;
            let tendency = category.tendency;
            Ok((
                key,
                ResolvedCategoryInfo {
                    name: display.name,
                    color: display.color,
                    tendency,
                    catalog_order: None,
                },
            ))
        }
    }
}

crate::model::generation::define_generation! {
    /// Monotonic generation counter for dropping late `query.range` responses.
    pub(crate) struct WeekGeneration;
}

/// Whether the Week page is currently visible on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageVisibility {
    Visible,
    Hidden,
}

/// Whether one or more invalidation events arrived while a week query was already in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum RefreshPending {
    #[default]
    Idle,
    Queued,
}

/// Whether starting a query should replace existing content with the loading skeleton or keep
/// already loaded week data visible during a background refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoadReset {
    ShowLoading,
    KeepReady,
}

/// Load state of the Week page.
#[derive(Debug)]
pub(crate) enum WeekLoadState {
    Loading,
    Ready(WeekData),
    Failed {
        error: LoadDataError,
        total_active: Option<std::time::Duration>,
    },
}

/// Side effect emitted by [`WeekPage`] state transitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WeekEffect {
    None,
    Query {
        request: wire::query::QueryRangeRequest,
        week_start: LocalDate,
        today: LocalDate,
        generation: WeekGeneration,
    },
}

/// Pure state machine for the Week page: week navigation, generation gating, progress tracking,
/// and coalesced refresh on `day` events without timers or polling.
#[derive(Debug)]
pub(crate) struct WeekPage {
    week_start: Option<LocalDate>,
    first_weekday: Option<Weekday>,
    state: WeekLoadState,
    progress: LoadProgress,
    generation: WeekGeneration,
    in_flight: Option<WeekGeneration>,
    pending_refresh: RefreshPending,
}

impl Default for WeekPage {
    fn default() -> Self {
        Self::new()
    }
}

impl WeekPage {
    /// Creates an unloaded Week page state machine.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            week_start: None,
            first_weekday: None,
            state: WeekLoadState::Loading,
            progress: LoadProgress::Waiting,
            generation: WeekGeneration::default(),
            in_flight: None,
            pending_refresh: RefreshPending::Idle,
        }
    }

    /// First logical date of the currently shown week, once locale metadata is available.
    #[must_use]
    pub(crate) const fn week_start(&self) -> Option<LocalDate> {
        self.week_start
    }

    /// Last inclusive logical date of the currently shown week.
    #[must_use]
    pub(crate) fn week_end_inclusive(&self) -> Option<LocalDate> {
        self.week_start.and_then(week_end_inclusive)
    }

    /// Whether the currently shown week contains `today` (or lies in the future / is unset).
    #[must_use]
    pub(crate) fn is_current_week(&self, today: LocalDate) -> bool {
        let Some(start) = self.week_start else {
            return true;
        };
        if week_contains_date(start, today) {
            return true;
        }
        start >= today
    }

    /// Current load state of the Week page.
    #[must_use]
    pub(crate) const fn state(&self) -> &WeekLoadState {
        &self.state
    }

    /// Per-day progress of the active `query.range` request.
    #[must_use]
    pub(crate) const fn progress(&self) -> LoadProgress {
        self.progress
    }

    /// Opens or re-opens the Week page and triggers a load for the shown week.
    #[must_use]
    pub(crate) fn open(&mut self, today: LocalDate, first_weekday: Weekday) -> WeekEffect {
        let previous_weekday = self.first_weekday;
        let was_current = self.week_start.is_none() || self.is_current_week(today);
        self.first_weekday = Some(first_weekday);
        let Some(current_start) = week_start_for(today, first_weekday) else {
            return WeekEffect::None;
        };
        let target_start = match self.week_start {
            None => current_start,
            Some(_) if was_current => current_start,
            Some(existing) if previous_weekday != Some(first_weekday) => {
                week_start_for(existing, first_weekday)
                    .map(|aligned| aligned.min(current_start))
                    .unwrap_or(current_start)
            }
            Some(existing) => existing.min(current_start),
        };
        let changed_week = self.week_start != Some(target_start);
        self.week_start = Some(target_start);
        let reset = if changed_week || !matches!(self.state, WeekLoadState::Ready(_)) {
            LoadReset::ShowLoading
        } else {
            LoadReset::KeepReady
        };
        self.issue_query(target_start, today, reset)
    }

    /// Retries or reloads the currently shown week.
    #[must_use]
    pub(crate) fn reload(&mut self, today: LocalDate) -> WeekEffect {
        let Some(start) = self.week_start else {
            return WeekEffect::None;
        };
        let reset = if matches!(self.state, WeekLoadState::Ready(_)) {
            LoadReset::KeepReady
        } else {
            LoadReset::ShowLoading
        };
        self.issue_query(start, today, reset)
    }

    /// Moves to the previous 7-day week and issues a fresh load.
    #[must_use]
    pub(crate) fn previous_week(&mut self, today: LocalDate) -> WeekEffect {
        let Some(start) = self.week_start else {
            return WeekEffect::None;
        };
        let Ok(previous) = start.checked_sub(DAYS_PER_WEEK_I64.days()) else {
            return WeekEffect::None;
        };
        self.week_start = Some(previous);
        self.issue_query(previous, today, LoadReset::ShowLoading)
    }

    /// Moves to the next 7-day week unless the shown week already contains `today`.
    #[must_use]
    pub(crate) fn next_week(&mut self, today: LocalDate) -> WeekEffect {
        if self.is_current_week(today) {
            return WeekEffect::None;
        }
        let Some(start) = self.week_start else {
            return WeekEffect::None;
        };
        let Some(first_weekday) = self.first_weekday else {
            return WeekEffect::None;
        };
        let Some(current_start) = week_start_for(today, first_weekday) else {
            return WeekEffect::None;
        };
        let Ok(next) = start.checked_add(DAYS_PER_WEEK_I64.days()) else {
            return WeekEffect::None;
        };
        let target = next.min(current_start);
        if target == start {
            return WeekEffect::None;
        }
        self.week_start = Some(target);
        self.issue_query(target, today, LoadReset::ShowLoading)
    }

    /// Jumps to the week containing `today` unless already viewing it.
    #[must_use]
    pub(crate) fn go_this_week(&mut self, today: LocalDate) -> WeekEffect {
        if self.is_current_week(today) {
            return WeekEffect::None;
        }
        let Some(first_weekday) = self.first_weekday else {
            return WeekEffect::None;
        };
        let Some(current_start) = week_start_for(today, first_weekday) else {
            return WeekEffect::None;
        };
        if self.week_start == Some(current_start) {
            return WeekEffect::None;
        }
        self.week_start = Some(current_start);
        self.issue_query(current_start, today, LoadReset::ShowLoading)
    }

    /// Reconciles shown week boundaries when `StateSnapshot` updates `logical_date` or locale.
    #[must_use]
    pub(crate) fn on_snapshot_changed(
        &mut self,
        previous_today: LocalDate,
        new_today: LocalDate,
        first_weekday: Option<Weekday>,
        visibility: PageVisibility,
    ) -> WeekEffect {
        let Some(first_weekday) = first_weekday else {
            self.first_weekday = None;
            self.week_start = None;
            self.in_flight = None;
            self.pending_refresh = RefreshPending::Idle;
            self.progress = LoadProgress::Waiting;
            self.generation = self.generation.next();
            self.state = WeekLoadState::Loading;
            return WeekEffect::None;
        };

        let locale_changed = self.first_weekday != Some(first_weekday);
        let date_changed = previous_today != new_today;
        if !locale_changed && !date_changed {
            return WeekEffect::None;
        }

        let was_on_previous_current = self
            .week_start
            .is_none_or(|start| week_contains_date(start, previous_today));
        self.first_weekday = Some(first_weekday);
        let Some(current_start) = week_start_for(new_today, first_weekday) else {
            return WeekEffect::None;
        };
        let new_start = match self.week_start {
            None => current_start,
            Some(_) if was_on_previous_current => current_start,
            Some(existing) if locale_changed => week_start_for(existing, first_weekday)
                .map(|aligned| aligned.min(current_start))
                .unwrap_or(current_start),
            Some(existing) => existing.min(current_start),
        };
        let week_moved = self.week_start != Some(new_start);
        self.week_start = Some(new_start);

        if visibility == PageVisibility::Hidden {
            if week_moved {
                self.state = WeekLoadState::Loading;
            }
            return WeekEffect::None;
        }
        if week_moved {
            self.issue_query(new_start, new_today, LoadReset::ShowLoading)
        } else {
            self.request_coalesced_refresh(new_start, new_today)
        }
    }

    /// Reacts to a `day` version event: ignores dates outside the shown week, ignores when
    /// hidden (the page reloads on open), and coalesces bursts during an in-flight load into a
    /// single follow-up query.
    #[must_use]
    pub(crate) fn on_day_changed(
        &mut self,
        changed_date: LocalDate,
        today: LocalDate,
        visibility: PageVisibility,
    ) -> WeekEffect {
        let Some(start) = self.week_start else {
            return WeekEffect::None;
        };
        if !week_contains_date(start, changed_date) {
            return WeekEffect::None;
        }
        if visibility == PageVisibility::Hidden {
            return WeekEffect::None;
        }
        self.request_coalesced_refresh(start, today)
    }

    /// Reacts to category or rule mutations that affect classification across days.
    #[must_use]
    pub(crate) fn on_rules_mutated(
        &mut self,
        today: LocalDate,
        visibility: PageVisibility,
    ) -> WeekEffect {
        let Some(start) = self.week_start else {
            return WeekEffect::None;
        };
        if visibility == PageVisibility::Hidden {
            return WeekEffect::None;
        }
        self.request_coalesced_refresh(start, today)
    }

    /// Records per-day progress for an in-flight `query.range` request, dropping stale updates.
    #[must_use]
    pub(crate) fn apply_progress(
        &mut self,
        generation: WeekGeneration,
        progress: QueryProgress,
    ) -> ProgressUpdate {
        if !self.generation.accepts(generation) || self.in_flight != Some(generation) {
            return ProgressUpdate::Ignored;
        }
        self.progress.record(progress);
        ProgressUpdate::Applied
    }

    /// Applies the outcome of `query.range`, dropping stale generations and dispatching any
    /// coalesced follow-up refresh that arrived while the query was in flight.
    #[must_use]
    pub(crate) fn apply_loaded(
        &mut self,
        generation: WeekGeneration,
        week_start: LocalDate,
        today: LocalDate,
        result: Result<wire::query::QueryRangeResponse, LoadDataError>,
        catalog: Option<&CategoryCatalog>,
    ) -> WeekEffect {
        if !self.generation.accepts(generation) {
            return WeekEffect::None;
        }
        self.in_flight = None;
        self.progress = LoadProgress::Waiting;
        match result {
            Ok(response) => match WeekData::from_protocol(week_start, today, response, catalog) {
                Ok(data) => {
                    self.state = WeekLoadState::Ready(data);
                }
                Err(_) => {
                    self.state = WeekLoadState::Failed {
                        error: LoadDataError::InvalidData,
                        total_active: None,
                    };
                }
            },
            Err(error) => {
                self.state = WeekLoadState::Failed {
                    error,
                    total_active: None,
                };
            }
        }
        if self.pending_refresh == RefreshPending::Queued {
            self.pending_refresh = RefreshPending::Idle;
            if let Some(current_start) = self.week_start {
                return self.issue_query(current_start, today, LoadReset::KeepReady);
            }
        }
        WeekEffect::None
    }

    fn request_coalesced_refresh(&mut self, week_start: LocalDate, today: LocalDate) -> WeekEffect {
        if self.in_flight.is_some() {
            self.pending_refresh = RefreshPending::Queued;
            return WeekEffect::None;
        }
        let reset = if matches!(self.state, WeekLoadState::Ready(_)) {
            LoadReset::KeepReady
        } else {
            LoadReset::ShowLoading
        };
        self.issue_query(week_start, today, reset)
    }

    fn issue_query(
        &mut self,
        week_start: LocalDate,
        today: LocalDate,
        reset: LoadReset,
    ) -> WeekEffect {
        self.generation = self.generation.next();
        self.pending_refresh = RefreshPending::Idle;
        self.progress = LoadProgress::Waiting;
        let Some(request) = build_week_range_request(week_start, today) else {
            self.in_flight = None;
            match WeekData::empty(week_start, today) {
                Ok(empty) => {
                    self.state = WeekLoadState::Ready(empty);
                }
                Err(_) => {
                    self.state = WeekLoadState::Failed {
                        error: LoadDataError::InvalidData,
                        total_active: None,
                    };
                }
            }
            return WeekEffect::None;
        };
        if reset == LoadReset::ShowLoading {
            self.state = WeekLoadState::Loading;
        }
        self.in_flight = Some(self.generation);
        WeekEffect::Query {
            request,
            week_start,
            today,
            generation: self.generation,
        }
    }
}

#[cfg(test)]
mod tests;
