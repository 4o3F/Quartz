//! Bounded day and week folding of the same final active slices used by query.day.

use super::{
    RunQueryError,
    classification::QueryCategoryRef,
    documents::{DocumentIdentity, DocumentReference},
    pipeline::{DerivedSegment, SegmentFacts},
};
use jiff::civil::Weekday;
use quartz_protocol::{
    query::{
        ApplicationId, CategoryEntity, CategoryId, CategoryRef, QueryRangeRequest,
        QueryRangeResponse, QueryVersions, RANGE_MAX_GROUPS_PER_DIMENSION, RangeBucket,
        RangeDimension, RangeEntity, RangeGroup, RangeSummaryBucket, ReferenceRange, WorkEntity,
    },
    settings::FirstDayOfWeekSetting,
    topic::LocalDate,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

/// Effective week boundary shared with the existing regional preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FirstWeekday(Weekday);
impl FirstWeekday {
    pub(super) fn resolve(
        setting: FirstDayOfWeekSetting,
        read_first_weekday: impl FnOnce() -> Result<quartz_protocol::state::Weekday, ()>,
    ) -> Result<Self, RunQueryError> {
        Ok(Self(match setting {
            FirstDayOfWeekSetting::Monday => Weekday::Monday,
            FirstDayOfWeekSetting::Tuesday => Weekday::Tuesday,
            FirstDayOfWeekSetting::Wednesday => Weekday::Wednesday,
            FirstDayOfWeekSetting::Thursday => Weekday::Thursday,
            FirstDayOfWeekSetting::Friday => Weekday::Friday,
            FirstDayOfWeekSetting::Saturday => Weekday::Saturday,
            FirstDayOfWeekSetting::Sunday => Weekday::Sunday,
            FirstDayOfWeekSetting::Auto => {
                match read_first_weekday().map_err(|_| RunQueryError::ReadFirstWeekdayError)? {
                    quartz_protocol::state::Weekday::Monday => Weekday::Monday,
                    quartz_protocol::state::Weekday::Tuesday => Weekday::Tuesday,
                    quartz_protocol::state::Weekday::Wednesday => Weekday::Wednesday,
                    quartz_protocol::state::Weekday::Thursday => Weekday::Thursday,
                    quartz_protocol::state::Weekday::Friday => Weekday::Friday,
                    quartz_protocol::state::Weekday::Saturday => Weekday::Saturday,
                    quartz_protocol::state::Weekday::Sunday => Weekday::Sunday,
                }
            }
        }))
    }
    pub(super) fn bind_versions(self, versions: &QueryVersions) -> QueryVersions {
        let mut digest = Sha256::new();
        digest.update(b"quartz.range.week.v1");
        digest.update(versions.0.as_bytes());
        digest.update(self.0.to_monday_zero_offset().to_le_bytes());
        QueryVersions(quartz_domain::text::encode_hex(&digest.finalize()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum GroupIdentity {
    Category(Option<CategoryId>),
    App(ApplicationId),
    Document(Arc<DocumentIdentity>),
}
#[derive(Debug, Clone)]
struct VisibleApplication {
    id: ApplicationId,
    exe_name: Option<String>,
    display_name: String,
}

#[derive(Debug, Clone)]
enum VisibleEntity {
    Category(CategoryRef),
    App(Arc<VisibleApplication>),
    Document(Arc<DocumentIdentity>),
}
impl VisibleEntity {
    fn into_wire(
        self,
        range: ReferenceRange,
        versions: &QueryVersions,
    ) -> Result<RangeEntity, RunQueryError> {
        Ok(match self {
            Self::Category(category) => {
                RangeEntity::Category(CategoryEntity::Category { category })
            }
            Self::App(app) => {
                let VisibleApplication {
                    id,
                    exe_name,
                    display_name,
                } = Arc::unwrap_or_clone(app);
                RangeEntity::Work(WorkEntity::App {
                    id,
                    exe_name,
                    display_name,
                })
            }
            Self::Document(identity) => RangeEntity::Work(WorkEntity::Document {
                document_ref: DocumentReference::issue(
                    (*identity).clone(),
                    range,
                    versions.clone(),
                )?,
                app: identity.app,
                document: identity.document.clone(),
                project: identity.project.clone(),
                profile: identity.profile.clone(),
            }),
        })
    }
}
#[derive(Debug)]
struct Group {
    identity: GroupIdentity,
    entity: VisibleEntity,
    active_ms: i64,
}
#[derive(Debug)]
struct Bucket {
    start_date: LocalDate,
    end_date: LocalDate,
    active_ms: i64,
    groups: BTreeMap<GroupIdentity, Group>,
}
impl Bucket {
    fn push(
        &mut self,
        segment: &DerivedSegment,
        facts: &SegmentFacts,
        dimensions: &[RangeDimension],
    ) {
        if !segment.activity.is_active() || segment.span.duration_ms == 0 {
            return;
        }
        self.active_ms += segment.span.duration_ms;
        for dimension in dimensions {
            let identity = match dimension {
                RangeDimension::Category => GroupIdentity::Category(facts.category(segment).id()),
                RangeDimension::App => {
                    let Some(app) = facts.app(segment) else {
                        continue;
                    };
                    GroupIdentity::App(ApplicationId(app.id.0))
                }
                RangeDimension::Document => {
                    let Some(identity) = facts.cached_document_identity(segment) else {
                        continue;
                    };
                    GroupIdentity::Document(identity.clone())
                }
            };
            self.groups
                .entry(identity.clone())
                .or_insert_with(|| {
                    let entity = match &identity {
                        GroupIdentity::Category(_) => {
                            VisibleEntity::Category(facts.category(segment).clone())
                        }
                        GroupIdentity::App(id) => {
                            let app = facts
                                .app(segment)
                                .expect("application group has a visible application");
                            VisibleEntity::App(Arc::new(VisibleApplication {
                                id: *id,
                                exe_name: app.exe_name.clone(),
                                display_name: app.display_name.clone(),
                            }))
                        }
                        GroupIdentity::Document(identity) => {
                            VisibleEntity::Document(identity.clone())
                        }
                    };
                    Group {
                        identity,
                        entity,
                        active_ms: 0,
                    }
                })
                .active_ms += segment.span.duration_ms;
        }
    }
}
impl GroupIdentity {
    fn dimension(&self) -> RangeDimension {
        match self {
            Self::Category(_) => RangeDimension::Category,
            Self::App(_) => RangeDimension::App,
            Self::Document(_) => RangeDimension::Document,
        }
    }
}

#[derive(Debug)]
struct SizedGroup {
    dimension: RangeDimension,
    entity: VisibleEntity,
    active_ms: i64,
    bytes: usize,
}

#[derive(Debug)]
struct RangeOutput {
    response: QueryRangeResponse,
    range: ReferenceRange,
    reference_versions: QueryVersions,
    groups: Vec<Vec<SizedGroup>>,
}

#[derive(Debug)]
pub(super) struct RangeAccumulator {
    dimensions: Vec<RangeDimension>,
    buckets: Vec<Bucket>,
    current: usize,
    output: Option<RangeOutput>,
}
impl RangeAccumulator {
    pub(super) fn new(
        request: &QueryRangeRequest,
        first: Option<FirstWeekday>,
    ) -> Result<Self, RunQueryError> {
        if request.dimensions.is_empty()
            || request
                .dimensions
                .iter()
                .enumerate()
                .any(|(index, dimension)| request.dimensions[..index].contains(dimension))
        {
            return Err(RunQueryError::InvalidRangeRequest);
        }
        let mut buckets = Vec::new();
        let mut date = request.start_date;
        while date < request.end_date {
            let start_date = date;
            date = date
                .tomorrow()
                .map_err(|_| RunQueryError::InvalidRangeRequest)?;
            if request.bucket == RangeBucket::Week {
                let first = first.ok_or(RunQueryError::ReadFirstWeekdayError)?;
                while date < request.end_date && date.weekday() != first.0 {
                    date = date
                        .tomorrow()
                        .map_err(|_| RunQueryError::InvalidRangeRequest)?;
                }
            }
            buckets.push(Bucket {
                start_date,
                end_date: date,
                active_ms: 0,
                groups: BTreeMap::new(),
            });
        }
        Ok(Self {
            dimensions: request.dimensions.clone(),
            buckets,
            current: 0,
            output: None,
        })
    }
    pub(super) fn start_output(
        &mut self,
        response: QueryRangeResponse,
        range: ReferenceRange,
        reference_versions: QueryVersions,
    ) {
        self.output = Some(RangeOutput {
            response,
            range,
            reference_versions,
            groups: Vec::new(),
        });
    }
    pub(super) fn next_day(&mut self, date: LocalDate) -> Result<(), RunQueryError> {
        if date >= self.buckets[self.current].end_date {
            self.finish_bucket()?;
            self.current += 1;
        }
        Ok(())
    }
    pub(super) fn push(&mut self, segment: &DerivedSegment, facts: &SegmentFacts) {
        self.buckets[self.current].push(segment, facts, &self.dimensions);
    }
    fn finish_bucket(&mut self) -> Result<(), RunQueryError> {
        let bucket = &mut self.buckets[self.current];
        let groups = std::mem::take(&mut bucket.groups);
        let output = self
            .output
            .as_mut()
            .expect("range output configured before scanning");
        let mut groups: Vec<_> = groups.into_values().collect();
        groups.sort_by(|left, right| {
            let dimension_index = |group: &Group| {
                self.dimensions
                    .iter()
                    .position(|dimension| *dimension == group.identity.dimension())
                    .expect("requested dimension")
            };
            dimension_index(left)
                .cmp(&dimension_index(right))
                .then_with(|| right.active_ms.cmp(&left.active_ms))
                .then_with(|| left.identity.cmp(&right.identity))
        });
        let mut per_dimension = [0_usize; 3];
        let mut retained = Vec::new();
        for group in groups {
            let dimension = group.identity.dimension();
            let slot = match dimension {
                RangeDimension::Category => 0,
                RangeDimension::App => 1,
                RangeDimension::Document => 2,
            };
            if per_dimension[slot] >= RANGE_MAX_GROUPS_PER_DIMENSION {
                output.response.truncated = true;
                continue;
            }
            per_dimension[slot] += 1;
            // Measure one wire group at a time; document references are retained only
            // after the response size limit selects the final groups.
            let wire = RangeGroup {
                dimension,
                entity: group
                    .entity
                    .clone()
                    .into_wire(output.range, &output.reference_versions)?,
                active_ms: group.active_ms,
            };
            retained.push(SizedGroup {
                dimension,
                entity: group.entity,
                active_ms: group.active_ms,
                bytes: super::JsonBytes::measure(&wire)?,
            });
        }
        retained.shrink_to_fit();
        output.groups.push(retained);
        output.response.buckets.push(RangeSummaryBucket {
            start_date: bucket.start_date,
            end_date: bucket.end_date,
            active_ms: bucket.active_ms,
            groups: Vec::new(),
        });
        Ok(())
    }
    pub(super) fn finish(
        mut self,
        max_response_bytes: usize,
    ) -> Result<QueryRangeResponse, RunQueryError> {
        while self.current < self.buckets.len() {
            self.finish_bucket()?;
            self.current += 1;
        }
        self.output
            .expect("range output configured before scanning")
            .finish(max_response_bytes)
    }
}

impl RangeOutput {
    fn finish(mut self, max_bytes: usize) -> Result<QueryRangeResponse, RunQueryError> {
        let mut counts: Vec<_> = self.groups.iter().map(Vec::len).collect();
        let size = |base: usize, counts: &[usize]| {
            base + self
                .groups
                .iter()
                .zip(counts)
                .map(|(groups, &count)| {
                    groups[..count]
                        .iter()
                        .map(|group| group.bytes)
                        .sum::<usize>()
                        + count.saturating_sub(1)
                })
                .sum::<usize>()
        };
        let base = super::JsonBytes::measure(&self.response)?;
        if size(base, &counts) > max_bytes {
            self.response.truncated = true;
            let base = super::JsonBytes::measure(&self.response)?;
            let mut max_len = counts.iter().copied().max().unwrap_or(0);
            // Match fit_range_response using cached sizes instead of full wire groups.
            while max_len > 0 {
                let next_cap = max_len / 2;
                let previous = counts.clone();
                for count in &mut counts {
                    *count = (*count).min(next_cap);
                }
                let mut used = size(base, &counts);
                if used <= max_bytes {
                    'restore: for (index, &previous_count) in previous.iter().enumerate() {
                        while counts[index] < previous_count {
                            let bytes = self.groups[index][counts[index]].bytes + 1;
                            if used.saturating_add(bytes) > max_bytes {
                                break 'restore;
                            }
                            used += bytes;
                            counts[index] += 1;
                        }
                    }
                    break;
                }
                max_len = next_cap;
            }
        }
        for ((bucket, groups), count) in self
            .response
            .buckets
            .iter_mut()
            .zip(self.groups)
            .zip(counts)
        {
            for sized in groups.into_iter().take(count) {
                bucket.groups.push(RangeGroup {
                    dimension: sized.dimension,
                    entity: sized
                        .entity
                        .into_wire(self.range, &self.reference_versions)?,
                    active_ms: sized.active_ms,
                });
            }
        }
        Ok(self.response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_groups_match_wire_paging_at_size_boundaries() {
        fn output(truncated: bool) -> RangeOutput {
            let mut output = RangeOutput {
                response: QueryRangeResponse {
                    time_zone: "UTC".into(),
                    day_start_offset_min: 0,
                    reference_range: None,
                    buckets: Vec::new(),
                    versions: QueryVersions("test".into()),
                    truncated,
                },
                range: ReferenceRange {
                    start_utc_ms: 0,
                    end_utc_ms: 100,
                },
                reference_versions: QueryVersions("test".into()),
                groups: Vec::new(),
            };
            for count in [0, 1, 17, 8, 33] {
                let mut groups = Vec::new();
                for index in 0..count {
                    let identity = Arc::new(DocumentIdentity {
                        app: ApplicationId(1),
                        document: format!("文档\"\\ {index}"),
                        project: Some("project".repeat(index)),
                        profile: None,
                    });
                    let group = Group {
                        identity: GroupIdentity::Document(identity.clone()),
                        entity: VisibleEntity::Document(identity),
                        active_ms: i64::try_from(index + 1).expect("duration"),
                    };
                    let wire = RangeGroup {
                        dimension: group.identity.dimension(),
                        entity: group
                            .entity
                            .clone()
                            .into_wire(output.range, &output.reference_versions)
                            .expect("reference"),
                        active_ms: group.active_ms,
                    };
                    groups.push(SizedGroup {
                        dimension: group.identity.dimension(),
                        entity: group.entity,
                        active_ms: group.active_ms,
                        bytes: super::super::JsonBytes::measure(&wire).expect("size"),
                    });
                }
                output.groups.push(groups);
                output.response.buckets.push(RangeSummaryBucket {
                    start_date: "2025-01-01".parse().expect("date"),
                    end_date: "2025-01-02".parse().expect("date"),
                    active_ms: 100,
                    groups: Vec::new(),
                });
            }
            output
        }
        for truncated in [false, true] {
            let full = output(truncated).finish(usize::MAX).expect("full response");
            let full_bytes = super::super::JsonBytes::measure(&full).expect("size");
            for limit in
                (0..=full_bytes + 1)
                    .step_by(37)
                    .chain([full_bytes - 1, full_bytes, full_bytes + 1])
            {
                let expected =
                    super::super::fit_range_response(full.clone(), limit).expect("wire paging");
                let compact = output(truncated).finish(limit).expect("compact paging");
                let actual =
                    super::super::fit_range_response(compact, limit).expect("metadata paging");
                assert_eq!(
                    serde_json::to_value(actual).expect("actual"),
                    serde_json::to_value(expected).expect("expected"),
                    "limit={limit}, truncated={truncated}"
                );
            }
        }
    }

    #[test]
    fn auto_uses_injected_first_weekday_once_per_resolution() {
        let reads = std::cell::Cell::new(0);
        for weekday in [
            quartz_protocol::state::Weekday::Sunday,
            quartz_protocol::state::Weekday::Tuesday,
        ] {
            let first = FirstWeekday::resolve(FirstDayOfWeekSetting::Auto, || {
                reads.set(reads.get() + 1);
                Ok(weekday)
            })
            .expect("injected first weekday");
            let expected = match weekday {
                quartz_protocol::state::Weekday::Sunday => Weekday::Sunday,
                quartz_protocol::state::Weekday::Tuesday => Weekday::Tuesday,
                _ => unreachable!("test weekdays"),
            };
            assert_eq!(first, FirstWeekday(expected));
        }
        assert_eq!(reads.get(), 2);
    }
    #[test]
    fn auto_maps_injected_failure_to_read_first_weekday_error() {
        let error = FirstWeekday::resolve(FirstDayOfWeekSetting::Auto, || Err(()))
            .expect_err("injected locale failure");
        assert!(matches!(error, RunQueryError::ReadFirstWeekdayError));
    }
    #[test]
    fn explicit_first_weekday_does_not_read_system_locale() {
        let first = FirstWeekday::resolve(FirstDayOfWeekSetting::Friday, || {
            panic!("explicit setting must not read system locale")
        })
        .expect("explicit first weekday");
        assert_eq!(first, FirstWeekday(Weekday::Friday));
    }
    fn request() -> QueryRangeRequest {
        QueryRangeRequest {
            start_date: "2026-11-04".parse().expect("Wednesday"),
            end_date: "2026-11-17".parse().expect("Tuesday"),
            bucket: RangeBucket::Week,
            dimensions: vec![RangeDimension::Category],
        }
    }
    #[test]
    fn weeks_use_sunday_and_clip_both_edges_including_empty_buckets() {
        let request = request();
        let mut accumulator =
            RangeAccumulator::new(&request, Some(FirstWeekday(Weekday::Sunday))).expect("buckets");
        let starts: Vec<_> = accumulator
            .buckets
            .iter()
            .map(|bucket| bucket.start_date.to_string())
            .collect();
        let ends: Vec<_> = accumulator
            .buckets
            .iter()
            .map(|bucket| bucket.end_date.to_string())
            .collect();
        assert_eq!(starts, ["2026-11-04", "2026-11-08", "2026-11-15"]);
        assert_eq!(ends, ["2026-11-08", "2026-11-15", "2026-11-17"]);
        let response = QueryRangeResponse {
            time_zone: "UTC".into(),
            day_start_offset_min: 0,
            reference_range: None,
            buckets: Vec::new(),
            versions: QueryVersions("test".into()),
            truncated: false,
        };
        accumulator.start_output(
            response,
            ReferenceRange {
                start_utc_ms: 0,
                end_utc_ms: 1,
            },
            QueryVersions("test".into()),
        );
        let response = accumulator
            .finish(crate::store::test_support::QUERY_LIMITS.max_response_bytes)
            .expect("empty response");
        assert!(!response.truncated);
        assert_eq!(response.buckets.len(), 3);
        assert!(
            response
                .buckets
                .iter()
                .all(|bucket| bucket.active_ms == 0 && bucket.groups.is_empty())
        );
    }
    #[test]
    fn first_weekday_changes_the_week_digest_and_dimensions_are_distinct() {
        let versions = QueryVersions("base".into());
        assert_ne!(
            FirstWeekday(Weekday::Monday).bind_versions(&versions),
            FirstWeekday(Weekday::Sunday).bind_versions(&versions)
        );
        let mut request = request();
        for dimensions in [vec![], vec![RangeDimension::App, RangeDimension::App]] {
            request.dimensions = dimensions;
            assert_eq!(
                RangeAccumulator::new(&request, Some(FirstWeekday(Weekday::Sunday)))
                    .expect_err("invalid dimensions")
                    .kind(),
                quartz_protocol::ErrorKind::BadRequest
            );
        }
    }
    #[test]
    fn completed_buckets_release_unselected_identities_during_a_year_walk() {
        const DOCUMENTS_PER_BUCKET: usize = RANGE_MAX_GROUPS_PER_DIMENSION + 5;
        let mut request = request();
        request.start_date = "2025-01-01".parse().expect("start");
        request.end_date = "2025-01-10".parse().expect("end");
        request.bucket = RangeBucket::Day;
        request.dimensions = vec![RangeDimension::Document];
        let mut accumulator = RangeAccumulator::new(&request, None).expect("range");
        let response = QueryRangeResponse {
            time_zone: "UTC".into(),
            day_start_offset_min: 0,
            reference_range: None,
            buckets: Vec::new(),
            versions: QueryVersions("test".into()),
            truncated: false,
        };
        accumulator.start_output(
            response,
            ReferenceRange {
                start_utc_ms: 0,
                end_utc_ms: 1,
            },
            QueryVersions("test".into()),
        );
        for current in 0..accumulator.buckets.len() {
            let date = accumulator.buckets[current].start_date;
            let first = Arc::new(DocumentIdentity {
                app: ApplicationId(1),
                document: format!("{date}/first"),
                project: None,
                profile: None,
            });
            let witness = Arc::downgrade(&first);
            for index in 0..DOCUMENTS_PER_BUCKET {
                let identity = if index == 0 {
                    first.clone()
                } else {
                    Arc::new(DocumentIdentity {
                        app: ApplicationId(1),
                        document: format!("{date}/{index}"),
                        project: None,
                        profile: None,
                    })
                };
                let key = GroupIdentity::Document(identity.clone());
                accumulator.buckets[current].groups.insert(
                    key.clone(),
                    Group {
                        identity: key,
                        entity: VisibleEntity::Document(identity),
                        active_ms: 1,
                    },
                );
            }
            drop(first);
            accumulator.buckets[current].active_ms =
                i64::try_from(DOCUMENTS_PER_BUCKET).expect("duration");
            if current + 1 < accumulator.buckets.len() {
                let next = accumulator.buckets[current + 1].start_date;
                accumulator.next_day(next).expect("flush bucket");
                assert!(
                    witness.upgrade().is_none(),
                    "completed bucket releases identities beyond its group limit"
                );
                assert!(
                    accumulator.buckets[..=current]
                        .iter()
                        .all(|bucket| bucket.groups.is_empty())
                );
            }
        }
        let response = accumulator
            .finish(crate::store::test_support::QUERY_LIMITS.max_response_bytes)
            .expect("range response");
        assert!(response.truncated);
        assert!(
            response
                .buckets
                .iter()
                .all(|bucket| bucket.groups.len() == RANGE_MAX_GROUPS_PER_DIMENSION)
        );
    }
}
