//! Pure capture decisions. Each step is one indivisible database transaction batch.
//!
//! The shell supplies clock readings, resolved system facts and one rule snapshot per
//! work unit. Logical row keys are scoped by run and resolved to database IDs by the
//! store. Observation state advances before persistence; the shell must retain whole
//! steps in [`WriteBacklog`] until acknowledged and report any discarded range as a gap.

mod backlog;
mod browser;
mod components;
mod core;
mod deadlines;
mod foreground;
mod idle;
mod ids;
pub mod limits;
mod model;
mod phase;
mod privacy;
mod recovery;
mod time;
mod timed;
mod window;

pub use backlog::{BacklogFailure, BacklogOutcome, StoredGap, WriteBacklog, WriteBatch};
pub use browser::{
    BrowserAudible, BrowserFamily, BrowserFocus, BrowserLink, BrowserSnapshot, BrowserStreamKey,
    BrowserStreamRef, BrowserTab, BrowserWindowState, WebLevel, link_browser_window,
    strip_browser_title_suffix,
};
pub use core::{
    CaptureCore, MonitoringForeground, MonitoringInput, StartCaptureError, StartedCapture,
    StepCaptureError,
};
pub use deadlines::{Deadline, DeadlineKind, DeadlineScheduler, SchedulerKind};
pub use idle::{
    ExceptionGrant, IdleDecision, IdleException, IdlePolicy, IdleRecord, IdleSample, IdleStatus,
    LastInput, ReadLastInputError,
};
pub use ids::{BatchId, RowId, RunId, SegmentId, SessionKey, WindowId};
pub use privacy::{
    BrowserContext, CaptureLevel, CapturedFields, PrivacyContext, PrivacyExplanation, PrivacyLabel,
    PrivacyMode, SystemSignal,
};
pub use recovery::{ConfirmedAvailability, ConfirmedInterval, ConfirmedSegment, RecoverableRun};
pub use time::{AdvanceTimeError, MonoInstant, TimeRange, Timestamp, UtcInstant};
pub use timed::{TimedPolicy, TimedPolicyKind, TimedState};
pub use window::{
    AppIdentity, InstanceGeneration, MetadataRefresh, MetadataSource, ProcessId, Title,
    TitleStatus, WindowFacts, WindowHandle, WindowInstance, WindowInstances,
};

pub use model::{
    AvailabilityEndReason, AvailabilityReason, CaptureEffect, CaptureEvent, CaptureGap,
    CaptureInput, CaptureParts, CaptureState, CaptureStep, CaptureWrite, Checkpoint, ClockChange,
    ClockEndReason, Foreground, ForegroundView, GapReason, HookTarget, IntervalEndReason,
    IntervalFact, NoForegroundReason, ObservationSource, OpenAvailability, OpenInterval,
    OpenWebInterval, PolicyObservation, RunEndReason, SegmentRange, SessionReadiness,
    SessionStatus, StopChange, StopReason, Timer, TitleActivity, WebEndReason,
};

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<CaptureCore>();
    assert_send_sync::<CaptureInput>();
    assert_send_sync::<CaptureStep>();
    assert_send_sync::<WriteBacklog>();
};

#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
