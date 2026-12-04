//! Shared database seeding helpers.
use crate::store::{
    enums::ApplicationKind,
    rows::{ApplicationsRow, CaptureRunsRow, ClockSegmentsRow},
    schema::{applications, capture_runs, clock_segments},
};
use crate::{
    DataDirectory,
    store::{
        Store,
        enums::{CaptureLevel, IntervalEndReason, IntervalKind, TitleStatus},
        rows::IntervalsRow,
        schema::intervals,
    },
};
use diesel::{NullableExpressionMethods, RunQueryDsl};
use quartz_domain::capture::limits::UTC_DAY_MS;
pub fn open_test_store() -> (tempfile::TempDir, DataDirectory, Store) {
    let temp = tempfile::tempdir().expect("isolated store directory");
    let directory = DataDirectory::new(temp.path());
    let store = Store::open(&directory).expect("open store");
    (temp, directory, store)
}
pub fn seed_parents(store: &mut Store) -> (i64, i64, i64) {
    let run_id = diesel::insert_into(capture_runs::table)
        .values(CaptureRunsRow {
            id: None,
            device_id: "device-1".into(),
            win_session_id: 1,
            app_version: "0.1.0".into(),
            started_utc_ms: 0,
            confirmed_utc_ms: Some(10 * UTC_DAY_MS),
            ended_utc_ms: None,
            end_reason: None,
        })
        .returning(capture_runs::id.assume_not_null())
        .get_result::<i64>(&mut store.writer)
        .expect("insert run");
    let clock_id = diesel::insert_into(clock_segments::table)
        .values(ClockSegmentsRow {
            id: None,
            run_id,
            start_utc_ms: 0,
            start_mono_ms: 0,
            confirmed_utc_ms: Some(10 * UTC_DAY_MS),
            confirmed_mono_ms: Some(10 * UTC_DAY_MS),
            end_utc_ms: None,
            end_mono_ms: None,
            end_reason: None,
        })
        .returning(clock_segments::id.assume_not_null())
        .get_result::<i64>(&mut store.writer)
        .expect("insert clock segment");
    let app_id = diesel::insert_into(applications::table)
        .values(ApplicationsRow {
            id: None,
            identity_key: "exe:editor.exe".into(),
            kind: ApplicationKind::Exe,
            exe_path: Some("C:\\editor.exe".into()),
            aumid: None,
            exe_name: Some("editor.exe".into()),
            display_name: "Editor".into(),
            first_seen_utc_ms: 0,
        })
        .returning(applications::id.assume_not_null())
        .get_result::<i64>(&mut store.writer)
        .expect("insert app");
    (run_id, clock_id, app_id)
}
pub fn insert_closed_interval(
    store: &mut Store,
    run_id: i64,
    clock_id: i64,
    app_id: i64,
    title_id: Option<i64>,
    span: std::ops::Range<i64>,
    capture_level: CaptureLevel,
) -> i64 {
    let std::ops::Range { start, end } = span;
    diesel::insert_into(intervals::table)
        .values(IntervalsRow {
            id: None,
            run_id,
            sequence: start,
            clock_segment_id: clock_id,
            kind: IntervalKind::Window,
            no_foreground_reason: None,
            app_id: Some(app_id),
            window_instance_id: None,
            title_id,
            title_status: if title_id.is_some() {
                TitleStatus::Ok
            } else {
                TitleStatus::Redacted
            },
            capture_level,
            privacy_rule_id: None,
            privacy_label_key: None,
            privacy_label: None,
            session_key: 1,
            start_utc_ms: start,
            start_mono_ms: start,
            end_utc_ms: Some(end),
            end_mono_ms: Some(end),
            confirmed_utc_ms: None,
            confirmed_mono_ms: None,
            duration_ms: Some(end - start),
            end_reason: Some(IntervalEndReason::Switch),
        })
        .returning(intervals::id.assume_not_null())
        .get_result::<i64>(&mut store.writer)
        .expect("insert interval")
}
