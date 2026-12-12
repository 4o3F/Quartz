//! Snapshot query orchestration around pure slicing, aggregation, and frame-bounded output.

mod annotations;
pub mod calendar;
pub mod classification;
mod day_walker;
mod details;
pub(crate) mod documents;
mod fact_sweep;
mod facts;
pub mod focus_evidence;
pub mod preview;
#[cfg(test)]
pub(crate) use facts::FINALIZE_BATCH_RECORDS;
pub mod input;
mod pending_away;
pub mod pipeline;
pub mod progress;
mod range;
mod resumable;
pub use resumable::ResumableQuery;
pub mod read;
pub mod selfreg;
pub mod selfreg_preview;
#[cfg(test)]
mod tests;
pub mod timing;
mod unclassified;
pub mod versions;
mod web;

use crate::budget::{
    JsonBytes, fit_day_response, fit_range_response, fit_single_list, fit_two_lists,
};
use crate::error::DataErrorKind;
use crate::store::{ReadOnlyStore, Store, query::ReadSnapshot, query_error::ReadQueryError};
use calendar::DayCalendar;
use day_walker::DayWalker;
use details::{EntityCalendar, EntityDetailAccumulator, EntitySelection, SegmentDetailProjection};
use fact_sweep::FactSweepDriver;
use input::QueryRange;
use pipeline::{DayAccumulator, DerivedSegment, Pipeline, QUERY_BATCH_ROWS, TimelineProjection};
use quartz_domain::time::MAX_QUERY_RANGE_MS;
use quartz_schema::query::{
    DAY_MAX_APPLICATIONS, DAY_MAX_DOCUMENTS, DAY_MAX_WEBSITES, FACTS_DEFAULT_LIMIT,
    FACTS_MAX_LIMIT, PENDING_AWAY_MAX_RANGES, QueryDayRequest, QueryDayResponse,
    QueryEntityDetailRequest, QueryEntityDetailResponse, QueryFactsRequest, QueryFactsResponse,
    QueryPendingAwayRequest, QueryPendingAwayResponse, QueryRangeResponse,
    QuerySegmentDetailRequest, QuerySegmentDetailResponse, QueryTimelineRequest,
    QueryTimelineResponse, QueryVersions, SEGMENT_DETAIL_MAX_INTERVALS, SEGMENT_DETAIL_MAX_SPAN_MS,
    TIMELINE_MAX_SEGMENTS, UNCLASSIFIED_MAX_ITEMS,
};
use range::{FirstWeekday, RangeAccumulator};
use serde::Serialize;
use timing::{QueryStage, QueryTimer, QueryTimings};
use unclassified::UnclassifiedAccumulator;
use web::{WebPurpose, needs_web_rows};

/// Increment whenever matching, slicing, duration, aggregation, or projection semantics change.
pub(crate) const QUERY_SEMANTICS_VERSION: u32 = 19;
/// A 366-logical-day reference can include a backward UTC offset change of up to one day.
const MAX_DOCUMENT_REFERENCE_MS: i64 =
    MAX_QUERY_RANGE_MS + quartz_domain::capture::limits::UTC_DAY_MS;
/// Caller-supplied byte limits for query output and document reference decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryLimits {
    /// Encoded JSON body budget; callers must allow enough bytes for fixed response fields.
    pub max_response_bytes: usize,
    pub max_rule_response_bytes: usize,
    /// Maximum encoded document reference accepted as query input.
    pub max_document_reference_bytes: usize,
}

#[derive(Debug, snafu::Snafu)]
pub enum RunQueryError {
    #[snafu(display("invalid query range"))]
    InvalidRange,
    #[snafu(display("query input was rejected"))]
    RejectQueryError { error: crate::error::DataError },
    #[snafu(display("segment detail range exceeds its bound or has invalid endpoints"))]
    InvalidDetailRange,
    #[snafu(display("invalid unclassified query dates or search length"))]
    InvalidUnclassifiedRequest,
    #[snafu(display("invalid range query dates or dimensions"))]
    InvalidRangeRequest,
    #[snafu(display("invalid facts query row limit"))]
    InvalidFactsRequest,
    #[snafu(display("could not resolve the effective first weekday"))]
    ReadFirstWeekdayError,
    #[snafu(display("invalid document reference"))]
    InvalidDocumentRef,
    #[snafu(display("document reference inputs changed"))]
    StaleDocumentRef,
    #[snafu(display("invalid logical day offset"))]
    InvalidDayOffset,
    #[snafu(display("query reader is unavailable"))]
    ReaderUnavailable,
    #[snafu(display("could not finish query preparation: {source}"))]
    Cleanup { source: ReadQueryError },
    #[snafu(display("could not reopen query reader after cleanup failed ({cleanup}): {source}"))]
    RecoverReader {
        source: ReadQueryError,
        cleanup: Box<RunQueryError>,
    },
    #[snafu(display("could not derive query segments: {source}"))]
    Derive {
        source: pipeline::DeriveSegmentsError,
    },
    #[snafu(display("one query item exceeds the page size"))]
    PageTooLarge,
    #[snafu(display("query job has an invalid computation state"))]
    AdvanceQueryError,
    #[snafu(display("stored rule entry violates the read contract"))]
    InvalidRuleEntry,
    #[snafu(display("could not read query snapshot: {source}"))]
    Read { source: ReadQueryError },
    #[snafu(display("could not interpret query calendar: {source}"))]
    Calendar { source: jiff::Error },
    #[snafu(display("could not read system time zone: {source}"))]
    ReadSystemTimeZoneError { source: jiff::Error },
    #[snafu(display("could not encode time zone: {source}"))]
    EncodeTimeZoneError { source: jiff::Error },
    #[snafu(display("could not encode query result: {source}"))]
    Encode { source: serde_json::Error },
}
impl From<ReadQueryError> for RunQueryError {
    fn from(source: ReadQueryError) -> Self {
        Self::Read { source }
    }
}
impl From<pipeline::DeriveSegmentsError> for RunQueryError {
    fn from(source: pipeline::DeriveSegmentsError) -> Self {
        Self::Derive { source }
    }
}
impl From<jiff::Error> for RunQueryError {
    fn from(source: jiff::Error) -> Self {
        Self::Calendar { source }
    }
}
impl From<quartz_domain::calendar::ParseDayStartOffsetError> for RunQueryError {
    fn from(_: quartz_domain::calendar::ParseDayStartOffsetError) -> Self {
        Self::InvalidDayOffset
    }
}
impl From<serde_json::Error> for RunQueryError {
    fn from(source: serde_json::Error) -> Self {
        Self::Encode { source }
    }
}
impl RunQueryError {
    /// Reopens the resident reader after failed snapshot cleanup.
    pub fn recover_reader(self, store: &mut Store) -> Self {
        match store.reopen_query_reader() {
            Ok(()) => self,
            Err(source) => Self::RecoverReader {
                source,
                cleanup: Box::new(self),
            },
        }
    }

    pub fn system_time_zone(
        read: impl FnOnce() -> Result<jiff::tz::TimeZone, jiff::Error>,
    ) -> Result<jiff::tz::TimeZone, Self> {
        read().map_err(|source| Self::ReadSystemTimeZoneError { source })
    }
    pub fn kind(&self) -> DataErrorKind {
        match self {
            Self::RejectQueryError { error } => error.kind.clone(),
            Self::InvalidRange | Self::Calendar { .. } => DataErrorKind::InvalidRange,
            Self::InvalidDetailRange
            | Self::InvalidDocumentRef
            | Self::InvalidUnclassifiedRequest
            | Self::InvalidRangeRequest
            | Self::InvalidFactsRequest => DataErrorKind::BadRequest,
            Self::StaleDocumentRef => DataErrorKind::StaleDocumentRef,
            Self::PageTooLarge => DataErrorKind::PageTooLarge,
            Self::ReadFirstWeekdayError
            | Self::InvalidDayOffset
            | Self::ReaderUnavailable
            | Self::Cleanup { .. }
            | Self::RecoverReader { .. }
            | Self::Derive { .. }
            | Self::AdvanceQueryError
            | Self::InvalidRuleEntry
            | Self::Read { .. }
            | Self::ReadSystemTimeZoneError { .. }
            | Self::EncodeTimeZoneError { .. }
            | Self::Encode { .. } => DataErrorKind::Internal,
        }
    }
}
#[derive(Debug, Clone)]
pub enum QueryRequest {
    Annotations(quartz_schema::annotations::QueryAnnotationsRequest),
    Facts(QueryFactsRequest),
    Day(QueryDayRequest),
    Unclassified(quartz_schema::query::QueryUnclassifiedRequest),
    Range(quartz_schema::query::QueryRangeRequest),
    PendingAway(QueryPendingAwayRequest),
    Timeline(QueryTimelineRequest),
    SegmentDetail(QuerySegmentDetailRequest),
    EntityDetail(QueryEntityDetailRequest),
}
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum QueryResponse {
    Preview(quartz_schema::rules::RulesPreviewResponse),
    Annotations(quartz_schema::annotations::QueryAnnotationsResponse),
    Facts(QueryFactsResponse),
    Day(QueryDayResponse),
    Unclassified(quartz_schema::query::QueryUnclassifiedResponse),
    Range(QueryRangeResponse),
    PendingAway(QueryPendingAwayResponse),
    Timeline(QueryTimelineResponse),
    SegmentDetail(QuerySegmentDetailResponse),
    EntityDetail(QueryEntityDetailResponse),
}
#[derive(Debug)]
enum Stage {
    Annotations(Box<annotations::AnnotationRead>),
    Facts {
        ordered: facts::OrderedFacts,
        limit: usize,
    },
    FinalizeFacts(Box<facts::FinalizeFacts>),
    Scan(Box<ScanState>),
    Aggregate(Box<AggregateState>),
    Complete,
}
#[derive(Debug)]
struct ScanState {
    driver: FactSweepDriver,
    output: Aggregation,
}
#[derive(Debug)]
struct AggregateState {
    segments: Vec<DerivedSegment>,
    cursor: usize,
    facts: pipeline::SegmentFacts,
    output: Aggregation,
}
#[derive(Debug)]
enum Aggregation {
    Day(DayAccumulator),
    Unclassified {
        groups: UnclassifiedAccumulator,
        calendar: DayWalker,
    },
    Range {
        groups: RangeAccumulator,
        calendar: DayWalker,
    },
    PendingAway(pending_away::PendingAwayAccumulator),
    Timeline {
        projection: TimelineProjection,
        request: QueryTimelineRequest,
    },
    SegmentDetail {
        projection: SegmentDetailProjection,
        request: QuerySegmentDetailRequest,
    },
    EntityDetail(EntityDetailAccumulator),
}
#[derive(Debug)]
pub struct QueryJob {
    limits: QueryLimits,
    snapshot: ReadSnapshot,
    range: QueryRange,
    reference_range: QueryRange,
    versions: QueryVersions,
    scan_range: QueryRange,
    web_read: Option<WebPurpose>,
    #[cfg(test)]
    web_read_batches: usize,
    progress: progress::ProgressSink,
    stage: Stage,
}
impl QueryJob {
    pub fn start(
        limits: QueryLimits,
        reader: &mut Option<ReadOnlyStore>,
        request: QueryRequest,
        rules: std::sync::Arc<quartz_domain::rules::registry::RuleSnapshot>,
        read_first_weekday: impl FnOnce() -> Result<quartz_schema::state::Weekday, ()>,
    ) -> Result<Self, RunQueryError> {
        Self::start_reading_zone(
            limits,
            reader,
            request,
            rules,
            jiff::tz::TimeZone::try_system,
            read_first_weekday,
        )
    }
    fn start_reading_zone(
        limits: QueryLimits,
        reader: &mut Option<ReadOnlyStore>,
        request: QueryRequest,
        rules: std::sync::Arc<quartz_domain::rules::registry::RuleSnapshot>,
        read: impl FnOnce() -> Result<jiff::tz::TimeZone, jiff::Error>,
        read_first_weekday: impl FnOnce() -> Result<quartz_schema::state::Weekday, ()>,
    ) -> Result<Self, RunQueryError> {
        Self::start_in_zone(
            limits,
            reader,
            request,
            rules,
            RunQueryError::system_time_zone(read)?,
            read_first_weekday,
        )
    }
    pub fn start_in_zone(
        limits: QueryLimits,
        reader: &mut Option<ReadOnlyStore>,
        request: QueryRequest,
        rules: std::sync::Arc<quartz_domain::rules::registry::RuleSnapshot>,
        zone: jiff::tz::TimeZone,
        read_first_weekday: impl FnOnce() -> Result<quartz_schema::state::Weekday, ()>,
    ) -> Result<Self, RunQueryError> {
        let web_read = match &request {
            QueryRequest::Unclassified(request)
                if request.group_by == quartz_schema::query::UnclassifiedGroupBy::Website =>
            {
                Some(WebPurpose::WebsiteOutput)
            }
            QueryRequest::Day(_) | QueryRequest::SegmentDetail(_) => {
                Some(WebPurpose::WebsiteOutput)
            }
            QueryRequest::Timeline(request)
                if request.detail != quartz_schema::query::TimelineDetail::Category =>
            {
                Some(WebPurpose::WebsiteOutput)
            }
            QueryRequest::Timeline(_)
            | QueryRequest::Range(_)
            | QueryRequest::Unclassified(_)
            | QueryRequest::EntityDetail(_) => Some(WebPurpose::ClassificationOnly),
            QueryRequest::PendingAway(_)
            | QueryRequest::Facts(_)
            | QueryRequest::Annotations(_) => None,
        }
        .filter(|&purpose| needs_web_rows(rules.classification().fields(), purpose));
        let mut snapshot = reader
            .take()
            .ok_or(RunQueryError::ReaderUnavailable)?
            .snapshot();
        match Self::prepare(
            limits,
            &mut snapshot,
            &request,
            rules,
            zone,
            read_first_weekday,
        ) {
            Ok(prepared) => Ok(Self {
                limits,
                snapshot,
                range: prepared.range,
                reference_range: prepared.reference_range,
                versions: prepared.versions,
                scan_range: prepared.scan_range,
                web_read,
                #[cfg(test)]
                web_read_batches: 0,
                progress: progress::ProgressSink::disabled(),
                stage: prepared.stage,
            }),
            Err(error) => {
                *reader = Some(
                    snapshot
                        .finish()
                        .map_err(|source| RunQueryError::Cleanup { source })?,
                );
                Err(error)
            }
        }
    }
    fn prepare(
        limits: QueryLimits,
        snapshot: &mut ReadSnapshot,
        request: &QueryRequest,
        rules: std::sync::Arc<quartz_domain::rules::registry::RuleSnapshot>,
        zone: jiff::tz::TimeZone,
        read_first_weekday: impl FnOnce() -> Result<quartz_schema::state::Weekday, ()>,
    ) -> Result<PreparedQuery, RunQueryError> {
        let facts = match request {
            QueryRequest::Facts(facts) => {
                let limit = match facts.limit {
                    None => FACTS_DEFAULT_LIMIT,
                    Some(value) => {
                        let value = usize::try_from(value)
                            .map_err(|_| RunQueryError::InvalidFactsRequest)?;
                        if value == 0 || value > FACTS_MAX_LIMIT {
                            return Err(RunQueryError::InvalidFactsRequest);
                        }
                        value
                    }
                };
                Some((facts.after, limit))
            }
            _ => None,
        };
        snapshot.begin()?;
        let settings = snapshot.settings()?;
        let mut first_weekday = None;
        let (range, mut prepared) = match request {
            QueryRequest::Day(day) => {
                let calendar =
                    DayCalendar::in_zone(day.local_date, settings.day_start_offset, zone.clone())?;
                (calendar.range, PreparedOutput::Day(calendar))
            }
            QueryRequest::EntityDetail(detail) => {
                let calendar = EntityCalendar::in_zone(
                    detail.local_date,
                    settings.day_start_offset,
                    zone.clone(),
                )?;
                (calendar.range, PreparedOutput::EntityDetail(calendar))
            }
            QueryRequest::Unclassified(request) => {
                if request.search.as_ref().is_some_and(|search| {
                    search.chars().count() > quartz_schema::query::UNCLASSIFIED_MAX_SEARCH_SCALARS
                }) {
                    return Err(RunQueryError::InvalidUnclassifiedRequest);
                }
                let calendar = DayWalker::new(
                    request.start_date,
                    request.end_date,
                    settings.day_start_offset,
                    zone.clone(),
                )?;
                (
                    calendar.range,
                    PreparedOutput::Unclassified {
                        calendar,
                        groups: UnclassifiedAccumulator::new(request),
                    },
                )
            }
            QueryRequest::Range(request) => {
                let calendar = DayWalker::new(
                    request.start_date,
                    request.end_date,
                    settings.day_start_offset,
                    zone.clone(),
                )?;
                if request.bucket == quartz_schema::query::RangeBucket::Week {
                    first_weekday = Some(FirstWeekday::resolve(
                        snapshot.first_day_of_week()?,
                        read_first_weekday,
                    )?);
                }
                let groups = RangeAccumulator::new(request, first_weekday)?;
                (calendar.range, PreparedOutput::Range { calendar, groups })
            }
            QueryRequest::PendingAway(away) => (
                DayCalendar::range_in_zone(
                    away.local_date,
                    settings.day_start_offset,
                    zone.clone(),
                )?,
                PreparedOutput::PendingAway,
            ),
            QueryRequest::Facts(request) => (
                QueryRange {
                    start: request
                        .local_date
                        .to_zoned_datetime(zone.clone())?
                        .timestamp()
                        .as_millisecond(),
                    end: request
                        .local_date
                        .tomorrow()?
                        .to_zoned_datetime(zone.clone())?
                        .timestamp()
                        .as_millisecond(),
                },
                PreparedOutput::Facts {
                    after: request.after,
                    limit: facts.ok_or(RunQueryError::InvalidFactsRequest)?.1,
                },
            ),
            QueryRequest::SegmentDetail(detail) => {
                detail
                    .end_utc_ms
                    .checked_sub(detail.start_utc_ms)
                    .filter(|duration| (1..=SEGMENT_DETAIL_MAX_SPAN_MS).contains(duration))
                    .ok_or(RunQueryError::InvalidDetailRange)?;
                jiff::Timestamp::from_millisecond(detail.start_utc_ms)
                    .map_err(|_| RunQueryError::InvalidDetailRange)?;
                jiff::Timestamp::from_millisecond(detail.end_utc_ms)
                    .map_err(|_| RunQueryError::InvalidDetailRange)?;
                (
                    QueryRange {
                        start: detail.start_utc_ms,
                        end: detail.end_utc_ms,
                    },
                    PreparedOutput::SegmentDetail(detail.clone()),
                )
            }
            QueryRequest::Annotations(request) => (
                QueryRange {
                    start: request.start_utc_ms,
                    end: request.end_utc_ms,
                },
                PreparedOutput::Annotations,
            ),
            QueryRequest::Timeline(request) => (
                QueryRange {
                    start: request.start_utc_ms,
                    end: request.end_utc_ms,
                },
                PreparedOutput::Timeline(request.clone()),
            ),
        };
        if !matches!(
            prepared,
            PreparedOutput::Range { .. } | PreparedOutput::Unclassified { .. }
        ) && (range.start >= range.end
            || range
                .end
                .checked_sub(range.start)
                .is_none_or(|duration| duration > MAX_QUERY_RANGE_MS))
        {
            return Err(RunQueryError::InvalidRange);
        }
        jiff::Timestamp::from_millisecond(range.start)?;
        jiff::Timestamp::from_millisecond(range.end)?;
        let reference_range = match request {
            QueryRequest::Day(day) => {
                EntityCalendar::in_zone(day.local_date, settings.day_start_offset, zone.clone())?
                    .range
            }
            QueryRequest::EntityDetail(detail) => match &detail.entity {
                quartz_schema::query::DetailEntity::App { .. } => {
                    if detail.reference_range.is_some() {
                        return Err(RunQueryError::InvalidDocumentRef);
                    }
                    range
                }
                quartz_schema::query::DetailEntity::Document { .. } => {
                    let supplied = detail
                        .reference_range
                        .ok_or(RunQueryError::InvalidDocumentRef)?;
                    let reference = QueryRange {
                        start: supplied.start_utc_ms,
                        end: supplied.end_utc_ms,
                    };
                    if reference.start > range.start
                        || reference.end < range.end
                        || reference
                            .end
                            .checked_sub(reference.start)
                            .is_none_or(|duration| {
                                !(1..=MAX_DOCUMENT_REFERENCE_MS).contains(&duration)
                            })
                    {
                        return Err(RunQueryError::InvalidDocumentRef);
                    }
                    jiff::Timestamp::from_millisecond(reference.start)
                        .map_err(|_| RunQueryError::InvalidDocumentRef)?;
                    jiff::Timestamp::from_millisecond(reference.end)
                        .map_err(|_| RunQueryError::InvalidDocumentRef)?;
                    reference
                }
            },
            _ => range,
        };
        let (versions, reference_versions) = if facts.is_some() {
            (QueryVersions(String::new()), QueryVersions(String::new()))
        } else {
            let base = versions::VersionState {
                days: snapshot
                    .versions(reference_range)?
                    .into_iter()
                    .map(|fact| (fact.key, fact.version))
                    .collect(),
                settings,
                rule_hashes: rules.hashes().clone(),
                time_zone: zone.clone(),
            }
            .digest(reference_range)?;
            let bound = match first_weekday {
                Some(first) => first.bind_versions(&base),
                None => base.clone(),
            };
            (bound, base)
        };
        let entity = match request {
            QueryRequest::EntityDetail(detail) => Some(match &detail.entity {
                quartz_schema::query::DetailEntity::App { id } => EntitySelection::App { id: *id },
                quartz_schema::query::DetailEntity::Document { document_ref } => {
                    EntitySelection::Document {
                        identity: documents::DocumentReference::validate(
                            limits.max_document_reference_bytes,
                            document_ref,
                            quartz_schema::query::ReferenceRange {
                                start_utc_ms: reference_range.start,
                                end_utc_ms: reference_range.end,
                            },
                            &versions,
                        )?
                        .identity,
                    }
                }
            }),
            _ => None,
        };
        if let PreparedOutput::Range {
            groups: accumulator,
            calendar,
        } = &mut prepared
        {
            let reference = quartz_schema::query::ReferenceRange {
                start_utc_ms: reference_range.start,
                end_utc_ms: reference_range.end,
            };
            let response = QueryRangeResponse {
                time_zone: calendar.time_zone.clone(),
                day_start_offset_min: calendar.offset.minutes(),
                reference_range: Some(reference),
                buckets: Vec::new(),
                versions: versions.clone(),
                truncated: false,
            };
            accumulator.start_output(response, reference, reference_versions);
        }
        let stored_only = matches!(
            prepared,
            PreparedOutput::Annotations | PreparedOutput::Facts { .. }
        );
        let categories = if stored_only {
            Vec::new()
        } else {
            snapshot.categories()?
        };
        let mut scan_range = range;
        let output = match prepared {
            PreparedOutput::Annotations => {
                return Ok(PreparedQuery {
                    stage: Stage::Annotations(Box::new(annotations::AnnotationRead::new(
                        limits.max_response_bytes,
                        versions.clone(),
                    )?)),
                    scan_range,
                    range,
                    reference_range,
                    versions,
                });
            }
            PreparedOutput::Facts { after, limit } => {
                return Ok(PreparedQuery {
                    stage: Stage::Facts {
                        ordered: facts::OrderedFacts::new(after),
                        limit,
                    },
                    scan_range,
                    range,
                    reference_range,
                    versions,
                });
            }
            PreparedOutput::Day(calendar) => Aggregation::Day(DayAccumulator::new(calendar)),
            PreparedOutput::Unclassified {
                groups,
                mut calendar,
            } => {
                scan_range = calendar
                    .next_range()
                    .ok_or(RunQueryError::InvalidRangeRequest)?;
                Aggregation::Unclassified { groups, calendar }
            }
            PreparedOutput::Range {
                groups,
                mut calendar,
            } => {
                scan_range = calendar
                    .next_range()
                    .ok_or(RunQueryError::InvalidRangeRequest)?;
                Aggregation::Range { groups, calendar }
            }
            PreparedOutput::PendingAway => {
                Aggregation::PendingAway(pending_away::PendingAwayAccumulator::default())
            }
            PreparedOutput::Timeline(request) => Aggregation::Timeline {
                projection: TimelineProjection::default(),
                request,
            },
            PreparedOutput::SegmentDetail(request) => Aggregation::SegmentDetail {
                projection: SegmentDetailProjection::default(),
                request,
            },
            PreparedOutput::EntityDetail(calendar) => {
                Aggregation::EntityDetail(EntityDetailAccumulator::new(
                    entity.ok_or(RunQueryError::InvalidDocumentRef)?,
                    calendar,
                ))
            }
        };
        let stage = Stage::Scan(Box::new(ScanState {
            driver: FactSweepDriver::new(Pipeline::new(
                scan_range,
                classification::Classifier::new(rules, categories),
            )),
            output,
        }));
        Ok(PreparedQuery {
            stage,
            scan_range,
            range,
            reference_range,
            versions,
        })
    }
    /// Attaches a per-request progress sink for UI-initiated multi-day queries.
    pub fn with_progress(mut self, progress: progress::ProgressSink) -> Self {
        self.progress = progress;
        self
    }
    fn report_progress(&mut self, output: &Aggregation, done: u32, total: u32) {
        let partial = match output {
            Aggregation::Unclassified { groups, calendar } => Some((groups, calendar)),
            _ => None,
        };
        let versions = &self.versions;
        let reference_range = quartz_schema::query::ReferenceRange {
            start_utc_ms: self.range.start,
            end_utc_ms: self.range.end,
        };
        self.progress.report_with(done, total, || {
            let (groups, calendar) = partial?;
            let (items, truncated) = groups.partial_items(reference_range, versions).ok()?;
            let page = quartz_schema::query::QueryUnclassifiedResponse {
                time_zone: calendar.time_zone.clone(),
                day_start_offset_min: calendar.offset.minutes(),
                reference_range: Some(reference_range),
                items,
                versions: versions.clone(),
                truncated,
            };
            fit_single_list(
                page,
                self.limits.max_response_bytes,
                |page| &mut page.items,
                |page| page.truncated = true,
            )
            .ok()
            .map(Box::new)
        });
    }
    /// The shell services capture writes between these bounded read/sweep turns.
    pub fn advance(&mut self) -> Result<Option<QueryResponse>, RunQueryError> {
        self.advance_timed(&mut QueryTimer::disabled())
    }
    #[cfg(test)]
    pub(crate) fn web_read_batches(&self) -> usize {
        self.web_read_batches
    }
    fn advance_timed(
        &mut self,
        timer: &mut QueryTimer<'_>,
    ) -> Result<Option<QueryResponse>, RunQueryError> {
        let stage = std::mem::replace(&mut self.stage, Stage::Complete);
        match stage {
            Stage::Annotations(mut read) => {
                let response = timer.measure(QueryStage::Read, || {
                    read.advance(&mut self.snapshot, self.range)
                })?;
                match response {
                    Some(response) => Ok(Some(QueryResponse::Annotations(response))),
                    None => {
                        self.stage = Stage::Annotations(read);
                        Ok(None)
                    }
                }
            }
            Stage::Facts { mut ordered, limit } => {
                match timer.measure(QueryStage::Read, || {
                    self.snapshot.read_fact_batch(self.range)
                })? {
                    Some(batch) => {
                        ordered.extend(batch);
                        self.stage = Stage::Facts { ordered, limit };
                        Ok(None)
                    }
                    None => {
                        let finalizer = timer.measure(QueryStage::PageEncode, || {
                            ordered.finalize(self.limits.max_response_bytes, limit)
                        })?;
                        self.stage = Stage::FinalizeFacts(Box::new(finalizer));
                        Ok(None)
                    }
                }
            }
            Stage::FinalizeFacts(mut finalizer) => {
                if timer.measure(QueryStage::PageEncode, || finalizer.advance())?
                    == facts::FinalizeProgress::More
                {
                    self.stage = Stage::FinalizeFacts(finalizer);
                    return Ok(None);
                }
                Ok(Some(QueryResponse::Facts(finalizer.finish())))
            }
            Stage::Scan(state) => {
                let ScanState { mut driver, output } = *state;
                #[cfg(test)]
                if driver.reading_web() {
                    self.web_read_batches += 1;
                }
                let Some(derived) = driver.advance(
                    &mut self.snapshot,
                    self.scan_range,
                    self.web_read.is_some(),
                    timer,
                )?
                else {
                    self.stage = Stage::Scan(Box::new(ScanState { driver, output }));
                    return Ok(None);
                };
                let derived = derived.primary;
                self.stage = Stage::Aggregate(Box::new(AggregateState {
                    segments: derived.segments,
                    cursor: 0,
                    facts: derived.facts,
                    output,
                }));
                Ok(None)
            }
            Stage::Aggregate(state) => {
                let AggregateState {
                    segments,
                    mut cursor,
                    mut output,
                    facts,
                } = *state;
                timer.measure(QueryStage::Aggregate, || {
                    let end = (cursor + QUERY_BATCH_ROWS).min(segments.len());
                    for segment in segments
                        .get(cursor..end)
                        .ok_or(RunQueryError::AdvanceQueryError)?
                    {
                        match &mut output {
                            Aggregation::Range { groups, .. } => groups.push(segment, &facts),
                            Aggregation::Day(day) => day.push(segment, &facts),
                            Aggregation::Unclassified { groups, .. } => {
                                groups.push(segment, &facts)
                            }
                            Aggregation::PendingAway(away) => away.push(segment),
                            Aggregation::SegmentDetail {
                                projection,
                                request,
                            } => projection.push(segment, &facts, request),
                            Aggregation::EntityDetail(detail) => detail.push(segment, &facts),
                            Aggregation::Timeline {
                                projection,
                                request,
                            } => projection.push(
                                segment,
                                &facts,
                                request.detail,
                                request.ms_per_pixel.0.get(),
                            ),
                        }
                    }
                    cursor = end;
                    Ok::<(), RunQueryError>(())
                })?;
                if cursor < segments.len() {
                    if let Aggregation::EntityDetail(detail) = &output {
                        self.report_progress(&output, detail.completed_days(), detail.total_days());
                    }
                    self.stage = Stage::Aggregate(Box::new(AggregateState {
                        segments,
                        cursor,
                        facts,
                        output,
                    }));
                    return Ok(None);
                }
                let calendar = match &mut output {
                    Aggregation::Unclassified { calendar, .. }
                    | Aggregation::Range { calendar, .. } => Some(calendar),
                    _ => None,
                };
                let next_day = calendar.and_then(|walker| {
                    let done = walker.completed_days();
                    let total = walker.total_days();
                    let range = walker.next_range()?;
                    Some((walker.date, range, done, total))
                });
                if let Some((next_date, range, done, total)) = next_day {
                    if let Aggregation::Range { groups, .. } = &mut output {
                        timer.measure(QueryStage::Aggregate, || groups.next_day(next_date))?;
                    }
                    self.scan_range = range;
                    self.snapshot.restart_scan();
                    self.report_progress(&output, done, total);
                    self.stage = Stage::Scan(Box::new(ScanState {
                        driver: FactSweepDriver::new(facts.into_pipeline(range, segments)),
                        output,
                    }));
                    return Ok(None);
                }
                let response =
                    timer.measure(QueryStage::Aggregate, || self.finish_aggregation(output))?;
                timer
                    .measure(QueryStage::PageEncode, || self.fit_response(response))
                    .map(Some)
            }
            Stage::Complete => Ok(None),
        }
    }
    fn finish_aggregation(&self, output: Aggregation) -> Result<QueryResponse, RunQueryError> {
        Ok(match output {
            Aggregation::Range { groups, .. } => {
                QueryResponse::Range(groups.finish(self.limits.max_response_bytes)?)
            }
            Aggregation::Unclassified { groups, calendar } => {
                let reference_range = quartz_schema::query::ReferenceRange {
                    start_utc_ms: self.range.start,
                    end_utc_ms: self.range.end,
                };
                let mut groups = groups.finish();
                let mut truncated = false;
                if groups.len() > UNCLASSIFIED_MAX_ITEMS {
                    groups.truncate(UNCLASSIFIED_MAX_ITEMS);
                    truncated = true;
                }
                let items = groups
                    .into_iter()
                    .map(|group| group.into_item(reference_range, &self.versions))
                    .collect::<Result<Vec<_>, _>>()?;
                QueryResponse::Unclassified(quartz_schema::query::QueryUnclassifiedResponse {
                    time_zone: calendar.time_zone.clone(),
                    day_start_offset_min: calendar.offset.minutes(),
                    reference_range: Some(reference_range),
                    items,
                    versions: self.versions.clone(),
                    truncated,
                })
            }
            Aggregation::Day(day) => {
                let aggregate = day.finish();
                let mut truncated = false;
                let mut applications = aggregate.ranking;
                if applications.len() > DAY_MAX_APPLICATIONS {
                    applications.truncate(DAY_MAX_APPLICATIONS);
                    truncated = true;
                }
                let mut raw_documents = aggregate.documents;
                if raw_documents.len() > DAY_MAX_DOCUMENTS {
                    raw_documents.truncate(DAY_MAX_DOCUMENTS);
                    truncated = true;
                }
                let documents = raw_documents
                    .into_iter()
                    .map(|entry| entry.into_rank(self.reference_range, &self.versions))
                    .collect::<Result<Vec<_>, _>>()?;
                let mut websites = aggregate.websites;
                if websites.len() > DAY_MAX_WEBSITES {
                    websites.truncate(DAY_MAX_WEBSITES);
                    truncated = true;
                }
                QueryResponse::Day(QueryDayResponse {
                    reference_range: Some(self.reference_range()),
                    documents,
                    metrics: aggregate.metrics,
                    hours: aggregate.calendar.hours,
                    applications,
                    websites,
                    versions: self.versions.clone(),
                    truncated,
                })
            }
            Aggregation::PendingAway(away) => {
                let mut ranges = away.finish();
                let mut truncated = false;
                if ranges.len() > PENDING_AWAY_MAX_RANGES {
                    ranges.truncate(PENDING_AWAY_MAX_RANGES);
                    truncated = true;
                }
                QueryResponse::PendingAway(QueryPendingAwayResponse {
                    ranges,
                    versions: self.versions.clone(),
                    truncated,
                })
            }
            Aggregation::SegmentDetail {
                projection: detail, ..
            } => {
                let (mut intervals, mut evidence) = detail.finish();
                let mut truncated = evidence.len() > 128;
                evidence.truncate(128);
                if intervals.len() > SEGMENT_DETAIL_MAX_INTERVALS {
                    intervals.truncate(SEGMENT_DETAIL_MAX_INTERVALS);
                    truncated = true;
                }
                let mut references = documents::PageDocumentReferences::new(
                    quartz_schema::query::ReferenceRange {
                        start_utc_ms: self.range.start,
                        end_utc_ms: self.range.end,
                    },
                    &self.versions,
                );
                for segment in &mut intervals {
                    references.attach(segment)?;
                }
                QueryResponse::SegmentDetail(QuerySegmentDetailResponse {
                    evidence,
                    reference_range: Some(self.reference_range()),
                    intervals,
                    versions: self.versions.clone(),
                    truncated,
                })
            }
            Aggregation::EntityDetail(detail) => {
                QueryResponse::EntityDetail(detail.finish(self.versions.clone()))
            }
            Aggregation::Timeline {
                projection,
                request,
            } => {
                const MAX_COMPACTION_ROUNDS: usize = 12;
                const MAX_COMPACTION_BUCKET_MS: u64 = 3_600_000;

                let mut response = QueryTimelineResponse {
                    reference_range: Some(self.reference_range()),
                    segments: projection.into_segments(),
                    versions: self.versions.clone(),
                    truncated: false,
                };
                let attach_references = |response: &mut QueryTimelineResponse| {
                    let mut references = documents::PageDocumentReferences::new(
                        quartz_schema::query::ReferenceRange {
                            start_utc_ms: self.range.start,
                            end_utc_ms: self.range.end,
                        },
                        &self.versions,
                    );
                    response
                        .segments
                        .iter_mut()
                        .try_for_each(|segment| references.attach(segment))
                };
                // Delay encoding oversized pages until we know which segments will be retained.
                let over_limit = response.segments.len() > TIMELINE_MAX_SEGMENTS;
                if !over_limit {
                    attach_references(&mut response)?;
                }

                let needs_compaction = request.detail != quartz_schema::query::TimelineDetail::Raw
                    && (over_limit
                        || JsonBytes::measure(&response)? > self.limits.max_response_bytes);

                if needs_compaction {
                    let mut bucket_ms = request.ms_per_pixel.0.get().max(1_000);
                    for _ in 0..MAX_COMPACTION_ROUNDS {
                        let before_len = response.segments.len();
                        let compacted = std::mem::take(&mut response.segments);
                        response.segments =
                            TimelineProjection::compact_by_pixel(compacted, bucket_ms);
                        if response.segments.len() <= TIMELINE_MAX_SEGMENTS
                            && JsonBytes::measure(&response)? <= self.limits.max_response_bytes
                        {
                            break;
                        }
                        if response.segments.len() == before_len
                            && bucket_ms >= MAX_COMPACTION_BUCKET_MS
                        {
                            break;
                        }
                        bucket_ms = bucket_ms.saturating_mul(2);
                    }
                }

                if response.segments.len() > TIMELINE_MAX_SEGMENTS {
                    response.segments.truncate(TIMELINE_MAX_SEGMENTS);
                    response.truncated = true;
                }
                if over_limit {
                    attach_references(&mut response)?;
                }
                QueryResponse::Timeline(response)
            }
        })
    }
    fn reference_range(&self) -> quartz_schema::query::ReferenceRange {
        quartz_schema::query::ReferenceRange {
            start_utc_ms: self.reference_range.start,
            end_utc_ms: self.reference_range.end,
        }
    }
    fn fit_response(&self, response: QueryResponse) -> Result<QueryResponse, RunQueryError> {
        Ok(match response {
            QueryResponse::Preview(_) | QueryResponse::Annotations(_) | QueryResponse::Facts(_) => {
                response
            }
            QueryResponse::Day(day) => {
                QueryResponse::Day(fit_day_response(day, self.limits.max_response_bytes)?)
            }
            QueryResponse::Timeline(timeline) => QueryResponse::Timeline(fit_single_list(
                timeline,
                self.limits.max_response_bytes,
                |r| &mut r.segments,
                |r| r.truncated = true,
            )?),
            QueryResponse::SegmentDetail(detail) => QueryResponse::SegmentDetail(fit_single_list(
                detail,
                self.limits.max_response_bytes,
                |r| &mut r.intervals,
                |r| r.truncated = true,
            )?),
            QueryResponse::EntityDetail(detail) => QueryResponse::EntityDetail(fit_two_lists(
                detail,
                self.limits.max_response_bytes,
                |r| &mut r.rules,
                |r| &mut r.extraction,
                |r| r.truncated = true,
            )?),
            QueryResponse::Range(range) => {
                QueryResponse::Range(fit_range_response(range, self.limits.max_response_bytes)?)
            }
            QueryResponse::Unclassified(unclassified) => {
                QueryResponse::Unclassified(fit_single_list(
                    unclassified,
                    self.limits.max_response_bytes,
                    |r| &mut r.items,
                    |r| r.truncated = true,
                )?)
            }
            QueryResponse::PendingAway(away) => QueryResponse::PendingAway(fit_single_list(
                away,
                self.limits.max_response_bytes,
                |r| &mut r.ranges,
                |r| r.truncated = true,
            )?),
        })
    }
    pub fn finish(self) -> Result<ReadOnlyStore, RunQueryError> {
        Ok(self.snapshot.finish()?)
    }
    pub fn run_measured(mut self) -> Result<CompletedQuery, RunQueryError> {
        let mut timings = QueryTimings::default();
        loop {
            if let Some(response) = self.advance_timed(&mut QueryTimer::record(&mut timings))? {
                let reader =
                    QueryTimer::record(&mut timings).measure(QueryStage::Read, || self.finish())?;
                return Ok(CompletedQuery {
                    response,
                    reader,
                    timings,
                });
            }
        }
    }
}

#[derive(Debug)]
pub struct CompletedQuery {
    pub response: QueryResponse,
    pub reader: ReadOnlyStore,
    pub timings: QueryTimings,
}

#[derive(Debug)]
struct PreparedQuery {
    stage: Stage,
    scan_range: QueryRange,
    range: QueryRange,
    reference_range: QueryRange,
    versions: QueryVersions,
}
#[derive(Debug)]
enum PreparedOutput {
    Annotations,
    Facts {
        after: Option<quartz_schema::facts::FactsCursor>,
        limit: usize,
    },
    Day(DayCalendar),
    Unclassified {
        groups: UnclassifiedAccumulator,
        calendar: DayWalker,
    },
    Range {
        groups: RangeAccumulator,
        calendar: DayWalker,
    },
    PendingAway,
    Timeline(QueryTimelineRequest),
    SegmentDetail(QuerySegmentDetailRequest),
    EntityDetail(EntityCalendar),
}

#[cfg(test)]
mod acceptance_tests;
