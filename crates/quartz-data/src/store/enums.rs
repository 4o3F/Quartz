//! Stable integer encodings shared with migration enum_labels.

use super::{
    identifiers::{ColumnName, EnumName},
    schema,
};

use diesel::{
    deserialize::FromSqlRow,
    deserialize::{self, FromSql},
    expression::AsExpression,
    serialize::{self, IsNull, Output, ToSql},
    sql_types::Integer,
    sqlite::{Sqlite, SqliteValue},
};

pub use quartz_types::{
    AnnotationKind, AnnotationLabelPreset, AvailabilityEndReason, AvailabilityReason, CaptureLevel,
    CategoryTendency, ClockEndReason, GapReason, IdleException, IntervalEndReason,
    NoForegroundReason, PrivacyMode, RunEndReason, TimedPolicyKind, TitleStatus,
};

use num_enum::{IntoPrimitive, TryFromPrimitive};
use strum::{IntoStaticStr, VariantArray};

#[derive(Debug, snafu::Snafu)]
#[snafu(display("unknown {enum_name} code {code}"))]
pub struct DecodeEnumError {
    pub(super) enum_name: StoredEnumName,
    pub(super) code: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredEnumName {
    Schema(EnumName),
    ProtocolObjectsKind,
    ProtocolEventsKind,
    ProtocolEventsSource,
}

impl std::fmt::Display for StoredEnumName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Schema(name) => name.fmt(f),
            Self::ProtocolObjectsKind => f.write_str("protocol_objects.kind"),
            Self::ProtocolEventsKind => f.write_str("protocol_events.kind"),
            Self::ProtocolEventsSource => f.write_str("protocol_events.source"),
        }
    }
}

/// Column context attached to unknown integer codes.
pub trait EnumColumn {
    const COLUMN: StoredEnumName;
}

/// Stable encodings and labels derived from each enum's explicit variants.
pub trait IntegerCode:
    EnumColumn + Copy + Into<i32> + TryFrom<i32> + VariantArray + Into<&'static str> + 'static
{
    fn code(self) -> i32 {
        self.into()
    }
    fn label(self) -> &'static str {
        self.into()
    }
    fn write_sql(self, out: &mut Output<'_, '_, Sqlite>) -> serialize::Result {
        out.set_value(self.code());
        Ok(IsNull::No)
    }
    fn read_sql(value: SqliteValue<'_, '_, '_>) -> deserialize::Result<Self> {
        let code = <i32 as FromSql<Integer, Sqlite>>::from_sql(value)?;
        Self::try_from(code).map_err(|_| {
            DecodeEnumError {
                enum_name: Self::COLUMN,
                code,
            }
            .into()
        })
    }
}
impl<T> IntegerCode for T where
    T: EnumColumn + Copy + Into<i32> + TryFrom<i32> + VariantArray + Into<&'static str> + 'static
{
}

// Diesel's foreign traits require an implementation for each concrete enum type.
macro_rules! impl_integer_sql {
    ($($name:ty),+ $(,)?) => {
        $(
            impl serde::Serialize for $name {
                fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                    serializer.serialize_str(self.label())
                }
            }
            impl ToSql<Integer, Sqlite> for $name {
                fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, Sqlite>) -> serialize::Result {
                    self.write_sql(out)
                }
            }
            impl FromSql<Integer, Sqlite> for $name {
                fn from_sql(value: SqliteValue<'_, '_, '_>) -> deserialize::Result<Self> {
                    Self::read_sql(value)
                }
            }
        )+
    };
}

impl EnumColumn for RunEndReason {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::capture_runs::end_reason));
}

impl EnumColumn for ClockEndReason {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::clock_segments::end_reason));
}

/// Identity used to distinguish an application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, AsExpression, FromSqlRow)]
#[diesel(sql_type = Integer)]
#[derive(IntoPrimitive, TryFromPrimitive, VariantArray, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum ApplicationKind {
    /// Identified by its executable path.
    Exe = 1,
    /// Identified by its Windows application user model ID.
    Aumid = 2,
    /// Identified by its window class when application identity is unavailable.
    Unresolved = 3,
}

impl EnumColumn for ApplicationKind {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::applications::kind));
}

/// Whether a foreground interval represents a window or no foreground.
#[derive(Debug, Clone, Copy, PartialEq, Eq, AsExpression, FromSqlRow)]
#[diesel(sql_type = Integer)]
#[derive(IntoPrimitive, TryFromPrimitive, VariantArray, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum IntervalKind {
    Window = 1,
    NoForeground = 2,
}

impl EnumColumn for IntervalKind {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::intervals::kind));
}

impl EnumColumn for NoForegroundReason {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::intervals::no_foreground_reason));
}

impl EnumColumn for TitleStatus {
    const COLUMN: StoredEnumName = StoredEnumName::Schema(EnumName::SharedColumn(ColumnName::of(
        schema::intervals::title_status,
    )));
}

impl EnumColumn for CaptureLevel {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::intervals::capture_level));
}

impl EnumColumn for IntervalEndReason {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::intervals::end_reason));
}

impl EnumColumn for AvailabilityReason {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::availability_intervals::reason));
}

impl EnumColumn for AvailabilityEndReason {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::availability_intervals::end_reason));
}

impl EnumColumn for IdleException {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::availability_intervals::exception));
}

impl EnumColumn for CategoryTendency {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::categories::tendency));
}

impl EnumColumn for RuleSetKind {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::rule_sets::kind));
}

impl EnumColumn for RuleSetSource {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::rule_sets::source));
}

impl EnumColumn for AnnotationKind {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::annotations::kind));
}

impl EnumColumn for AnnotationLabelPreset {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::annotations::label_preset));
}

/// Fact source whose per-day version invalidates cached results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, AsExpression, FromSqlRow)]
#[diesel(sql_type = Integer)]
#[derive(IntoPrimitive, TryFromPrimitive, VariantArray, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum DataSource {
    Intervals = 1,
    /// Availability intervals.
    Availability = 2,
    /// Browser intervals.
    Web = 3,
    Annotations = 4,
    /// Capture gaps.
    Gaps = 5,
}

impl EnumColumn for DataSource {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::data_day_versions::source));
}

impl EnumColumn for GapReason {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::capture_gaps::reason));
}

impl EnumColumn for PrivacyMode {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::timed_policies::privacy_mode));
}

#[rustfmt::skip]
impl_integer_sql!(ApplicationKind, IntervalKind, DataSource);

pub use quartz_domain::capture::ConvertTitleStatusError;

pub(super) fn idle_exception_from_ending(
    reason: quartz_domain::capture::AvailabilityEndReason,
) -> Option<IdleException> {
    use quartz_domain::capture::AvailabilityEndReason as Reason;
    match reason {
        Reason::Exception(exception) => Some(exception),
        Reason::Resumed
        | Reason::Shutdown
        | Reason::CrashRecovered
        | Reason::ClockJump
        | Reason::MidnightSplit
        | Reason::PolicyChanged => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, AsExpression, FromSqlRow)]
#[diesel(sql_type = Integer)]
#[derive(IntoPrimitive, TryFromPrimitive, VariantArray, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub(super) enum ProtocolObjectKind {
    Chain = 1,
    Reservation = 2,
    Policy = 3,
}

impl EnumColumn for ProtocolObjectKind {
    const COLUMN: StoredEnumName = StoredEnumName::ProtocolObjectsKind;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, AsExpression, FromSqlRow)]
#[diesel(sql_type = Integer)]
#[derive(IntoPrimitive, TryFromPrimitive, VariantArray, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub(super) enum ProtocolEventKind {
    ChainCreated = 1,
    ChainUpdated = 2,
    ChainArchived = 3,
    ReservationCreated = 4,
    ReservationUpdated = 5,
    ReservationArchived = 6,
    SessionStarted = 7,
    SessionCompleted = 8,
    SessionAbandoned = 9,
    ReservationMade = 10,
    ReservationAdvanced = 11,
    ReservationFulfilled = 12,
    ReservationExpired = 13,
    ViolationSuspected = 14,
    JudgedFail = 15,
    JudgedAllow = 16,
    ChainReset = 17,
    PolicyCreated = 18,
    PolicyUpdated = 19,
    PolicyLit = 20,
    PoliciesExtinguished = 21,
    EvidenceRecorded = 22,
    SettlementDeferred = 23,
    PolicySettled = 24,
    HistoryRedacted = 25,
    PolicyStrengthened = 26,
    PolicyFrozen = 27,
    PolicyUnfrozen = 28,
    PolicyStrengthReset = 29,
    PolicyGroupCreated = 30,
    PolicyGroupMemberFailed = 31,
    PolicyGroupMemberRelit = 32,
}

impl EnumColumn for ProtocolEventKind {
    const COLUMN: StoredEnumName = StoredEnumName::ProtocolEventsKind;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, AsExpression, FromSqlRow)]
#[diesel(sql_type = Integer)]
#[derive(IntoPrimitive, TryFromPrimitive, VariantArray, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub(super) enum ProtocolEventSource {
    User = 1,
    Hotkey = 2,
    Tray = 3,
    Cli = 4,
    Monitor = 5,
    External = 6,
}

impl EnumColumn for ProtocolEventSource {
    const COLUMN: StoredEnumName = StoredEnumName::ProtocolEventsSource;
}

impl_integer_sql!(ProtocolObjectKind, ProtocolEventKind, ProtocolEventSource);

/// Diesel adapter for the stable integer code of a leaf value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, AsExpression, FromSqlRow)]
#[diesel(sql_type = Integer)]
pub struct SqlCode<T>(pub T);
impl<T> From<T> for SqlCode<T> {
    fn from(value: T) -> Self {
        Self(value)
    }
}
impl<T: IntegerCode + std::fmt::Debug> ToSql<Integer, Sqlite> for SqlCode<T> {
    fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, Sqlite>) -> serialize::Result {
        self.0.write_sql(out)
    }
}
impl<T: IntegerCode> FromSql<Integer, Sqlite> for SqlCode<T> {
    fn from_sql(value: SqliteValue<'_, '_, '_>) -> deserialize::Result<Self> {
        T::read_sql(value).map(Self)
    }
}
/// Diesel adapter preserving SQL NULL for an optional leaf value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, AsExpression, FromSqlRow)]
#[diesel(sql_type = diesel::sql_types::Nullable<Integer>)]
pub struct SqlOptionalCode<T>(pub Option<T>);
impl<T> From<T> for SqlOptionalCode<T> {
    fn from(value: T) -> Self {
        Self(Some(value))
    }
}
impl<T> From<Option<T>> for SqlOptionalCode<T> {
    fn from(value: Option<T>) -> Self {
        Self(value)
    }
}
impl<T: IntegerCode + std::fmt::Debug> ToSql<diesel::sql_types::Nullable<Integer>, Sqlite>
    for SqlOptionalCode<T>
{
    fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, Sqlite>) -> serialize::Result {
        match self.0 {
            Some(value) => value.write_sql(out),
            None => Ok(IsNull::Yes),
        }
    }
}
impl<T: IntegerCode> FromSql<diesel::sql_types::Nullable<Integer>, Sqlite> for SqlOptionalCode<T> {
    fn from_sql(value: SqliteValue<'_, '_, '_>) -> deserialize::Result<Self> {
        T::read_sql(value).map(|value| Self(Some(value)))
    }
    fn from_nullable_sql(value: Option<SqliteValue<'_, '_, '_>>) -> deserialize::Result<Self> {
        value.map(T::read_sql).transpose().map(Self)
    }
}
macro_rules! shared_sql_conversions {
    ($($name:ty),+ $(,)?) => { $(
        impl From<SqlCode<$name>> for $name { fn from(value: SqlCode<$name>) -> Self { value.0 } }
        impl From<SqlOptionalCode<$name>> for Option<$name> { fn from(value: SqlOptionalCode<$name>) -> Self { value.0 } }
    )+ };
}
shared_sql_conversions!(
    RunEndReason,
    ClockEndReason,
    NoForegroundReason,
    TitleStatus,
    CaptureLevel,
    IntervalEndReason,
    AvailabilityReason,
    AvailabilityEndReason,
    IdleException,
    CategoryTendency,
    AnnotationKind,
    AnnotationLabelPreset,
    GapReason,
    TimedPolicyKind,
    PrivacyMode
);

impl EnumColumn for TimedPolicyKind {
    const COLUMN: StoredEnumName =
        StoredEnumName::Schema(EnumName::column(schema::timed_policies::kind));
}

pub(super) use quartz_types::{RuleKind as RuleSetKind, RuleSetSource};
shared_sql_conversions!(RuleSetKind, RuleSetSource);
