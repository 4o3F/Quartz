//! Isolated capture fixtures and persisted-state inspection.
pub use super::recovery::{LoadCaptureStartupError, LoadRecoverableRunError};

use super::*;
use crate::store::enums::IntegerCode as _;
use crate::store::{
    enums,
    rows::{CaptureRunsRow, WebIntervalsRow},
    schema::{
        availability_intervals, capture_gaps, capture_runs, clock_segments, intervals,
        timed_policies, web_intervals,
    },
};
use diesel::prelude::*;
use quartz_domain::capture::*;

/// Constructs the database rollback failure used to exercise capture retries.
pub fn rollback_error() -> ExecuteCaptureBatchError {
    diesel::result::Error::RollbackTransaction.into()
}

pub fn at(ms: u64) -> Timestamp {
    Timestamp {
        utc: UtcInstant::try_from(i64::try_from(ms).expect("test milliseconds")).expect("UTC"),
        mono: MonoInstant::from_millis(ms),
    }
}
pub fn metadata() -> RunMetadata {
    RunMetadata {
        device_id: "test-device".into(),
        win_session_id: WindowsSessionId::new(7),
        app_version: "test".into(),
    }
}
pub fn foreground(handle: u64, title: &str) -> CaptureEvent {
    CaptureEvent::Foreground {
        source: ObservationSource::Review,
        foreground: Foreground::Window {
            facts: Box::new(WindowFacts {
                handle: WindowHandle::new(handle),
                process: ProcessId::new(7),
                process_created_utc: Some(at(0).utc),
                class: "TestClass".into(),
                app: AppIdentity::Exe("c:\\app.exe".into()),
                metadata_source: MetadataSource::Process,
                exe_name: Some("app.exe".into()),
                display_name: "App".into(),
                title: Title::readable(title),
            }),
            privacy: PrivacyContext::default(),
        },
    }
}

pub struct Inspection {
    connection: SqliteConnection,
}
#[derive(Debug)]
pub struct RunInspection {
    pub end_reason: Option<RunEndReason>,
    pub ended_utc_ms: Option<i64>,
    pub confirmed_utc_ms: Option<i64>,
}
#[derive(Debug)]
pub struct TimedInspection {
    pub started_utc_ms: i64,
    pub until_utc_ms: i64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebIntervalInspection {
    pub stream_id: i64,
    pub interval_id: i64,
    pub start_utc_ms: i64,
    pub end_utc_ms: Option<i64>,
    pub confirmed_utc_ms: Option<i64>,
    pub end_reason: Option<i32>,
    pub domain: Option<String>,
    pub tab_title: Option<String>,
    pub tab_title_status: TitleStatus,
    pub tab_id: Option<i64>,
    pub browser_window_id: Option<i64>,
    pub audible: i32,
    pub link_status: i32,
    pub web_level: i32,
}
impl Inspection {
    pub fn open(directory: &std::path::Path) -> Self {
        Self {
            connection: SqliteConnection::establish(
                directory.join("quartz.db").to_str().expect("path"),
            )
            .expect("inspection connection"),
        }
    }
    pub fn run(&mut self, id: i64) -> RunInspection {
        let row = capture_runs::table
            .filter(capture_runs::id.eq(id))
            .select(CaptureRunsRow::as_select())
            .first::<CaptureRunsRow>(&mut self.connection)
            .expect("run");
        let end_reason = row.end_reason.map(|reason| match reason {
            enums::RunEndReason::Shutdown => RunEndReason::Shutdown,
            enums::RunEndReason::UserExit => RunEndReason::UserExit,
            enums::RunEndReason::CrashRecovered => RunEndReason::CrashRecovered,
            enums::RunEndReason::Update => RunEndReason::Update,
        });
        RunInspection {
            end_reason,
            ended_utc_ms: row.ended_utc_ms,
            confirmed_utc_ms: row.confirmed_utc_ms,
        }
    }
    pub fn interval_count(&mut self) -> i64 {
        intervals::table
            .count()
            .get_result(&mut self.connection)
            .expect("interval count")
    }
    pub fn open_clock_count(&mut self) -> i64 {
        clock_segments::table
            .filter(clock_segments::end_utc_ms.is_null())
            .count()
            .get_result(&mut self.connection)
            .expect("open clock count")
    }
    pub fn overload_gap_count(&mut self) -> i64 {
        capture_gaps::table
            .filter(capture_gaps::reason.eq(enums::GapReason::EventOverload.code()))
            .count()
            .get_result(&mut self.connection)
            .expect("overload gap count")
    }
    pub fn policy_boundary_count(&mut self) -> i64 {
        intervals::table
            .filter(intervals::end_reason.eq(enums::IntervalEndReason::PolicyChanged.code()))
            .count()
            .get_result(&mut self.connection)
            .expect("policy boundary count")
    }
    pub fn idle_count(&mut self) -> i64 {
        self.availability_count(enums::AvailabilityReason::Idle)
    }
    pub fn pause_count(&mut self) -> i64 {
        self.availability_count(enums::AvailabilityReason::Paused)
    }
    fn availability_count(&mut self, reason: enums::AvailabilityReason) -> i64 {
        availability_intervals::table
            .filter(availability_intervals::reason.eq(crate::store::enums::SqlCode(reason)))
            .count()
            .get_result(&mut self.connection)
            .expect("availability count")
    }
    pub fn keep_timing(&mut self) -> Option<TimedInspection> {
        timed_policies::table
            .find(enums::TimedPolicyKind::KeepTiming.code())
            .select(crate::store::rows::TimedPoliciesRow::as_select())
            .first::<crate::store::rows::TimedPoliciesRow>(&mut self.connection)
            .optional()
            .expect("timed policy")
            .map(|row| TimedInspection {
                started_utc_ms: row.started_utc_ms,
                until_utc_ms: row.until_utc_ms,
            })
    }
    pub fn web_intervals(&mut self) -> Vec<WebIntervalInspection> {
        let rows = web_intervals::table
            .order(web_intervals::id)
            .select(WebIntervalsRow::as_select())
            .load::<WebIntervalsRow>(&mut self.connection)
            .expect("web intervals");
        rows.into_iter()
            .map(|row| {
                let domain = row.domain_id.map(|id| {
                    crate::store::schema::domains::table
                        .filter(crate::store::schema::domains::id.eq(id))
                        .select(crate::store::schema::domains::host)
                        .first::<String>(&mut self.connection)
                        .expect("domain host")
                });
                let tab_title = row.tab_title_id.map(|id| {
                    crate::store::schema::titles::table
                        .filter(crate::store::schema::titles::id.eq(id))
                        .select(crate::store::schema::titles::text)
                        .first::<String>(&mut self.connection)
                        .expect("tab title text")
                });
                WebIntervalInspection {
                    stream_id: row.stream_id,
                    interval_id: row.interval_id,
                    start_utc_ms: row.start_utc_ms,
                    end_utc_ms: row.end_utc_ms,
                    confirmed_utc_ms: row.confirmed_utc_ms,
                    end_reason: row.end_reason,
                    domain,
                    tab_title,
                    tab_title_status: row
                        .tab_title_status
                        .try_into()
                        .expect("capture title status"),
                    tab_id: row.tab_id,
                    browser_window_id: row.browser_window_id,
                    audible: row.audible,
                    link_status: row.link_status,
                    web_level: row.web_level,
                }
            })
            .collect()
    }
    pub fn inject_write_failure(&mut self) {
        use diesel::connection::SimpleConnection;
        self.connection.batch_execute("CREATE TRIGGER fail_runtime_write BEFORE UPDATE ON capture_runs BEGIN SELECT RAISE(ABORT, 'injected write failure'); END;").expect("inject failure");
    }
    pub fn restore_writes(&mut self) {
        use diesel::connection::SimpleConnection;
        self.connection
            .batch_execute("DROP TRIGGER fail_runtime_write;")
            .expect("restore writes");
    }
}

impl std::fmt::Debug for Inspection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inspection").finish_non_exhaustive()
    }
}
