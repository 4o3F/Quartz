//! Everything the Today page shows for one logical day, validated once when it is built.

mod live;
use live::LiveDay;
#[cfg(windows)]
pub(crate) use live::PendingAwaySpan;
use std::collections::BTreeMap;
#[cfg(any(test, feature = "preview"))]
pub(super) mod preview;
#[cfg(test)]
use preview::BuildDayError;
#[cfg(any(test, feature = "preview"))]
use preview::EarlierDays;

#[cfg(any(test, feature = "preview"))]
use super::{preview::rule::Rule, ranking::Rankings};
use jiff::civil::Date;

use super::{
    application::{AppId, AppInfo},
    category::{Category, CategoryId},
    ranking::{RankRow, RankingKind},
    segment::{Segment, SegmentId},
    state::StateBlock,
    summary::{CategoryTotal, DaySummary, HourlyBar},
    time::{TimeOfDay, TimeSpan},
    track::{Lane, MainBlock},
};

/// Values derived from the facts once, so rendering only reads them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Derived {
    activity_range: Option<TimeSpan>,
    summary: DaySummary,
    category_totals: Vec<CategoryTotal>,
    hourly: Vec<HourlyBar>,
    main_track: Vec<MainBlock>,
    lanes: Vec<Lane>,
    #[cfg(any(test, feature = "preview"))]
    rankings: Rankings,
}

/// The model's origin and loading state are explicit; only live days carry core display metadata.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum DaySource {
    #[cfg(any(test, feature = "preview"))]
    Fixture,
    Loading,
    Live(Box<LiveDay>),
}

/// Everything the Today page shows for one logical day. Every id inside refers to an item of the
/// same day, and no two spans overlap.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Day {
    pub(super) date: Date,
    pub(super) categories: Vec<Category>,
    pub(super) apps: Vec<AppInfo>,
    /// Ordered by start.
    pub(super) segments: Vec<Segment>,
    pub(super) segment_index: BTreeMap<SegmentId, usize>,
    /// Ordered by start.
    pub(super) states: Vec<StateBlock>,
    #[cfg(any(test, feature = "preview"))]
    pub(super) history: BTreeMap<AppId, EarlierDays>,
    #[cfg(any(test, feature = "preview"))]
    pub(super) rules: Vec<Rule>,
    derived: Derived,
    source: DaySource,
}

impl Day {
    pub(crate) fn source(&self) -> &DaySource {
        &self.source
    }

    /// The calendar date of the logical day.
    #[must_use]
    pub(crate) const fn date(&self) -> Date {
        self.date
    }

    /// The category with `id`.
    ///
    /// # Panics
    /// Panics when `id` is not a category of this day; [`Day::new`] validates every category id
    /// stored in the day.
    #[must_use]
    pub(crate) fn category(&self, id: CategoryId) -> &Category {
        self.categories
            .iter()
            .find(|category| category.id == id)
            .unwrap_or_else(|| panic!("category {id:?} is validated by Day::new"))
    }

    /// The application with `id`.
    ///
    /// # Panics
    /// Panics when `id` is not an application of this day; [`Day::new`] validates every
    /// application id stored in the day.
    #[must_use]
    pub(crate) fn app(&self, id: AppId) -> &AppInfo {
        self.apps
            .iter()
            .find(|app| app.id == id)
            .unwrap_or_else(|| panic!("application {id:?} is validated by Day::new"))
    }

    /// The segment with `id`; `None` when it is not part of this day.
    #[must_use]
    pub(crate) fn segment(&self, id: SegmentId) -> Option<&Segment> {
        self.segment_index
            .get(&id)
            .and_then(|index| self.segments.get(*index))
    }

    /// First to last activity of the day; `None` for a day without segments or states.
    #[must_use]
    pub(crate) const fn activity_range(&self) -> Option<TimeSpan> {
        self.derived.activity_range
    }

    /// Status card values.
    #[must_use]
    pub(crate) const fn summary(&self) -> &DaySummary {
        &self.derived.summary
    }

    /// Active time per category, longest first, without empty categories.
    #[must_use]
    pub(crate) fn category_totals(&self) -> &[CategoryTotal] {
        &self.derived.category_totals
    }

    /// Hourly stacks from the first to the last active hour; empty without activity.
    #[must_use]
    pub(crate) fn hourly(&self) -> &[HourlyBar] {
        &self.derived.hourly
    }

    /// Category main track with adjacent same-category activity merged (07 section 4.2).
    #[must_use]
    pub(crate) fn main_track(&self) -> &[MainBlock] {
        &self.derived.main_track
    }

    /// The main-track block starting at `start`.
    #[must_use]
    pub(crate) fn main_block_at(&self, start: TimeOfDay) -> Option<&MainBlock> {
        let track = self.main_track();
        if matches!(self.source, DaySource::Live(_)) {
            return track.iter().find(|block| block.span().start() == start);
        }
        let index = track
            .binary_search_by_key(&start, |block| block.span().start())
            .ok()?;
        track.get(index)
    }

    /// Application swimlanes, longest application first.
    #[must_use]
    pub(crate) fn lanes(&self) -> &[Lane] {
        &self.derived.lanes
    }

    /// The segments of a swimlane of this day, in time order.
    ///
    /// # Panics
    /// Panics when `lane` names a segment not belonging to this day; lanes are derived from the
    /// day's own validated segments.
    pub(crate) fn lane_segments<'day>(
        &'day self,
        lane: &'day Lane,
    ) -> impl Iterator<Item = &'day Segment> {
        lane.segments.iter().map(|id| {
            self.segment(*id)
                .unwrap_or_else(|| panic!("lane segment {id:?} is validated by Day::new"))
        })
    }

    /// Ranking rows for a tab, longest first, ties by name.
    #[must_use]
    pub(crate) fn ranking(&self, kind: RankingKind) -> &[RankRow] {
        if let DaySource::Live(live) = &self.source {
            return match kind {
                RankingKind::Apps => &live.apps_ranking,
                RankingKind::Documents => &live.documents_ranking,
                RankingKind::Domains => &[],
                #[cfg(any(test, feature = "preview"))]
                RankingKind::Mixed => &[],
            };
        }
        #[cfg(any(test, feature = "preview"))]
        if matches!(self.source, DaySource::Fixture) {
            return self.derived.rankings.get(kind);
        }
        &[]
    }

    /// Website ranking rows for a live day, longest first; empty for loading or fixture days.
    #[must_use]
    pub(crate) fn websites(&self) -> &[RankRow] {
        match &self.source {
            DaySource::Live(live) => &live.websites_ranking,
            #[cfg(any(test, feature = "preview"))]
            DaySource::Fixture => &[],
            DaySource::Loading => &[],
        }
    }

    /// The first idle span that still needs a label.
    #[must_use]
    #[cfg(test)]
    pub(crate) fn pending_away(&self) -> Option<&StateBlock> {
        self.states.iter().find(|state| state.is_pending_away())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        AwayLabel,
        fixture::{BROWSER, EDITOR, EDITOR_RULE, NONE, WORK, day, parts, segment, span, state},
    };
    use crate::model::{ClassificationSource, DayParts, RuleId, StateKind};

    fn build(segments: Vec<Segment>, states: Vec<StateBlock>) -> Result<Day, BuildDayError> {
        Day::new(DayParts {
            segments,
            states,
            ..parts()
        })
    }

    #[test]
    fn references_outside_the_day_are_rejected() {
        let unknown_category = CategoryId::new(99);
        let mut stray = segment(1, EDITOR, unknown_category, (9, 0), (9, 30));
        assert_eq!(
            build(vec![stray.clone()], vec![]),
            Err(BuildDayError::UnknownCategory {
                segment: stray.id,
                category: unknown_category
            })
        );
        stray.category = WORK;
        stray.app = AppId::new(99);
        assert!(matches!(
            build(vec![stray.clone()], vec![]),
            Err(BuildDayError::UnknownApp { .. })
        ));
        stray.app = EDITOR;
        stray.source = ClassificationSource::Rule {
            rule: RuleId::new(99),
            actual: "editor.exe".to_owned(),
        };
        assert!(matches!(
            build(vec![stray], vec![]),
            Err(BuildDayError::UnknownRule { .. })
        ));
        let idle = state(
            StateKind::Idle {
                preceding: Some(unknown_category),
                away: AwayLabel::Settled,
            },
            (9, 0),
            (9, 30),
        );
        assert!(matches!(
            build(vec![], vec![idle]),
            Err(BuildDayError::UnknownIdleCategory { .. })
        ));
    }

    #[test]
    fn duplicate_ids_empty_and_overlapping_spans_are_rejected() {
        let first = segment(1, EDITOR, WORK, (9, 0), (9, 30));
        assert_eq!(
            build(vec![first.clone(), first.clone()], vec![]),
            Err(BuildDayError::DuplicateSegment { id: first.id })
        );
        assert!(matches!(
            build(vec![segment(2, EDITOR, WORK, (9, 0), (9, 0))], vec![]),
            Err(BuildDayError::EmptySegment { .. })
        ));
        let locked = state(StateKind::Locked, (9, 15), (10, 0));
        assert_eq!(
            build(vec![first], vec![locked]),
            Err(BuildDayError::OverlappingSpans {
                first: span((9, 0), (9, 30)),
                second: span((9, 15), (10, 0)),
            })
        );
    }

    #[test]
    fn every_application_needs_history_and_history_needs_an_application() {
        let mut missing = parts();
        missing.history.remove(&BROWSER);
        assert_eq!(
            Day::new(missing),
            Err(BuildDayError::MissingHistory { app: BROWSER })
        );
        let mut extra = parts();
        extra.history.insert(AppId::new(99), EarlierDays::default());
        assert!(matches!(
            Day::new(extra),
            Err(BuildDayError::UnknownHistoryApp { .. })
        ));
    }

    #[test]
    fn segments_are_ordered_and_looked_up_by_id() {
        let mut later = segment(1, EDITOR, WORK, (10, 0), (11, 0));
        later.source = ClassificationSource::Rule {
            rule: EDITOR_RULE,
            actual: "editor.exe".to_owned(),
        };
        let day = day(
            vec![later, segment(2, BROWSER, NONE, (9, 0), (10, 0))],
            vec![],
        );
        let starts: Vec<TimeOfDay> = day
            .segments
            .iter()
            .map(|segment| segment.span.start())
            .collect();
        assert_eq!(starts, [TimeOfDay::hm(9, 0), TimeOfDay::hm(10, 0)]);
        assert_eq!(
            day.segment(SegmentId::new(1)).map(|segment| segment.app),
            Some(EDITOR)
        );
        assert_eq!(day.segment(SegmentId::new(3)), None);
        assert_eq!(day.rule(EDITOR_RULE).priority, 1);
    }

    #[test]
    fn main_blocks_are_found_by_start() {
        let day = day(
            vec![segment(1, EDITOR, WORK, (9, 0), (10, 0))],
            vec![state(StateKind::Locked, (10, 0), (11, 0))],
        );
        assert!(matches!(
            day.main_block_at(TimeOfDay::hm(10, 0)),
            Some(MainBlock::State(_))
        ));
        assert_eq!(day.main_block_at(TimeOfDay::hm(9, 30)), None);
    }

    #[test]
    fn pending_away_skips_settled_idle_spans() {
        let idle = |away, from, to| {
            state(
                StateKind::Idle {
                    preceding: Some(WORK),
                    away,
                },
                from,
                to,
            )
        };
        let day = day(
            vec![],
            vec![
                idle(AwayLabel::Settled, (9, 0), (9, 30)),
                idle(AwayLabel::Pending, (10, 0), (10, 30)),
            ],
        );
        assert_eq!(
            day.pending_away().map(|state| state.span),
            Some(span((10, 0), (10, 30)))
        );
    }
}
