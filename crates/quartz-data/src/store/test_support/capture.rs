//! Stored capture rows and fault injection for core persistence tests.

use super::super::rows::WindowInstancesRow;
use super::super::{
    Store,
    capture::ExecuteCaptureBatchError,
    enums,
    rows::{
        ApplicationsRow, AvailabilityIntervalsRow, CaptureGapsRow, CaptureRunsRow, ClockSegmentsRow,
    },
    schema::{
        applications, availability_intervals, capture_gaps, capture_runs, clock_segments,
        data_day_versions, domains, intervals, timed_policies, titles, window_instances,
    },
};
use crate::store::enums::IntegerCode as _;
use diesel::{connection::SimpleConnection, prelude::*};

/// Advances each durable confirmation independently of the persistence queue.
pub fn confirm_recovery_rows(
    store: &mut Store,
    confirmed: i64,
) -> Result<(), ExecuteCaptureBatchError> {
    diesel::update(availability_intervals::table)
        .set((
            availability_intervals::confirmed_utc_ms.eq(confirmed),
            availability_intervals::confirmed_mono_ms.eq(confirmed),
        ))
        .execute(&mut store.writer)?;
    diesel::update(clock_segments::table)
        .set((
            clock_segments::confirmed_utc_ms.eq(confirmed),
            clock_segments::confirmed_mono_ms.eq(confirmed),
        ))
        .execute(&mut store.writer)?;
    diesel::update(capture_runs::table)
        .set(capture_runs::confirmed_utc_ms.eq(confirmed))
        .execute(&mut store.writer)?;
    Ok(())
}

/// Sets an invalid monotonic timestamp for recovery validation.
pub fn corrupt_interval_start(store: &mut Store) -> Result<usize, ExecuteCaptureBatchError> {
    Ok(diesel::update(intervals::table)
        .set(intervals::start_mono_ms.eq(-7_i64))
        .execute(&mut store.writer)?)
}

/// Changes stored application display metadata without changing its identity.
pub fn rename_application(
    store: &mut Store,
    app_id: i64,
    name: &str,
) -> Result<usize, ExecuteCaptureBatchError> {
    Ok(
        diesel::update(applications::table.filter(applications::id.eq(app_id)))
            .set(applications::display_name.eq(name))
            .execute(&mut store.writer)?,
    )
}

/// Loads windows by generation.
pub fn windows_by_generation(
    store: &mut Store,
) -> Result<Vec<WindowInstancesRow>, ExecuteCaptureBatchError> {
    Ok(window_instances::table
        .order(window_instances::generation)
        .select(WindowInstancesRow::as_select())
        .load(&mut store.writer)?)
}

/// Loads application by id.
pub fn application_by_id(
    store: &mut Store,
    app_id: i64,
) -> Result<ApplicationsRow, ExecuteCaptureBatchError> {
    Ok(applications::table
        .filter(applications::id.eq(app_id))
        .select(ApplicationsRow::as_select())
        .first(&mut store.writer)?)
}

/// Loads windows.
pub fn windows(store: &mut Store) -> Result<Vec<WindowInstancesRow>, ExecuteCaptureBatchError> {
    Ok(window_instances::table
        .select(WindowInstancesRow::as_select())
        .load(&mut store.writer)?)
}

/// Loads application by identity.
pub fn application_by_identity(
    store: &mut Store,
    identity: String,
) -> Result<ApplicationsRow, ExecuteCaptureBatchError> {
    Ok(applications::table
        .filter(applications::identity_key.eq(identity))
        .select(ApplicationsRow::as_select())
        .first(&mut store.writer)?)
}

/// Counts stored application.
pub fn application_count(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(applications::table
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Counts stored window.
pub fn window_count(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(window_instances::table
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Counts stored retired window.
pub fn retired_window_count(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(window_instances::table
        .filter(window_instances::retired_utc_ms.is_not_null())
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Loads segments by id.
pub fn segments_by_id(
    store: &mut Store,
) -> Result<Vec<ClockSegmentsRow>, ExecuteCaptureBatchError> {
    Ok(clock_segments::table
        .order(clock_segments::id)
        .select(ClockSegmentsRow::as_select())
        .load::<ClockSegmentsRow>(&mut store.writer)?)
}

/// Loads availability in segment.
pub fn availability_in_segment(
    store: &mut Store,
    segment_id: i64,
) -> Result<Vec<AvailabilityIntervalsRow>, ExecuteCaptureBatchError> {
    Ok(availability_intervals::table
        .filter(availability_intervals::clock_segment_id.eq(segment_id))
        .select(AvailabilityIntervalsRow::as_select())
        .load::<AvailabilityIntervalsRow>(&mut store.writer)?)
}

/// Loads gaps in segment.
pub fn gaps_in_segment(
    store: &mut Store,
    segment_id: i64,
) -> Result<Vec<CaptureGapsRow>, ExecuteCaptureBatchError> {
    Ok(capture_gaps::table
        .filter(capture_gaps::clock_segment_id.eq(segment_id))
        .select(CaptureGapsRow::as_select())
        .load::<CaptureGapsRow>(&mut store.writer)?)
}

/// Counts stored titles.
pub fn titles_count(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(titles::table.count().get_result::<i64>(&mut store.writer)?)
}

/// Loads availability by id.
pub fn availability_by_id(
    store: &mut Store,
) -> Result<Vec<AvailabilityIntervalsRow>, ExecuteCaptureBatchError> {
    Ok(availability_intervals::table
        .order(availability_intervals::id)
        .select(AvailabilityIntervalsRow::as_select())
        .load::<AvailabilityIntervalsRow>(&mut store.writer)?)
}

/// Loads first run.
pub fn first_run(store: &mut Store) -> Result<CaptureRunsRow, ExecuteCaptureBatchError> {
    Ok(capture_runs::table
        .select(CaptureRunsRow::as_select())
        .first::<CaptureRunsRow>(&mut store.writer)?)
}

/// Loads availability version dates.
pub fn availability_version_dates(store: &mut Store) -> Result<Vec<i64>, ExecuteCaptureBatchError> {
    Ok(data_day_versions::table
        .filter(data_day_versions::source.eq(enums::DataSource::Availability))
        .select(data_day_versions::utc_date)
        .load::<i64>(&mut store.writer)?)
}

/// Loads availability confirmation.
pub fn availability_confirmation(
    store: &mut Store,
) -> Result<Option<i64>, ExecuteCaptureBatchError> {
    Ok(availability_intervals::table
        .select(availability_intervals::confirmed_mono_ms)
        .first::<Option<i64>>(&mut store.writer)?)
}

/// Loads run confirmation.
pub fn run_confirmation(store: &mut Store) -> Result<Option<i64>, ExecuteCaptureBatchError> {
    Ok(capture_runs::table
        .select(capture_runs::confirmed_utc_ms)
        .first::<Option<i64>>(&mut store.writer)?)
}

/// Loads segment confirmation.
pub fn segment_confirmation(store: &mut Store) -> Result<Option<i64>, ExecuteCaptureBatchError> {
    Ok(clock_segments::table
        .select(clock_segments::confirmed_mono_ms)
        .first::<Option<i64>>(&mut store.writer)?)
}

/// Counts stored gap.
pub fn gap_count(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(capture_gaps::table
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Counts titles count by text recovered.
pub fn titles_count_by_text_recovered(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(titles::table
        .filter(titles::text.eq("recovered title"))
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Loads gaps by id.
pub fn gaps_by_id(store: &mut Store) -> Result<Vec<CaptureGapsRow>, ExecuteCaptureBatchError> {
    Ok(capture_gaps::table
        .order(capture_gaps::id)
        .select(CaptureGapsRow::as_select())
        .load::<CaptureGapsRow>(&mut store.writer)?)
}

/// Counts titles count by text queued.
pub fn titles_count_by_text_queued(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(titles::table
        .filter(titles::text.eq("queued private title"))
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Loads availability by start.
pub fn availability_by_start(
    store: &mut Store,
) -> Result<Vec<AvailabilityIntervalsRow>, ExecuteCaptureBatchError> {
    Ok(availability_intervals::table
        .order(availability_intervals::start_utc_ms)
        .select(AvailabilityIntervalsRow::as_select())
        .load::<AvailabilityIntervalsRow>(&mut store.writer)?)
}

/// Loads gaps.
pub fn gaps(store: &mut Store) -> Result<Vec<CaptureGapsRow>, ExecuteCaptureBatchError> {
    Ok(capture_gaps::table
        .select(CaptureGapsRow::as_select())
        .load::<CaptureGapsRow>(&mut store.writer)?)
}

/// Loads first gap version.
pub fn first_gap_version(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(data_day_versions::table
        .filter(data_day_versions::source.eq(enums::DataSource::Gaps))
        .select(data_day_versions::version)
        .first::<i64>(&mut store.writer)?)
}

/// Loads first availability.
pub fn first_availability(
    store: &mut Store,
) -> Result<AvailabilityIntervalsRow, ExecuteCaptureBatchError> {
    Ok(availability_intervals::table
        .select(AvailabilityIntervalsRow::as_select())
        .first::<AvailabilityIntervalsRow>(&mut store.writer)?)
}

/// Loads first segment.
pub fn first_segment(store: &mut Store) -> Result<ClockSegmentsRow, ExecuteCaptureBatchError> {
    Ok(clock_segments::table
        .select(ClockSegmentsRow::as_select())
        .first::<ClockSegmentsRow>(&mut store.writer)?)
}

/// Counts stored idle interval.
pub fn idle_interval_count(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(availability_intervals::table
        .filter(availability_intervals::reason.eq(enums::AvailabilityReason::Idle.code()))
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Counts timed policies count by kind keep timing.
pub fn timed_policies_count_by_kind_keep_timing(
    store: &mut Store,
) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(timed_policies::table
        .filter(timed_policies::kind.eq(enums::TimedPolicyKind::KeepTiming.code()))
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Loads first idle interval.
pub fn first_idle_interval(
    store: &mut Store,
) -> Result<AvailabilityIntervalsRow, ExecuteCaptureBatchError> {
    Ok(availability_intervals::table
        .filter(availability_intervals::reason.eq(enums::AvailabilityReason::Idle.code()))
        .select(AvailabilityIntervalsRow::as_select())
        .first::<AvailabilityIntervalsRow>(&mut store.writer)?)
}

/// Counts timed policies count by kind privacy.
pub fn timed_policies_count_by_kind_privacy(
    store: &mut Store,
) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(timed_policies::table
        .filter(timed_policies::kind.eq(enums::TimedPolicyKind::Privacy.code()))
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Counts timed policies count by kind pause.
pub fn timed_policies_count_by_kind_pause(
    store: &mut Store,
) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(timed_policies::table
        .filter(timed_policies::kind.eq(enums::TimedPolicyKind::Pause.code()))
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Counts application count by identity.
pub fn application_count_by_identity(
    store: &mut Store,
    identity: String,
) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(applications::table
        .filter(applications::identity_key.eq(identity))
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Loads timed policies application id first app exemption.
pub fn timed_policies_application_id_first_app_exemption(
    store: &mut Store,
) -> Result<Option<i64>, ExecuteCaptureBatchError> {
    Ok(timed_policies::table
        .find(enums::TimedPolicyKind::AppExemption.code())
        .select(timed_policies::application_id)
        .first::<Option<i64>>(&mut store.writer)?)
}

/// Loads availability.
pub fn availability(
    store: &mut Store,
) -> Result<Vec<AvailabilityIntervalsRow>, ExecuteCaptureBatchError> {
    Ok(availability_intervals::table
        .select(AvailabilityIntervalsRow::as_select())
        .load::<AvailabilityIntervalsRow>(&mut store.writer)?)
}

/// Loads handle one history.
pub fn handle_one_history(
    store: &mut Store,
) -> Result<Vec<WindowInstancesRow>, ExecuteCaptureBatchError> {
    Ok(window_instances::table
        .filter(window_instances::hwnd.eq(1))
        .order(window_instances::generation)
        .select(WindowInstancesRow::as_select())
        .load(&mut store.writer)?)
}

/// Counts stored handle two.
pub fn handle_two_count(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(window_instances::table
        .filter(window_instances::hwnd.eq(2))
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Counts stored database error gap.
pub fn database_error_gap_count(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(capture_gaps::table
        .filter(capture_gaps::reason.eq(enums::GapReason::DatabaseError.code()))
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Loads handle two window.
pub fn handle_two_window(
    store: &mut Store,
) -> Result<WindowInstancesRow, ExecuteCaptureBatchError> {
    Ok(window_instances::table
        .filter(window_instances::hwnd.eq(2))
        .select(WindowInstancesRow::as_select())
        .first(&mut store.writer)?)
}

/// Loads domain host.
pub fn domain_host(store: &mut Store, domain_id: i64) -> Result<String, ExecuteCaptureBatchError> {
    Ok(domains::table
        .filter(domains::id.eq(domain_id))
        .select(domains::host)
        .first::<String>(&mut store.writer)?)
}

/// Loads title text.
pub fn title_text(store: &mut Store, title_id: i64) -> Result<String, ExecuteCaptureBatchError> {
    Ok(titles::table
        .filter(titles::id.eq(title_id))
        .select(titles::text)
        .first::<String>(&mut store.writer)?)
}

/// Loads web day zero version.
pub fn web_day_zero_version(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(data_day_versions::table
        .filter(data_day_versions::source.eq(enums::DataSource::Web))
        .filter(data_day_versions::utc_date.eq(0))
        .select(data_day_versions::version)
        .first::<i64>(&mut store.writer)?)
}

/// Counts stored domain.
pub fn domain_count(store: &mut Store) -> Result<i64, ExecuteCaptureBatchError> {
    Ok(domains::table
        .count()
        .get_result::<i64>(&mut store.writer)?)
}

/// Makes the capture connection reject writes.
pub fn make_read_only(store: &mut Store) -> Result<(), ExecuteCaptureBatchError> {
    Ok(super::super::raw::ConnectionSql::new(&mut store.writer).configure_reader()?)
}

/// Restores writes on the capture connection.
pub fn resume_writes(store: &mut Store) -> Result<(), ExecuteCaptureBatchError> {
    Ok(super::super::raw::ConnectionSql::new(&mut store.writer).resume_writes()?)
}

/// Stores malformed JSON for a selected setting.
pub fn corrupt_setting(
    store: &mut Store,
    key: super::super::settings::SettingKey,
    value: &str,
) -> Result<(), ExecuteCaptureBatchError> {
    Ok(super::super::settings::Settings::new(&mut store.writer).corrupt(key, value)?)
}

/// Installs a trigger that rejects capture gap repairs.
pub fn reject_gap_repairs(store: &mut Store) -> Result<(), ExecuteCaptureBatchError> {
    Ok(store.writer.batch_execute("CREATE TRIGGER fail_repair BEFORE INSERT ON capture_gaps BEGIN SELECT RAISE(ABORT, 'injected gap failure'); END;")?)
}

/// Removes the trigger that rejects capture gap repairs.
pub fn allow_gap_repairs(store: &mut Store) -> Result<(), ExecuteCaptureBatchError> {
    Ok(store.writer.batch_execute("DROP TRIGGER fail_repair;")?)
}

/// Identifies the corrupt monotonic timestamp column in recovery diagnostics.
pub fn interval_start_column() -> super::super::identifiers::ColumnName {
    super::super::identifiers::ColumnName::of(intervals::start_mono_ms)
}

/// Loads foreground intervals in insertion order.
pub fn intervals(
    store: &mut Store,
) -> Result<Vec<super::super::rows::IntervalsRow>, ExecuteCaptureBatchError> {
    use super::super::rows::IntervalsRow;
    Ok(intervals::table
        .order(intervals::id)
        .select(IntervalsRow::as_select())
        .load(&mut store.writer)?)
}
/// Loads browser intervals in insertion order.
pub fn web_intervals(
    store: &mut Store,
) -> Result<Vec<super::super::rows::WebIntervalsRow>, ExecuteCaptureBatchError> {
    use super::super::{rows::WebIntervalsRow, schema::web_intervals};
    Ok(web_intervals::table
        .order(web_intervals::id)
        .select(WebIntervalsRow::as_select())
        .load(&mut store.writer)?)
}
