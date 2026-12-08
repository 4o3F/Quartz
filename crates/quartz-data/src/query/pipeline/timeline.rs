//! Timeline projection and adjacent segment merging.

use super::arena::{Activity, CategorySource, DerivedSegment, SegmentFacts};
use crate::query::{classification::QueryCategoryRef, documents::DocumentIdentity};
use quartz_domain::{capture::StopReason, facts::Foreground};
use quartz_schema::query::{QueryStopReason, TimelineDetail, TimelineSegment};

#[derive(Debug, Default)]
pub struct TimelineProjection {
    segments: Vec<TimelineSegment>,
    last_identity: Option<DocumentIdentity>,
    last_title: Option<String>,
}
#[cfg(test)]
std::thread_local! { pub(in crate::query) static PROJECTED_SEGMENTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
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
            clock_segment_id: segment.clock_segment_id,
            activity: match &segment.activity {
                Activity::Active => quartz_schema::query::Activity::Active,
                Activity::ActiveOverride(annotation) => {
                    quartz_schema::query::Activity::ActiveOverride {
                        annotation: annotation.clone(),
                    }
                }
                Activity::OfflineActivity(annotation) => {
                    quartz_schema::query::Activity::OfflineActivity {
                        annotation: annotation.clone(),
                    }
                }
                Activity::Idle => quartz_schema::query::Activity::Idle,
                Activity::NoForeground => quartz_schema::query::Activity::NoForeground,
                Activity::Excluded => quartz_schema::query::Activity::Excluded,
                Activity::CoreOffline => quartz_schema::query::Activity::Stopped {
                    reasons: vec![QueryStopReason::CoreOffline],
                },
                Activity::Stopped { reasons } => quartz_schema::query::Activity::Stopped {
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
                Activity::Gap { reason } => quartz_schema::query::Activity::Gap { reason: *reason },
            },
            category: facts.category(segment).clone(),
            category_source: match &segment.category_source {
                CategorySource::Unclassified => quartz_schema::query::CategorySource::Unclassified,
                CategorySource::Annotation(annotation) => {
                    quartz_schema::query::CategorySource::Annotation {
                        annotation: annotation.clone(),
                    }
                }
                CategorySource::Rule(rule) => quartz_schema::query::CategorySource::Rule {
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
                        quartz_schema::query::WindowInstanceRef::from_stored_id(
                            quartz_schema::facts::WindowInstanceId(id.0),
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
            && Self::can_merge(
                last,
                &current,
                detail,
                pixel_ms,
                same_identity,
                same_title,
                self.last_identity.is_some(),
            )
        {
            if last.category_source != current.category_source {
                last.category_source = quartz_schema::query::CategorySource::Mixed;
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
    fn can_merge(
        last: &TimelineSegment,
        current: &TimelineSegment,
        detail: TimelineDetail,
        pixel_ms: u64,
        same_identity: bool,
        same_title: bool,
        has_identity: bool,
    ) -> bool {
        last.end_utc_ms == current.start_utc_ms
            && last.clock_segment_id == current.clock_segment_id
            && last.activity == current.activity
            && last.category.id() == current.category.id()
            && (last.category_source == current.category_source
                || (detail == TimelineDetail::Category
                    && !matches!(
                        last.category_source,
                        quartz_schema::query::CategorySource::Annotation { .. }
                    )
                    && !matches!(
                        current.category_source,
                        quartz_schema::query::CategorySource::Annotation { .. }
                    )))
            && last.domain == current.domain
            && last.app == current.app
            && last.window_instance == current.window_instance
            && (detail == TimelineDetail::Category || same_identity)
            && (detail != TimelineDetail::Raw
                || (same_title && last.extraction == current.extraction))
            && (detail != TimelineDetail::App || has_identity || same_title)
            && ((detail == TimelineDetail::App
                && current.window_instance.is_some()
                && has_identity)
                || u64::try_from(current.end_utc_ms - last.start_utc_ms)
                    .is_ok_and(|width| width < pixel_ms))
    }
    pub(crate) fn into_segments(self) -> Vec<TimelineSegment> {
        self.segments
    }

    /// Compacts overflowing timeline segments per `(clock_segment_id, app, category)` lane so
    /// frequent switching across a wide view stays within response limits instead of truncating
    /// the tail of the day. Preserves the sum of active `duration_ms` in each compacted span.
    pub(crate) fn compact_by_pixel(
        segments: Vec<TimelineSegment>,
        bucket_ms: u64,
    ) -> Vec<TimelineSegment> {
        use std::collections::BTreeMap;

        let gap_ms = i64::try_from(bucket_ms.max(1)).unwrap_or(i64::MAX);
        let mut out: Vec<TimelineSegment> = Vec::with_capacity(segments.len());
        let mut active_lanes: BTreeMap<
            (
                Option<quartz_domain::facts::ClockSegmentId>,
                quartz_schema::query::ApplicationId,
                Option<quartz_schema::query::CategoryId>,
            ),
            usize,
        > = BTreeMap::new();

        for mut segment in segments {
            if matches!(segment.activity, quartz_schema::query::Activity::Active)
                && let Some(app_id) = segment.app.as_ref().map(|app| app.id)
            {
                segment.title = None;
                segment.extraction = None;
                segment.document_ref = None;
                let key = (segment.clock_segment_id, app_id, segment.category.id());
                if let Some(&index) = active_lanes.get(&key)
                    && let Some(previous) = out.get_mut(index)
                    && segment.start_utc_ms <= previous.end_utc_ms.saturating_add(gap_ms)
                    && segment.end_utc_ms >= previous.start_utc_ms
                {
                    previous.end_utc_ms = previous.end_utc_ms.max(segment.end_utc_ms);
                    previous.duration_ms = previous.duration_ms.saturating_add(segment.duration_ms);
                    if previous.category_source != segment.category_source {
                        previous.category_source = quartz_schema::query::CategorySource::Mixed;
                    }
                    if previous.domain != segment.domain {
                        previous.domain = None;
                    }
                    if previous.window_instance != segment.window_instance {
                        previous.window_instance = None;
                    }
                    continue;
                }
                let index = out.len();
                out.push(segment);
                active_lanes.insert(key, index);
                continue;
            }

            if let Some(previous) = out.last_mut()
                && previous.app.is_none()
                && segment.app.is_none()
                && previous.clock_segment_id == segment.clock_segment_id
                && previous.activity == segment.activity
                && previous.category.id() == segment.category.id()
                && segment.start_utc_ms <= previous.end_utc_ms.saturating_add(gap_ms)
                && segment.end_utc_ms >= previous.start_utc_ms
            {
                previous.end_utc_ms = previous.end_utc_ms.max(segment.end_utc_ms);
                previous.duration_ms = previous.duration_ms.saturating_add(segment.duration_ms);
                if previous.category_source != segment.category_source {
                    previous.category_source = quartz_schema::query::CategorySource::Mixed;
                }
                continue;
            }
            out.push(segment);
        }

        out.sort_by_key(|segment| (segment.start_utc_ms, segment.end_utc_ms));
        out
    }
}
