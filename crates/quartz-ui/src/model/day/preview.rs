//! Validation and construction of day fixtures for preview and model tests.
use super::*;
use crate::model::{ClassificationSource, RuleId, StateKind};
use snafu::{Snafu, ensure};
use std::{collections::BTreeSet, time::Duration};

/// Days in the 7-day chart of the details sidebar, including the day shown.
pub(crate) const WEEK_DAYS: usize = 7;
/// Days of history before the day shown.
pub(crate) const EARLIER_DAYS: usize = WEEK_DAYS - 1;

/// Active time of one application on the days before the day shown, oldest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) struct EarlierDays(pub [Duration; EARLIER_DAYS]);

/// The raw facts of one day, before [`Day::new`] validates them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DayParts {
    pub(crate) date: Date,
    /// Categories in list order, which is also the stacking order of charts.
    pub(crate) categories: Vec<Category>,
    pub(crate) apps: Vec<AppInfo>,
    pub(crate) segments: Vec<Segment>,
    pub(crate) states: Vec<StateBlock>,
    /// Earlier days of every application in `apps`.
    pub(crate) history: BTreeMap<AppId, EarlierDays>,
    /// Every rule a segment names.
    pub(crate) rules: Vec<Rule>,
}

/// The facts of a day contradict each other.
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
pub(crate) enum BuildDayError {
    #[snafu(display("category {id:?} is listed twice"))]
    DuplicateCategory { id: CategoryId },
    #[snafu(display("application {id:?} is listed twice"))]
    DuplicateApp { id: AppId },
    #[snafu(display("segment {id:?} is listed twice"))]
    DuplicateSegment { id: SegmentId },
    #[snafu(display("rule {id:?} is listed twice"))]
    DuplicateRule { id: RuleId },
    #[snafu(display("segment {segment:?} names unknown category {category:?}"))]
    UnknownCategory {
        segment: SegmentId,
        category: CategoryId,
    },
    #[snafu(display("segment {segment:?} names unknown application {app:?}"))]
    UnknownApp { segment: SegmentId, app: AppId },
    #[snafu(display("segment {segment:?} names unknown rule {rule:?}"))]
    UnknownRule { segment: SegmentId, rule: RuleId },
    #[snafu(display("idle span at {start} names unknown category {category:?}"))]
    UnknownIdleCategory {
        start: TimeOfDay,
        category: CategoryId,
    },
    #[snafu(display("segment {segment:?} covers no time"))]
    EmptySegment { segment: SegmentId },
    #[snafu(display("state span at {start} covers no time"))]
    EmptyState { start: TimeOfDay },
    #[snafu(display("spans {first} and {second} overlap"))]
    OverlappingSpans { first: TimeSpan, second: TimeSpan },
    #[snafu(display("application {app:?} has no history"))]
    MissingHistory { app: AppId },
    #[snafu(display("history names unknown application {app:?}"))]
    UnknownHistoryApp { app: AppId },
}

impl Day {
    /// Validates the facts of a day and derives what the Today page shows.
    ///
    /// # Errors
    /// Returns [`BuildDayError`] for duplicate ids, references to items that are not part of the
    /// day, empty or overlapping spans, and applications without history.
    pub(crate) fn new(parts: DayParts) -> Result<Self, BuildDayError> {
        let DayParts {
            date,
            categories,
            apps,
            mut segments,
            mut states,
            history,
            rules,
        } = parts;
        let category_ids = unique(categories.iter().map(|category| category.id), |id| {
            BuildDayError::DuplicateCategory { id }
        })?;
        let app_ids = unique(apps.iter().map(|app| app.id), |id| {
            BuildDayError::DuplicateApp { id }
        })?;
        let rule_ids = unique(rules.iter().map(|rule| rule.id), |id| {
            BuildDayError::DuplicateRule { id }
        })?;
        unique(segments.iter().map(|segment| segment.id), |id| {
            BuildDayError::DuplicateSegment { id }
        })?;
        for segment in &segments {
            validate_segment(segment, &category_ids, &app_ids, &rule_ids)?;
        }
        for state in &states {
            ensure!(
                !state.span.is_empty(),
                EmptyStateSnafu {
                    start: state.span.start()
                }
            );
            if let StateKind::Idle {
                preceding: Some(category),
                ..
            } = state.kind
            {
                ensure!(
                    category_ids.contains(&category),
                    UnknownIdleCategorySnafu {
                        start: state.span.start(),
                        category
                    }
                );
            }
        }
        for app in &app_ids {
            ensure!(history.contains_key(app), MissingHistorySnafu { app: *app });
        }
        if let Some(app) = history.keys().find(|app| !app_ids.contains(app)) {
            return UnknownHistoryAppSnafu { app: *app }.fail();
        }
        segments.sort_by_key(|segment| segment.span.start());
        states.sort_by_key(|state| state.span.start());
        ensure_disjoint(&segments, &states)?;
        let segment_index = segments
            .iter()
            .enumerate()
            .map(|(index, segment)| (segment.id, index))
            .collect();
        let mut day = Self {
            date,
            categories,
            apps,
            segments,
            segment_index,
            states,
            history,
            rules,
            derived: Derived::default(),
            source: DaySource::Fixture,
        };
        day.derived = Derived {
            activity_range: day.compute_activity_range(),
            summary: day.compute_summary(),
            category_totals: day.compute_category_totals(),
            hourly: day.compute_hourly(),
            main_track: day.compute_main_track(),
            lanes: day.compute_lanes(),
            rankings: day.compute_rankings(),
        };
        Ok(day)
    }

    /// The rule with `id`.
    ///
    /// # Panics
    /// Panics when `id` is not a rule of this day; [`Day::new`] validates every rule id stored in
    /// the day.
    #[must_use]
    pub(crate) fn rule(&self, id: RuleId) -> &Rule {
        self.rules
            .iter()
            .find(|rule| rule.id == id)
            .unwrap_or_else(|| panic!("rule {id:?} is validated by Day::new"))
    }

    /// Whether `id` is an application of this day.
    #[must_use]
    pub(crate) fn has_app(&self, id: AppId) -> bool {
        self.apps.iter().any(|app| app.id == id)
    }

    /// Active time of `app` on the days before this one.
    ///
    /// # Panics
    /// Panics when `app` is not part of this day; [`Day::new`] validates that every application
    /// has history.
    #[must_use]
    pub(crate) fn earlier_days(&self, app: AppId) -> EarlierDays {
        *self
            .history
            .get(&app)
            .unwrap_or_else(|| panic!("application {app:?} history is validated by Day::new"))
    }
}

/// Collects `ids`, failing with `duplicate` on the first one seen twice.
fn unique<T: Ord + Copy>(
    ids: impl IntoIterator<Item = T>,
    duplicate: impl Fn(T) -> BuildDayError,
) -> Result<BTreeSet<T>, BuildDayError> {
    let mut seen = BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(duplicate(id));
        }
    }
    Ok(seen)
}

fn validate_segment(
    segment: &Segment,
    category_ids: &BTreeSet<CategoryId>,
    app_ids: &BTreeSet<AppId>,
    rule_ids: &BTreeSet<RuleId>,
) -> Result<(), BuildDayError> {
    let id = segment.id;
    ensure!(!segment.span.is_empty(), EmptySegmentSnafu { segment: id });
    ensure!(
        category_ids.contains(&segment.category),
        UnknownCategorySnafu {
            segment: id,
            category: segment.category
        }
    );
    ensure!(
        app_ids.contains(&segment.app),
        UnknownAppSnafu {
            segment: id,
            app: segment.app
        }
    );
    if let ClassificationSource::Rule { rule, .. } = &segment.source {
        ensure!(
            rule_ids.contains(rule),
            UnknownRuleSnafu {
                segment: id,
                rule: *rule
            }
        );
    }
    Ok(())
}

/// Fails when any two spans of segments and states share time.
fn ensure_disjoint(segments: &[Segment], states: &[StateBlock]) -> Result<(), BuildDayError> {
    let mut spans: Vec<TimeSpan> = segments
        .iter()
        .map(|segment| segment.span)
        .chain(states.iter().map(|state| state.span))
        .collect();
    spans.sort_by_key(|span| span.start());
    let mut previous: Option<TimeSpan> = None;
    for span in spans {
        if let Some(first) = previous {
            ensure!(
                first.end() <= span.start(),
                OverlappingSpansSnafu {
                    first,
                    second: span
                }
            );
        }
        previous = Some(span);
    }
    Ok(())
}
