//! Persisted rows; integer enum columns use the stable encoded Rust types.

use super::{
    enums::{
        AnnotationKind, AnnotationLabelPreset, ApplicationKind, AvailabilityEndReason,
        AvailabilityReason, CaptureLevel, CategoryTendency, ClockEndReason, DataSource, GapReason,
        IdleException, IntervalEndReason, IntervalKind, NoForegroundReason, RuleSetKind,
        RuleSetSource, RunEndReason, TitleStatus,
    },
    schema::{
        annotations, applications, availability_intervals, browser_streams, capture_gaps,
        capture_runs, categories, clock_segments, data_day_versions, intervals, rule_set_versions,
        rule_sets, titles, web_intervals, window_instances,
    },
};
use diesel::{
    ExpressionMethods,
    prelude::{AsChangeset, Insertable, Queryable, Selectable},
    sqlite::Sqlite,
};

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = annotations)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct AnnotationsRow {
    pub id: Option<i64>,
    pub uuid: String,
    #[diesel(deserialize_as = crate::store::enums::SqlCode<AnnotationKind>, serialize_as = crate::store::enums::SqlCode<AnnotationKind>)]
    pub kind: AnnotationKind,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    pub category_id: Option<i64>,
    pub label: Option<String>,
    pub note: Option<String>,
    pub created_utc_ms: i64,
    pub updated_utc_ms: i64,
    #[diesel(deserialize_as = crate::store::enums::SqlOptionalCode<AnnotationLabelPreset>, serialize_as = crate::store::enums::SqlOptionalCode<AnnotationLabelPreset>)]
    pub label_preset: Option<AnnotationLabelPreset>,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = applications)]
#[diesel(check_for_backend(Sqlite))]
pub struct ApplicationsRow {
    pub id: Option<i64>,
    pub identity_key: String,
    pub kind: ApplicationKind,
    pub exe_path: Option<String>,
    pub aumid: Option<String>,
    pub exe_name: Option<String>,
    pub display_name: String,
    pub first_seen_utc_ms: i64,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = availability_intervals)]
#[diesel(check_for_backend(Sqlite))]
pub struct AvailabilityIntervalsRow {
    pub id: Option<i64>,
    pub run_id: i64,
    pub clock_segment_id: i64,
    #[diesel(deserialize_as = crate::store::enums::SqlCode<AvailabilityReason>, serialize_as = crate::store::enums::SqlCode<AvailabilityReason>)]
    pub reason: AvailabilityReason,
    pub start_utc_ms: i64,
    pub start_mono_ms: i64,
    pub end_utc_ms: Option<i64>,
    pub end_mono_ms: Option<i64>,
    pub confirmed_utc_ms: Option<i64>,
    pub confirmed_mono_ms: Option<i64>,
    #[diesel(deserialize_as = crate::store::enums::SqlOptionalCode<AvailabilityEndReason>, serialize_as = crate::store::enums::SqlOptionalCode<AvailabilityEndReason>)]
    pub end_reason: Option<AvailabilityEndReason>,
    pub last_input_utc_ms: Option<i64>,
    pub detected_utc_ms: Option<i64>,
    pub threshold_ms: Option<i64>,
    #[diesel(deserialize_as = crate::store::enums::SqlOptionalCode<IdleException>, serialize_as = crate::store::enums::SqlOptionalCode<IdleException>)]
    pub exception: Option<IdleException>,
    pub policy_version: i64,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = browser_streams)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct BrowserStreamsRow {
    pub id: Option<i64>,
    pub browser: String,
    pub profile_instance_id: String,
    pub extension_id: String,
    pub label: Option<String>,
    pub first_seen_utc_ms: i64,
    pub last_seen_utc_ms: i64,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = capture_gaps)]
#[diesel(check_for_backend(Sqlite))]
pub struct CaptureGapsRow {
    pub id: Option<i64>,
    pub run_id: i64,
    pub clock_segment_id: i64,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    pub start_mono_ms: i64,
    pub end_mono_ms: i64,
    #[diesel(deserialize_as = crate::store::enums::SqlCode<GapReason>, serialize_as = crate::store::enums::SqlCode<GapReason>)]
    pub reason: GapReason,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = capture_runs)]
#[diesel(check_for_backend(Sqlite))]
pub struct CaptureRunsRow {
    pub id: Option<i64>,
    pub device_id: String,
    pub win_session_id: i64,
    pub app_version: String,
    pub started_utc_ms: i64,
    pub confirmed_utc_ms: Option<i64>,
    pub ended_utc_ms: Option<i64>,
    #[diesel(deserialize_as = crate::store::enums::SqlOptionalCode<RunEndReason>, serialize_as = crate::store::enums::SqlOptionalCode<RunEndReason>)]
    pub end_reason: Option<RunEndReason>,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = categories)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct CategoriesRow {
    pub id: Option<i64>,
    pub uuid: String,
    pub parent_id: Option<i64>,
    pub builtin_key: Option<String>,
    pub name: Option<String>,
    pub color: String,
    #[diesel(deserialize_as = crate::store::enums::SqlCode<CategoryTendency>, serialize_as = crate::store::enums::SqlCode<CategoryTendency>)]
    pub tendency: CategoryTendency,
    pub sort_order: i64,
    pub archived: i32,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = clock_segments)]
#[diesel(check_for_backend(Sqlite))]
pub struct ClockSegmentsRow {
    pub id: Option<i64>,
    pub run_id: i64,
    pub start_utc_ms: i64,
    pub start_mono_ms: i64,
    pub confirmed_utc_ms: Option<i64>,
    pub confirmed_mono_ms: Option<i64>,
    pub end_utc_ms: Option<i64>,
    pub end_mono_ms: Option<i64>,
    #[diesel(deserialize_as = crate::store::enums::SqlOptionalCode<ClockEndReason>, serialize_as = crate::store::enums::SqlOptionalCode<ClockEndReason>)]
    pub end_reason: Option<ClockEndReason>,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = data_day_versions)]
#[diesel(primary_key(source, utc_date))]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct DataDayVersionsRow {
    pub source: DataSource,
    pub utc_date: i64,
    pub version: i64,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = intervals)]
#[diesel(check_for_backend(Sqlite))]
pub struct IntervalsRow {
    pub id: Option<i64>,
    pub run_id: i64,
    pub sequence: i64,
    pub clock_segment_id: i64,
    pub kind: IntervalKind,
    #[diesel(deserialize_as = crate::store::enums::SqlOptionalCode<NoForegroundReason>, serialize_as = crate::store::enums::SqlOptionalCode<NoForegroundReason>)]
    pub no_foreground_reason: Option<NoForegroundReason>,
    pub app_id: Option<i64>,
    pub window_instance_id: Option<i64>,
    pub title_id: Option<i64>,
    #[diesel(deserialize_as = crate::store::enums::SqlCode<TitleStatus>, serialize_as = crate::store::enums::SqlCode<TitleStatus>)]
    pub title_status: TitleStatus,
    #[diesel(deserialize_as = crate::store::enums::SqlCode<CaptureLevel>, serialize_as = crate::store::enums::SqlCode<CaptureLevel>)]
    pub capture_level: CaptureLevel,
    pub privacy_rule_id: Option<String>,
    pub privacy_label_key: Option<String>,
    pub privacy_label: Option<String>,
    pub session_key: i64,
    pub start_utc_ms: i64,
    pub start_mono_ms: i64,
    pub end_utc_ms: Option<i64>,
    pub end_mono_ms: Option<i64>,
    pub confirmed_utc_ms: Option<i64>,
    pub confirmed_mono_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    #[diesel(deserialize_as = crate::store::enums::SqlOptionalCode<IntervalEndReason>, serialize_as = crate::store::enums::SqlOptionalCode<IntervalEndReason>)]
    pub end_reason: Option<IntervalEndReason>,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = rule_set_versions)]
#[diesel(primary_key(set_id, version))]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct RuleSetVersionsRow {
    pub set_id: i64,
    pub version: i64,
    pub content: String,
    pub content_hash: String,
    pub parent_version: Option<i64>,
    pub note: Option<String>,
    pub created_utc_ms: i64,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = rule_sets)]
#[diesel(treat_none_as_null = true)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct RuleSetsRow {
    pub id: Option<i64>,
    pub key: String,
    #[diesel(deserialize_as = super::enums::SqlCode<RuleSetKind>, serialize_as = super::enums::SqlCode<RuleSetKind>)]
    pub kind: RuleSetKind,
    pub parent_id: Option<i64>,
    #[diesel(deserialize_as = super::enums::SqlCode<RuleSetSource>, serialize_as = super::enums::SqlCode<RuleSetSource>)]
    pub source: RuleSetSource,
    pub builtin_revision: Option<i64>,
    pub name: String,
    pub enabled: i32,
    pub deleted_utc_ms: Option<i64>,
    pub sibling_order: i64,
    pub current_version: i64,
    pub chain_id: Option<i64>,
    pub created_utc_ms: i64,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = titles)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct TitlesRow {
    pub id: Option<i64>,
    pub text: String,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = window_instances)]
#[diesel(check_for_backend(Sqlite))]
pub struct WindowInstancesRow {
    pub id: Option<i64>,
    pub run_id: i64,
    pub app_id: i64,
    pub pid: i64,
    pub process_created_utc_ms: Option<i64>,
    pub hwnd: i64,
    pub generation: i64,
    pub retired_utc_ms: Option<i64>,
    pub window_class: Option<String>,
    pub first_seen_utc_ms: i64,
    pub last_seen_utc_ms: i64,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = web_intervals)]
#[diesel(check_for_backend(Sqlite))]
pub struct WebIntervalsRow {
    pub id: Option<i64>,
    pub stream_id: i64,
    pub interval_id: i64,
    pub start_utc_ms: i64,
    pub end_utc_ms: Option<i64>,
    pub confirmed_utc_ms: Option<i64>,
    pub end_reason: Option<i32>,
    pub domain_id: Option<i64>,
    pub tab_title_id: Option<i64>,
    #[diesel(deserialize_as = crate::store::enums::SqlCode<TitleStatus>, serialize_as = crate::store::enums::SqlCode<TitleStatus>)]
    pub tab_title_status: TitleStatus,
    pub tab_id: Option<i64>,
    pub browser_window_id: Option<i64>,
    pub navigation_id: Option<i64>,
    pub audible: i32,
    pub link_status: i32,
    pub web_level: i32,
    pub privacy_rule_id: Option<String>,
    pub privacy_label_key: Option<String>,
    pub privacy_label: Option<String>,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = super::schema::timed_policies)]
#[diesel(primary_key(kind))]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct TimedPoliciesRow {
    #[diesel(deserialize_as = super::enums::SqlCode<super::enums::TimedPolicyKind>, serialize_as = super::enums::SqlCode<super::enums::TimedPolicyKind>)]
    pub kind: super::enums::TimedPolicyKind,
    #[diesel(deserialize_as = super::enums::SqlOptionalCode<super::enums::PrivacyMode>, serialize_as = super::enums::SqlOptionalCode<super::enums::PrivacyMode>)]
    pub privacy_mode: Option<super::enums::PrivacyMode>,
    pub application_id: Option<i64>,
    pub started_utc_ms: i64,
    pub until_utc_ms: i64,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = super::schema::protocol_objects)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct ProtocolObjectsRow {
    pub id: Option<i64>,
    pub uuid: String,
    pub kind: super::enums::ProtocolObjectKind,
    pub name: String,
    pub config: String,
    pub parent_id: Option<i64>,
    pub created_utc_ms: i64,
    pub archived: i32,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = super::schema::protocol_events)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct ProtocolEventsRow {
    pub id: Option<i64>,
    pub uuid: String,
    pub request_uuid: String,
    pub object_id: i64,
    #[diesel(deserialize_as = super::enums::SqlCode<super::enums::ProtocolEventKind>, serialize_as = super::enums::SqlCode<super::enums::ProtocolEventKind>)]
    pub kind: super::enums::ProtocolEventKind,
    pub at_utc_ms: i64,
    pub created_utc_ms: i64,
    pub source: super::enums::ProtocolEventSource,
    pub external_source_id: Option<i64>,
    pub ref_event_id: Option<i64>,
    pub logical_date: Option<String>,
    pub payload: String,
    pub evidence_deleted: i32,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = super::schema::protocol_requests)]
#[diesel(primary_key(uuid))]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct ProtocolRequestsRow {
    pub uuid: String,
    pub request_hash: String,
    pub receipt: String,
    pub created_utc_ms: i64,
    pub external_source_id: Option<i64>,
}

#[derive(Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = super::schema::external_sources)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct ExternalSourcesRow {
    pub id: Option<i64>,
    pub uuid: String,
    pub name: String,
    pub secret_protected: Option<Vec<u8>>,
    pub key_generation: i64,
    pub scopes: String,
    pub rate_limit: String,
    pub enabled: i32,
    pub created_utc_ms: i64,
    pub rotated_utc_ms: Option<i64>,
    pub last_seen_utc_ms: Option<i64>,
    pub deleted_utc_ms: Option<i64>,
}

#[derive(Debug, Clone, Queryable, Selectable, Insertable, AsChangeset)]
#[diesel(table_name = rule_sets)]
#[diesel(treat_none_as_null = true)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct RuleSetChainRow {
    pub id: Option<i64>,
    pub chain_id: Option<i64>,
    pub chain_generation: Option<i64>,
}

/// Foreground columns consumed by the day and range decoder and its scan cursors.
#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = intervals)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct QueryForegroundRow {
    pub id: Option<i64>,
    pub run_id: i64,
    pub clock_segment_id: i64,
    pub kind: IntervalKind,
    pub app_id: Option<i64>,
    pub window_instance_id: Option<i64>,
    pub title_id: Option<i64>,
    #[diesel(deserialize_as = crate::store::enums::SqlCode<CaptureLevel>)]
    pub capture_level: CaptureLevel,
    pub start_utc_ms: i64,
    pub start_mono_ms: i64,
    pub end_utc_ms: Option<i64>,
    pub end_mono_ms: Option<i64>,
    pub confirmed_utc_ms: Option<i64>,
    pub confirmed_mono_ms: Option<i64>,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = applications)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct QueryApplicationRow {
    pub id: Option<i64>,
    pub identity_key: String,
    pub exe_name: Option<String>,
    pub display_name: String,
    pub aumid: Option<String>,
}

#[derive(Debug, Queryable, Selectable)]
#[diesel(table_name = annotations)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct QueryAnnotationRow {
    pub id: Option<i64>,
    pub uuid: String,
    #[diesel(deserialize_as = crate::store::enums::SqlCode<AnnotationKind>)]
    pub kind: AnnotationKind,
    pub start_utc_ms: i64,
    pub end_utc_ms: i64,
    pub category_id: Option<i64>,
}
