//! Shared capture values with stable persisted integer codes.

use num_enum::{IntoPrimitive, TryFromPrimitive};
use serde::{Deserialize, Serialize};
use strum::{IntoStaticStr, VariantArray};

/// Windows session identity supplied by the platform shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsSessionId(u32);
impl WindowsSessionId {
    pub fn new(value: u32) -> Self {
        Self(value)
    }
    pub fn get(self) -> u32 {
        self.0
    }
}

/// run end reason.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum RunEndReason {
    Shutdown = 1,
    UserExit = 2,
    /// The next startup closed the run at its last confirmed point.
    CrashRecovered = 3,
    Update = 4,
}

/// clock end reason.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum ClockEndReason {
    TimeChange = 1,
    Resume = 2,
    /// The UTC-to-monotonic mapping drifted.
    Drift = 3,
    /// The enclosing capture run ended.
    RunEnd = 4,
    /// Recovery closed the segment at its last confirmed point.
    CrashRecovered = 5,
}

/// no foreground reason.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum NoForegroundReason {
    /// There is no foreground window.
    Empty = 1,
    /// The foreground desktop cannot be identified.
    UnknownDesktop = 2,
}

/// title status.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum TitleStatus {
    /// Title text was read successfully.
    Ok = 1,
    /// The title is empty.
    Empty = 2,
    /// Reading the title failed.
    Unreadable = 3,
    /// The title exceeded the 4096 UTF-16-unit limit.
    Truncated = 4,
    /// Privacy policy discarded the title.
    Redacted = 5,
    /// Retention cleanup removed the title.
    Purged = 6,
}

/// capture level.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum CaptureLevel {
    /// Retain application identity and title.
    Full = 1,
    /// Retain application identity without the title.
    TitleHidden = 2,
    /// Retain only time bounds and the privacy rule snapshot.
    Excluded = 3,
}

/// interval end reason.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum IntervalEndReason {
    /// The foreground window changed.
    Switch = 1,
    /// The foreground title changed.
    Title = 2,
    NoForeground = 3,
    Locked = 4,
    Suspended = 5,
    Paused = 6,
    Disconnected = 7,
    Shutdown = 8,
    /// Recovery closed the interval at its last confirmed point.
    CrashRecovered = 9,
    /// The clock mapping changed.
    ClockJump = 10,
    /// A local midnight split preserves the shared session key.
    MidnightSplit = 11,
    /// The effective capture policy changed.
    PolicyChanged = 12,
    /// Capture stopped producing trustworthy facts.
    CaptureGap = 13,
}

/// availability reason.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum AvailabilityReason {
    Idle = 1,
    Locked = 2,
    Disconnected = 3,
    Suspended = 4,
    Paused = 5,
}

/// availability end reason.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum AvailabilityEndReason {
    /// The recorded availability state ended.
    Resumed = 1,
    Shutdown = 2,
    /// Recovery closed the interval at its last confirmed point.
    CrashRecovered = 3,
    /// The clock mapping changed.
    ClockJump = 4,
    /// A local midnight split ended this interval.
    MidnightSplit = 5,
    /// The effective availability policy changed.
    PolicyChanged = 6,
}

/// idle exception.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum IdleException {
    /// The user enabled keep-alive timing.
    #[serde(rename = "keep_alive")]
    #[strum(serialize = "keep_alive")]
    KeepTiming = 1,
    /// The foreground application is exempt from idle detection.
    AppExempt = 2,
    /// Audible playback suppresses idle detection.
    Audible = 3,
}

/// gap reason.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum GapReason {
    /// The event input exceeded its capacity.
    EventOverload = 1,
    /// The database write queue exceeded its capacity.
    WriteQueueOverload = 2,
    DatabaseError = 3,
}

/// timed policy kind.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum TimedPolicyKind {
    Pause = 1,
    Privacy = 2,
    KeepTiming = 3,
    AppExemption = 4,
    Audible = 5,
}

/// privacy mode.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
    Default,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum PrivacyMode {
    #[default]
    Normal = 1,
    Private = 2,
    NoTitles = 3,
}
