//! Temporary query fixtures; SQL and database mutation stay inside store.

use super::*;
use crate::query::calendar::DayCalendar;
#[cfg(test)]
use crate::store::enums::AvailabilityEndReason;
use crate::store::schema::{browser_streams, data_day_versions, domains, web_intervals};
use crate::store::versions::{UtcDay, VersionKey, VersionSource};
use crate::store::{
    enums::{
        ApplicationKind, ClockEndReason, DataSource, IntervalEndReason, IntervalKind, RunEndReason,
        TitleStatus,
    },
    rows::{ApplicationsRow, CaptureRunsRow, IntervalsRow, TitlesRow, WebIntervalsRow},
};
use crate::{
    data_directory::DataDirectory,
    query::{QueryJob, QueryRequest, QueryResponse, RunQueryError},
};
use quartz_domain::calendar::DayStartOffset;
use quartz_schema::query::QueryDayRequest;
#[cfg(test)]
use quartz_schema::query::{MillisecondsPerPixel, QueryTimelineRequest, TimelineDetail};

pub const FIXTURE_DATE: &str = "2025-01-02";
pub(super) const FACT_MS: i64 = 1000;
const FIXTURE_TITLE: &str = "private title fixture";
#[derive(Debug)]
pub struct QueryFixture {
    pub store: Store,
    pub start: i64,
    pub count: i64,
    pub directory: tempfile::TempDir,
}
#[derive(Debug, Clone, Copy)]
pub enum WebIntervalEnd {
    Closed(i64),
    Open(i64),
}

impl QueryFixture {
    pub fn new(count: i64) -> Self {
        let directory = tempfile::tempdir().expect("query fixture directory");
        let mut store =
            Store::open(&DataDirectory::new(directory.path())).expect("query fixture store");
        let calendar = DayCalendar::new(
            FIXTURE_DATE.parse().expect("fixture date"),
            DayStartOffset::MIDNIGHT,
        )
        .expect("fixture day");
        let start = calendar.range.start;
        store
            .writer
            .immediate_transaction::<_, diesel::result::Error, _>(|connection| {
                diesel::insert_into(capture_runs::table)
                    .values(CaptureRunsRow {
                        id: Some(1),
                        device_id: "query-test".into(),
                        win_session_id: 1,
                        app_version: "test".into(),
                        started_utc_ms: start,
                        confirmed_utc_ms: None,
                        ended_utc_ms: Some(calendar.range.end),
                        end_reason: Some(RunEndReason::Shutdown),
                    })
                    .execute(connection)?;
                diesel::insert_into(clock_segments::table)
                    .values(ClockSegmentsRow {
                        id: Some(1),
                        run_id: 1,
                        start_utc_ms: start,
                        start_mono_ms: 0,
                        confirmed_utc_ms: None,
                        confirmed_mono_ms: None,
                        end_utc_ms: Some(calendar.range.end),
                        end_mono_ms: Some(calendar.range.end - start),
                        end_reason: Some(ClockEndReason::RunEnd),
                    })
                    .execute(connection)?;
                diesel::insert_into(titles::table)
                    .values(TitlesRow {
                        id: Some(1),
                        text: FIXTURE_TITLE.into(),
                    })
                    .execute(connection)?;
                for id in 1..=count {
                    Self::insert_fact(connection, start, id)?;
                }
                Ok(())
            })
            .expect("fixture facts");
        store.seed_categories().expect("builtin categories");
        crate::rules::registry::RegistryShell::open(
            &mut store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("initial builtin rules");
        Self {
            store,
            start,
            count,
            directory,
        }
    }
    fn insert_fact(
        connection: &mut diesel::SqliteConnection,
        start: i64,
        id: i64,
    ) -> Result<(), diesel::result::Error> {
        diesel::insert_into(applications::table)
            .values(ApplicationsRow {
                id: Some(id),
                identity_key: format!("exe:c:/fixture/app-{id}.exe"),
                kind: ApplicationKind::Exe,
                exe_path: Some(format!("c:/fixture/app-{id}.exe")),
                aumid: None,
                exe_name: Some(format!("app-{id}.exe")),
                display_name: format!("Application {id}"),
                first_seen_utc_ms: start,
            })
            .execute(connection)?;
        let mono = (id - 1) * FACT_MS;
        diesel::insert_into(intervals::table)
            .values(IntervalsRow {
                id: Some(id),
                run_id: 1,
                sequence: id,
                clock_segment_id: 1,
                kind: IntervalKind::Window,
                no_foreground_reason: None,
                app_id: Some(id),
                window_instance_id: None,
                title_id: Some(1),
                title_status: TitleStatus::Ok,
                capture_level: enums::CaptureLevel::Full,
                privacy_rule_id: None,
                privacy_label_key: None,
                privacy_label: None,
                session_key: id,
                start_utc_ms: start + mono,
                start_mono_ms: mono,
                end_utc_ms: Some(start + mono + FACT_MS),
                end_mono_ms: Some(mono + FACT_MS),
                confirmed_utc_ms: None,
                confirmed_mono_ms: None,
                duration_ms: Some(FACT_MS),
                end_reason: Some(IntervalEndReason::Switch),
            })
            .execute(connection)?;
        Ok(())
    }
    pub fn fill_policy_inactive_tail(&mut self) {
        let end = clock_segments::table
            .select(clock_segments::end_utc_ms)
            .first::<Option<i64>>(&mut self.store.writer)
            .expect("clock")
            .expect("closed clock");
        let start = self.start + self.count * FACT_MS;
        diesel::insert_into(intervals::table)
            .values(IntervalsRow {
                id: Some(self.count + 1),
                run_id: 1,
                sequence: self.count + 1,
                clock_segment_id: 1,
                kind: IntervalKind::NoForeground,
                no_foreground_reason: Some(enums::NoForegroundReason::Empty),
                app_id: None,
                window_instance_id: None,
                title_id: None,
                title_status: TitleStatus::Empty,
                capture_level: enums::CaptureLevel::Full,
                privacy_rule_id: None,
                privacy_label_key: None,
                privacy_label: None,
                session_key: self.count + 1,
                start_utc_ms: start,
                start_mono_ms: start - self.start,
                end_utc_ms: Some(end),
                end_mono_ms: Some(end - self.start),
                confirmed_utc_ms: None,
                confirmed_mono_ms: None,
                duration_ms: Some(end - start),
                end_reason: Some(IntervalEndReason::Switch),
            })
            .execute(&mut self.store.writer)
            .expect("inactive tail");
    }
    #[cfg(test)]
    pub(crate) fn delete_policy_fact(&mut self, id: i64) {
        diesel::delete(intervals::table.filter(intervals::id.eq(id)))
            .execute(&mut self.store.writer)
            .expect("delete fact");
    }
    pub fn request_day(&self) -> QueryRequest {
        QueryRequest::Day(QueryDayRequest {
            local_date: FIXTURE_DATE.parse().expect("fixture date"),
        })
    }
    #[cfg(test)]
    pub(crate) fn request_timeline(&self) -> QueryRequest {
        QueryRequest::Timeline(QueryTimelineRequest {
            start_utc_ms: self.start,
            end_utc_ms: self.start + (self.count + 1) * FACT_MS,
            detail: TimelineDetail::Raw,
            ms_per_pixel: MillisecondsPerPixel(std::num::NonZeroU64::MIN),
        })
    }
    pub(crate) fn rules(&mut self) -> std::sync::Arc<quartz_domain::rules::registry::RuleSnapshot> {
        crate::rules::registry::RegistryShell::open(
            &mut self.store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("rules")
        .snapshots()
        .load()
    }
    pub fn start(&mut self, request: QueryRequest) -> QueryJob {
        let mut reader = self.store.take_query_reader();
        QueryJob::start(
            crate::store::test_support::QUERY_LIMITS,
            &mut reader,
            request,
            self.rules(),
            || Ok(quartz_schema::state::Weekday::Monday),
        )
        .expect("start snapshot query")
    }
    pub fn run(&mut self, request: QueryRequest) -> Result<QueryResponse, RunQueryError> {
        self.run_with_limits(crate::store::test_support::QUERY_LIMITS, request)
    }
    pub fn run_with_limits(
        &mut self,
        limits: crate::query::QueryLimits,
        request: QueryRequest,
    ) -> Result<QueryResponse, RunQueryError> {
        let mut reader = self.store.take_query_reader();
        match QueryJob::start(limits, &mut reader, request, self.rules(), || {
            Ok(quartz_schema::state::Weekday::Monday)
        }) {
            Ok(mut job) => {
                let result = loop {
                    match job.advance() {
                        Ok(Some(response)) => break Ok(response),
                        Ok(None) => {}
                        Err(error) => break Err(error),
                    }
                };
                self.store.return_query_reader(job.finish()?);
                result
            }
            Err(error) => {
                self.store
                    .return_query_reader(reader.expect("reader returned after rejected query"));
                Err(error)
            }
        }
    }
    pub fn append_fact(&mut self) {
        self.count += 1;
        let id = self.count;
        self.store
            .writer
            .immediate_transaction::<_, diesel::result::Error, _>(|connection| {
                Self::insert_fact(connection, self.start, id)
            })
            .expect("append fixture fact");
        self.bump_fact_version();
    }
    pub fn bump_fact_version(&mut self) {
        let day = self.start.div_euclid(UTC_DAY_MS);
        let version = diesel::insert_into(data_day_versions::table)
            .values((
                data_day_versions::source.eq(DataSource::Intervals),
                data_day_versions::utc_date.eq(day),
                data_day_versions::version.eq(1_i64),
            ))
            .on_conflict((data_day_versions::source, data_day_versions::utc_date))
            .do_update()
            .set(data_day_versions::version.eq(data_day_versions::version + 1_i64))
            .returning(data_day_versions::version)
            .get_result(&mut self.store.writer)
            .expect("bump fact version");
        self.store.pending_effects.days.insert(
            VersionKey {
                source: VersionSource(DataSource::Intervals.code()),
                day: UtcDay(day),
            },
            version,
        );
    }
    pub fn bump_metadata(&mut self) {
        let mut settings = crate::store::settings::Settings::new(&mut self.store.writer);
        let value = settings.metadata_version().expect("metadata query") + 1;
        settings
            .put_metadata_version(value)
            .expect("metadata update");
        self.store.pending_effects.metadata = Some(value);
    }
    #[cfg(test)]
    pub(crate) fn mask_idle(&mut self, start: i64, end: i64) {
        diesel::insert_into(availability_intervals::table)
            .values(AvailabilityIntervalsRow {
                id: None,
                run_id: 1,
                clock_segment_id: 1,
                reason: enums::AvailabilityReason::Idle,
                start_utc_ms: self.start + start,
                start_mono_ms: start,
                end_utc_ms: Some(self.start + end),
                end_mono_ms: Some(end),
                confirmed_utc_ms: None,
                confirmed_mono_ms: None,
                end_reason: Some(AvailabilityEndReason::Resumed),
                last_input_utc_ms: None,
                detected_utc_ms: None,
                threshold_ms: None,
                exception: None,
                policy_version: 1,
            })
            .execute(&mut self.store.writer)
            .expect("idle mask");
    }
    #[cfg(test)]
    pub(crate) fn mask_locked(&mut self, start: i64, end: i64) {
        self.mask_idle(start, end);
        diesel::update(
            availability_intervals::table
                .filter(availability_intervals::start_utc_ms.eq(self.start + start)),
        )
        .set(availability_intervals::reason.eq(enums::AvailabilityReason::Locked.code()))
        .execute(&mut self.store.writer)
        .expect("locked mask");
    }
    pub fn annotate(
        &mut self,
        id: u32,
        kind: quartz_schema::annotations::AnnotationKind,
        start: i64,
        end: i64,
        category: Option<quartz_schema::BuiltinCategory>,
    ) {
        self.store
            .create_annotations(
                quartz_schema::annotations::AnnotationsCreateRequest {
                    entities: vec![quartz_schema::annotations::CreateAnnotation {
                        uuid: quartz_schema::annotations::AnnotationId(
                            format!("abcdef00-0000-4000-8000-{id:012x}")
                                .parse()
                                .expect("annotation UUID"),
                        ),
                        kind,
                        values: quartz_schema::annotations::AnnotationValues {
                            start_utc_ms: self.start + start,
                            end_utc_ms: self.start + end,
                            category: category.map(|key| {
                                quartz_schema::annotations::AnnotationCategory::Builtin { key }
                            }),
                            label_preset: None,
                            label: (kind == quartz_schema::annotations::AnnotationKind::Note)
                                .then(|| "fixture".into()),
                            note: None,
                        },
                    }],
                },
                quartz_domain::capture::UtcInstant::try_from(self.start).expect("UTC"),
            )
            .expect("annotation write");
    }
    #[cfg(test)]
    pub(crate) fn open_last_fact(&mut self, confirmed_ms: i64) {
        diesel::update(intervals::table.filter(intervals::id.eq(self.count)))
            .set((
                intervals::end_utc_ms.eq(None::<i64>),
                intervals::end_mono_ms.eq(None::<i64>),
                intervals::confirmed_utc_ms.eq(Some(self.start + confirmed_ms)),
                intervals::confirmed_mono_ms.eq(Some(confirmed_ms)),
                intervals::duration_ms.eq(None::<i64>),
            ))
            .execute(&mut self.store.writer)
            .expect("open confirmed row");
    }
    #[cfg(test)]
    pub(crate) fn collapse_foreground_times(&mut self) {
        diesel::update(intervals::table)
            .set((
                intervals::start_utc_ms.eq(self.start),
                intervals::end_utc_ms.eq(Some(self.start + FACT_MS)),
                intervals::start_mono_ms.eq(0_i64),
                intervals::end_mono_ms.eq(Some(FACT_MS)),
            ))
            .execute(&mut self.store.writer)
            .expect("same timestamp foreground facts");
    }
    #[cfg(test)]
    pub(crate) fn hide_titles(&mut self) {
        self.redact_titles(enums::CaptureLevel::TitleHidden);
    }
    #[cfg(test)]
    pub(crate) fn redact_titles(&mut self, level: enums::CaptureLevel) {
        diesel::update(intervals::table)
            .set(intervals::capture_level.eq(crate::store::enums::SqlCode(level)))
            .execute(&mut self.store.writer)
            .expect("fixture capture level");
    }
    pub fn insert_web_interval(
        &mut self,
        stream_id: i64,
        interval_id: i64,
        start_offset: i64,
        end: WebIntervalEnd,
        domain: Option<&str>,
    ) {
        const LINK_STATUS_LINKED: i32 = 1;
        const WEB_LEVEL_FULL: i32 = 1;
        const AUDIBLE_SILENT: i32 = 0;
        const WEB_END_REASON_TAB_SWITCH: i32 = 1;

        diesel::insert_into(browser_streams::table)
            .values((
                browser_streams::id.eq(stream_id),
                browser_streams::browser.eq("chrome"),
                browser_streams::profile_instance_id.eq(format!("profile-{stream_id}")),
                browser_streams::extension_id.eq("fixture-ext"),
                browser_streams::first_seen_utc_ms.eq(self.start),
                browser_streams::last_seen_utc_ms.eq(self.start),
            ))
            .on_conflict_do_nothing()
            .execute(&mut self.store.writer)
            .expect("browser stream fixture");
        let domain_id = domain.map(|host| {
            diesel::insert_into(domains::table)
                .values(domains::host.eq(host))
                .on_conflict(domains::host)
                .do_update()
                .set(domains::host.eq(host))
                .returning(domains::id.assume_not_null())
                .get_result::<i64>(&mut self.store.writer)
                .expect("domain fixture")
        });
        let (end_utc_ms, confirmed_utc_ms, end_reason) = match end {
            WebIntervalEnd::Closed(end_offset) => (
                Some(self.start + end_offset),
                None,
                Some(WEB_END_REASON_TAB_SWITCH),
            ),
            WebIntervalEnd::Open(confirmed_offset) => {
                (None, Some(self.start + confirmed_offset), None)
            }
        };
        diesel::insert_into(web_intervals::table)
            .values(WebIntervalsRow {
                id: None,
                stream_id,
                interval_id,
                start_utc_ms: self.start + start_offset,
                end_utc_ms,
                confirmed_utc_ms,
                end_reason,
                domain_id,
                tab_title_id: None,
                tab_title_status: TitleStatus::Empty,
                tab_id: Some(1),
                browser_window_id: Some(1),
                navigation_id: None,
                audible: AUDIBLE_SILENT,
                link_status: LINK_STATUS_LINKED,
                web_level: WEB_LEVEL_FULL,
                privacy_rule_id: None,
                privacy_label_key: None,
                privacy_label: None,
            })
            .execute(&mut self.store.writer)
            .expect("web interval fixture");
    }
    pub fn bump_web_version(&mut self) {
        let day = self.start.div_euclid(UTC_DAY_MS);
        let version = diesel::insert_into(data_day_versions::table)
            .values((
                data_day_versions::source.eq(DataSource::Web),
                data_day_versions::utc_date.eq(day),
                data_day_versions::version.eq(1_i64),
            ))
            .on_conflict((data_day_versions::source, data_day_versions::utc_date))
            .do_update()
            .set(data_day_versions::version.eq(data_day_versions::version + 1_i64))
            .returning(data_day_versions::version)
            .get_result(&mut self.store.writer)
            .expect("bump web version");
        self.store.pending_effects.days.insert(
            VersionKey {
                source: VersionSource(DataSource::Web.code()),
                day: UtcDay(day),
            },
            version,
        );
    }
}
