//! Typed day summaries, timelines, and detail views.

use crate::{annotations::AnnotationId, topic::LocalDate};
pub use quartz_types::{ApplicationId, CategoryId, CategoryUuid, ClockSegmentId};
use quartz_types::{BuiltinCategory, CategoryColor, CategoryTendency, is_valid_rule_set_key};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU64;

/// Maximum applications returned in a single `query.day` response.
pub const DAY_MAX_APPLICATIONS: usize = 500;
/// Maximum documents returned in a single `query.day` response.
pub const DAY_MAX_DOCUMENTS: usize = 500;
/// Maximum websites returned in a single `query.day` response.
pub const DAY_MAX_WEBSITES: usize = DAY_MAX_APPLICATIONS;
/// Maximum pixel-merged segments returned in a single `query.timeline` response.
pub const TIMELINE_MAX_SEGMENTS: usize = 4_000;
/// Maximum unmerged slices returned in a single `query.segment_detail` response.
pub const SEGMENT_DETAIL_MAX_INTERVALS: usize = 2_000;
/// Maximum deciding classification rules returned in a single `query.entity_detail` response.
pub const ENTITY_DETAIL_MAX_RULES: usize = 200;
/// Maximum extraction provenance entries returned in a single `query.entity_detail` response.
pub const ENTITY_DETAIL_MAX_EXTRACTION: usize = 200;
/// Maximum groups per requested dimension inside each `query.range` bucket.
pub const RANGE_MAX_GROUPS_PER_DIMENSION: usize = 100;
/// Maximum unclassified groups returned in a single `query.unclassified` response.
pub const UNCLASSIFIED_MAX_ITEMS: usize = 500;
/// Maximum pending away ranges returned in a single `query.pending_away` response.
pub const PENDING_AWAY_MAX_RANGES: usize = 200;
/// Default row count returned by one `query.facts` page when `limit` is omitted.
pub const FACTS_DEFAULT_LIMIT: usize = 500;
/// Maximum explicit row limit accepted by `query.facts`.
pub const FACTS_MAX_LIMIT: usize = 2_000;

/// Opaque, version-bound document reference issued by the core.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DocumentRef(String);
impl DocumentRef {
    /// Wraps an encoded core reference; validation belongs to the core query boundary.
    pub fn from_encoded(value: String) -> Self {
        Self(value)
    }
    /// Borrows the encoded value for core validation or unchanged client forwarding.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl std::fmt::Debug for DocumentRef {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DocumentRef([opaque])")
    }
}
/// Half-open UTC range whose inputs determine a document reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceRange {
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
}
impl ReferenceRange {
    fn deserialize_request<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Self>, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct RequestRange {
            start_utc_ms: i64,
            end_utc_ms: i64,
        }
        Option::<RequestRange>::deserialize(deserializer).map(|range| {
            range.map(|range| Self {
                start_utc_ms: range.start_utc_ms,
                end_utc_ms: range.end_utc_ms,
            })
        })
    }
}
pub use quartz_types::ExtractionStatus;

/// Visible extraction output; hidden or unavailable fields are null.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TitleExtraction {
    pub document: Option<String>,
    pub project: Option<String>,
    pub profile: Option<String>,
    pub dirty: Option<bool>,
    pub normalized_title: Option<String>,
    pub extractor_rule: Option<String>,
    pub status: Option<ExtractionStatus>,
}
/// Maximum logical dates in one grouped query (04 §6.2.1).
pub const UNCLASSIFIED_MAX_DAYS: usize = 366;
/// Maximum logical dates in a range summary (04 §6.2.1).
pub const RANGE_MAX_DAYS: usize = UNCLASSIFIED_MAX_DAYS;

/// Calendar granularity for range summaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RangeBucket {
    Day,
    Week,
}
/// Independently aggregated identities, in the requested presentation order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RangeDimension {
    Category,
    App,
    Document,
}
/// A half-open logical-date range with one or more distinct dimensions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryRangeRequest {
    pub start_date: LocalDate,
    pub end_date: LocalDate,
    pub bucket: RangeBucket,
    pub dimensions: Vec<RangeDimension>,
}
/// Category or visible work identity within one dimension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RangeEntity {
    Category(CategoryEntity),
    Work(WorkEntity),
}
/// Category identity using the same category reference as day summaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CategoryEntity {
    Category { category: CategoryRef },
}
/// One dimension's duration for an entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RangeGroup {
    pub dimension: RangeDimension,
    pub entity: RangeEntity,
    pub active_ms: i64,
}
/// A clipped day or week bucket with its total active duration and capped dimension groups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RangeSummaryBucket {
    pub start_date: LocalDate,
    pub end_date: LocalDate,
    pub active_ms: i64,
    pub groups: Vec<RangeGroup>,
}
/// Complete single-response range summary in the core's effective calendar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryRangeResponse {
    pub time_zone: String,
    pub day_start_offset_min: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_range: Option<ReferenceRange>,
    pub buckets: Vec<RangeSummaryBucket>,
    pub versions: QueryVersions,
    #[serde(default)]
    pub truncated: bool,
}

/// Maximum search length in Unicode scalar values (04 §6.2.1).
pub const UNCLASSIFIED_MAX_SEARCH_SCALARS: usize = 256;
/// Maximum chronological samples retained per group (04 §6.2.1).
pub const UNCLASSIFIED_MAX_SAMPLES: usize = 5;

/// Entity identity used to group unclassified active work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnclassifiedGroupBy {
    App,
    Document,
    Website,
}
/// A half-open range of logical dates, with core-side search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryUnclassifiedRequest {
    pub start_date: LocalDate,
    pub end_date: LocalDate,
    pub group_by: UnclassifiedGroupBy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
}
/// Visible work identity, shared with range aggregation.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkEntity {
    App {
        id: ApplicationId,
        exe_name: Option<String>,
        display_name: String,
    },
    Document {
        document_ref: DocumentRef,
        app: ApplicationId,
        document: String,
        project: Option<String>,
        profile: Option<String>,
    },
    Website {
        domain: String,
    },
}
impl std::fmt::Debug for WorkEntity {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::App {
                id,
                exe_name,
                display_name,
            } => formatter
                .debug_struct("App")
                .field("id", id)
                .field("exe_name", exe_name)
                .field("display_name", display_name)
                .finish(),
            Self::Document {
                document_ref,
                app,
                document,
                project,
                profile,
            } => formatter
                .debug_struct("Document")
                .field("document_ref", document_ref)
                .field("app", app)
                .field("document", document)
                .field("project", project)
                .field("profile", profile)
                .finish(),
            Self::Website { .. } => formatter
                .debug_struct("Website")
                .field("domain", &"[redacted]")
                .finish(),
        }
    }
}
/// One active slice that can preselect a logical day and classification range.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UnclassifiedSampleRange {
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    pub clock_segment_id: Option<ClockSegmentId>,
}
/// Total unclassified active time and earliest samples for a visible entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnclassifiedItem {
    pub entity: WorkEntity,
    pub active_ms: i64,
    pub sample_ranges: Vec<UnclassifiedSampleRange>,
}
/// Grouped unclassified work, using the core's effective logical-day calendar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryUnclassifiedResponse {
    pub time_zone: String,
    pub day_start_offset_min: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_range: Option<ReferenceRange>,
    pub items: Vec<UnclassifiedItem>,
    pub versions: QueryVersions,
    #[serde(default)]
    pub truncated: bool,
}

/// Maximum detail range: two UTC days accommodate local-day boundaries and DST.
pub const SEGMENT_DETAIL_MAX_SPAN_MS: i64 = 48 * 60 * 60 * 1000;
/// Number of logical days included in an entity detail response.
pub const ENTITY_DETAIL_DAYS: usize = 7;
/// Top retained Full-level titles included in an entity detail response.
pub const ENTITY_DETAIL_TOP_TITLES: usize = 5;

/// Unmerged raw projection for a clicked timeline range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuerySegmentDetailRequest {
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    #[serde(default)]
    pub app: Option<ApplicationId>,
    #[serde(default)]
    pub window_instance: Option<WindowInstanceRef>,
}
/// Clipped slices, preserving the timeline's clock-segment order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuerySegmentDetailResponse {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<crate::selfreg::SelfregEvidenceSegment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_range: Option<ReferenceRange>,
    pub intervals: Vec<TimelineSegment>,
    pub versions: QueryVersions,
    #[serde(default)]
    pub truncated: bool,
}
/// Entity identities supported by application and document details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DetailEntity {
    App { id: ApplicationId },
    Document { document_ref: DocumentRef },
}
/// Seven logical days ending at the requested date, inclusive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryEntityDetailRequest {
    pub entity: DetailEntity,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "ReferenceRange::deserialize_request"
    )]
    pub reference_range: Option<ReferenceRange>,
    pub local_date: LocalDate,
}
/// Active elapsed duration in one logical day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityDailyDuration {
    pub local_date: LocalDate,
    pub active_ms: i64,
}
/// A retained Full-level title ranked by active elapsed duration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityTitleDuration {
    pub title: String,
    pub duration_ms: i64,
}
/// A rule that supplied the final classification, with current display metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityClassificationRule {
    pub rule: ClassificationRuleId,
    pub label: Option<String>,
    pub label_key: Option<String>,
    pub category: CategoryRef,
}
/// One extraction rule and status observed on active, visible document facts.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EntityExtractionProvenance {
    pub extractor_rule: Option<String>,
    pub status: ExtractionStatus,
}
/// Complete seven-day entity detail with daily totals, top titles, rules, and extraction provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryEntityDetailResponse {
    pub daily: Vec<EntityDailyDuration>,
    pub titles: Vec<EntityTitleDuration>,
    pub rules: Vec<EntityClassificationRule>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extraction: Vec<EntityExtractionProvenance>,
    pub versions: QueryVersions,
    #[serde(default)]
    pub truncated: bool,
}
/// Raw stored facts intersecting a calendar day in the core's system time zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryFactsRequest {
    pub local_date: LocalDate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<crate::facts::FactsCursor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}
/// One chronological page of full stored facts with a plain position cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryFactsResponse {
    pub facts: Vec<crate::facts::FactRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_after: Option<crate::facts::FactsCursor>,
}
/// Pending idle query in the core's current system time zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryPendingAwayRequest {
    pub local_date: LocalDate,
}
/// Uncovered contiguous idle time, with UTC boundaries and elapsed duration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingAway {
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    pub duration_ms: i64,
}
/// Pending idle pieces ordered by start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryPendingAwayResponse {
    pub ranges: Vec<PendingAway>,
    pub versions: QueryVersions,
    #[serde(default)]
    pub truncated: bool,
}
/// Digest of all persisted and semantic query inputs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct QueryVersions(pub String);
/// Opaque persistent window identity; clients compare and return it without interpreting it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WindowInstanceRef(i64);
impl WindowInstanceRef {
    /// Projects an identity supplied by the stored-facts boundary.
    pub fn from_stored_id(id: crate::facts::WindowInstanceId) -> Self {
        Self(id.0)
    }
}
/// Safe application display fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationRef {
    pub id: ApplicationId,
    pub exe_name: Option<String>,
    pub display_name: String,
    pub aumid: Option<String>,
}
/// Category presentation fields with a protocol-owned JSON representation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub id: CategoryId,
    pub uuid: CategoryUuid,
    pub builtin_key: Option<BuiltinCategory>,
    pub name: Option<String>,
    /// Palette string `cat.1` through `cat.14`, or `neutral`.
    pub color: CategoryColor,
    pub tendency: CategoryTendency,
}
/// Revision-qualified classification source in `<set>/<rule>@<revision>` form.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ClassificationRuleId(std::sync::Arc<str>);
/// A classification source contains an invalid target or revision.
#[derive(Debug, snafu::Snafu)]
#[snafu(display("invalid revision-qualified classification rule"))]
pub struct ParseClassificationRuleIdError;
impl ClassificationRuleId {
    /// Borrows the exact representation supplied by the core.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl std::str::FromStr for ClassificationRuleId {
    type Err = ParseClassificationRuleIdError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let valid = value.rsplit_once('@').is_some_and(|(target, revision)| {
            revision.parse::<std::num::NonZeroU32>().is_ok()
                && target.split_once('/').is_some_and(|(set, rule)| {
                    is_valid_rule_set_key(set)
                        && !rule.is_empty()
                        && rule
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
                })
        });
        if !valid {
            return Err(ParseClassificationRuleIdError);
        }
        Ok(Self(value.into()))
    }
}
impl TryFrom<String> for ClassificationRuleId {
    type Error = ParseClassificationRuleIdError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}
impl From<ClassificationRuleId> for String {
    fn from(value: ClassificationRuleId) -> Self {
        value.as_str().to_owned()
    }
}

/// Classification result with language-independent category metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CategoryRef {
    Unclassified,
    Classified {
        #[serde(flatten)]
        category: std::sync::Arc<Category>,
    },
}
/// Provenance of a classification result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CategorySource {
    Unclassified,
    Rule {
        rule: ClassificationRuleId,
    },
    Annotation {
        annotation: AnnotationId,
    },
    /// A category projection merged slices with different classification sources.
    Mixed,
}
/// Reasons that stop recording; multiple reasons can overlap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryStopReason {
    Locked,
    Disconnected,
    Suspended,
    Paused,
    CoreOffline,
}
pub use quartz_types::GapReason as QueryGapReason;

/// Activity after applying availability masks and capture privacy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Activity {
    Active,
    ActiveOverride { annotation: AnnotationId },
    OfflineActivity { annotation: AnnotationId },
    Idle,
    NoForeground,
    Excluded,
    Stopped { reasons: Vec<QueryStopReason> },
    Gap { reason: QueryGapReason },
}
/// Request for a logical day; the start offset comes from core settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryDayRequest {
    pub local_date: LocalDate,
}
/// The six metrics in the Today status row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DayMetrics {
    pub active_ms: i64,
    pub focus_ratio: f64,
    pub distract_ratio: f64,
    pub unclassified_ms: i64,
    pub longest_focus_ms: i64,
    pub switches_per_hour: f64,
}
/// Duration assigned to a category in an aggregate stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryDuration {
    pub category: CategoryRef,
    pub duration_ms: i64,
}
/// One hourly bucket with the local-clock label provided by jiff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HourStack {
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    pub local_start: String,
    pub categories: Vec<CategoryDuration>,
}
/// One complete application ranking entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationRank {
    pub app: ApplicationRef,
    pub active_ms: i64,
}
/// One complete document ranking entry, using its visible normalized identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentRank {
    pub document_ref: DocumentRef,
    pub app: ApplicationId,
    pub document: String,
    pub project: Option<String>,
    pub profile: Option<String>,
    pub active_ms: i64,
}
/// One complete website ranking entry, keyed by stored domain or browser sentinel.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebsiteRank {
    pub domain: String,
    pub active_ms: i64,
}
impl std::fmt::Debug for WebsiteRank {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WebsiteRank")
            .field("domain", &"[redacted]")
            .field("active_ms", &self.active_ms)
            .finish()
    }
}
/// Complete single-response day summary with metrics, hours, and capped rankings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryDayResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_range: Option<ReferenceRange>,
    #[serde(default)]
    pub documents: Vec<DocumentRank>,
    pub metrics: DayMetrics,
    pub hours: Vec<HourStack>,
    pub applications: Vec<ApplicationRank>,
    #[serde(default)]
    pub websites: Vec<WebsiteRank>,
    pub versions: QueryVersions,
    #[serde(default)]
    pub truncated: bool,
}
/// Fields retained by the timeline projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineDetail {
    Category,
    App,
    Raw,
}
/// Positive milliseconds represented by one physical pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MillisecondsPerPixel(pub NonZeroU64);
/// UTC-range timeline request. Day callers use the range returned by the hour stacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryTimelineRequest {
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    pub detail: TimelineDetail,
    pub ms_per_pixel: MillisecondsPerPixel,
}
/// A projected display segment; durations retain segment-local monotonic time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineSegment {
    /// Visible website domain for this segment in app/raw projections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Supplied for app/raw projections, including null fields after privacy filtering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extraction: Option<TitleExtraction>,
    #[serde(default)]
    pub document_ref: Option<DocumentRef>,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    pub duration_ms: i64,
    pub clock_segment_id: Option<ClockSegmentId>,
    pub activity: Activity,
    pub category: CategoryRef,
    pub category_source: CategorySource,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<ApplicationRef>,
    /// Present only for captured windows in app/raw projections, after privacy filtering.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_instance: Option<WindowInstanceRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}
/// Complete single-response timeline with the input version token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryTimelineResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_range: Option<ReferenceRange>,
    pub segments: Vec<TimelineSegment>,
    pub versions: QueryVersions,
    #[serde(default)]
    pub truncated: bool,
}
/// Latest invalidation for a subscribed logical day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayChanged {
    pub date: LocalDate,
    pub versions: QueryVersions,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn classification_rule_id_preserves_key_validation_and_json() {
        for value in [
            "builtin.classification/vscode@2",
            "user.my_rules-1/Rule_1@1",
            "./a@1",
        ] {
            let id: ClassificationRuleId = value.parse().expect("valid classification source");
            assert_eq!(id.as_str(), value);
            assert_eq!(
                serde_json::to_value(&id).expect("source JSON"),
                json!(value)
            );
            assert_eq!(
                serde_json::from_value::<ClassificationRuleId>(json!(value)).expect("source JSON"),
                id
            );
        }
        for value in [
            "/a@1",
            "User.rules/a@1",
            "user.中文/a@1",
            "user.a!/a@1",
            "user.a/@1",
            "user.a/a@0",
            "user.a/a@",
            "user.a/a@1@1",
        ] {
            assert!(value.parse::<ClassificationRuleId>().is_err(), "{value:?}");
        }
    }
}
