//! Direct conversion from stored capture fields to protocol records.

use super::{Fact, FactDetails, FactEndReason, FactKind, FactReason, ReadFactsError, enums};
use quartz_schema::{
    facts as wire,
    query::{ApplicationId, ClockSegmentId},
};

impl TryFrom<&Fact> for wire::FactRecord {
    type Error = ReadFactsError;

    fn try_from(value: &Fact) -> Result<Self, Self::Error> {
        let invalid = || ReadFactsError::InvalidRecord {
            kind: value.kind,
            id: value.id,
        };
        let fields = match value.kind {
            FactKind::Run => {
                let Some(FactDetails::Run {
                    device_id,
                    win_session_id,
                    app_version,
                }) = &value.details
                else {
                    return Err(invalid());
                };
                wire::FactFields::Run {
                    device_id: wire::CaptureDeviceId(device_id.clone()),
                    win_session_id: *win_session_id,
                    app_version: app_version.clone(),
                }
            }
            FactKind::ClockSegment => wire::FactFields::ClockSegment,
            FactKind::Foreground | FactKind::NoForeground => {
                let Some(FactDetails::Interval {
                    sequence,
                    session_key,
                    app_id,
                    window_instance_id,
                    privacy_rule_id,
                    privacy_label_key,
                    privacy_label,
                }) = &value.details
                else {
                    return Err(invalid());
                };
                let window = value.window.as_ref();
                let interval = wire::FactInterval {
                    no_foreground_reason: value.no_foreground_reason,
                    capture_level: value.capture_level.ok_or_else(invalid)?,
                    title_status: value.title_status.ok_or_else(invalid)?,
                    sequence: *sequence,
                    session_key: wire::FactSessionKey(*session_key),
                    app_id: app_id.map(ApplicationId),
                    window_instance_id: window_instance_id.map(wire::WindowInstanceId),
                    privacy_rule_id: privacy_rule_id.clone().map(wire::StoredPrivacyRuleId),
                    privacy_label_key: privacy_label_key.clone(),
                    privacy_label: privacy_label.clone(),
                    app_display_name: window.and_then(|window| window.display_name.clone()),
                    exe: window.and_then(|window| window.exe_path.clone()),
                    exe_name: window.and_then(|window| window.exe_name.clone()),
                    hwnd: window.and_then(|window| window.hwnd),
                    window_generation: window.and_then(|window| window.generation),
                    pid: window.and_then(|window| window.pid),
                    window_class: window.and_then(|window| window.window_class.clone()),
                    title: window.and_then(|window| window.title.clone()),
                };
                if matches!(value.kind, FactKind::Foreground) {
                    wire::FactFields::Foreground { interval }
                } else {
                    wire::FactFields::NoForeground { interval }
                }
            }
            FactKind::Availability => {
                let Some(FactDetails::Availability {
                    last_input_utc_ms,
                    detected_utc_ms,
                    threshold_ms,
                    policy_version,
                }) = &value.details
                else {
                    return Err(invalid());
                };
                let Some(FactReason::Availability(reason)) = value.reason else {
                    return Err(invalid());
                };
                wire::FactFields::Availability {
                    reason,
                    exception: value.exception,
                    last_input_utc_ms: *last_input_utc_ms,
                    detected_utc_ms: *detected_utc_ms,
                    threshold_ms: *threshold_ms,
                    policy_version: *policy_version,
                }
            }
            FactKind::CaptureGap => {
                let Some(FactReason::Gap(reason)) = value.reason else {
                    return Err(invalid());
                };
                wire::FactFields::CaptureGap { reason }
            }
            FactKind::TimedPolicy => wire::FactFields::TimedPolicy {
                policy_kind: value.policy_kind.ok_or_else(invalid)?,
                privacy_mode: value.privacy_mode,
                application_id: match &value.details {
                    Some(FactDetails::TimedPolicy { application_id }) => {
                        application_id.map(ApplicationId)
                    }
                    Some(FactDetails::Interval { .. })
                    | Some(FactDetails::Availability { .. })
                    | Some(FactDetails::Run { .. })
                    | None => None,
                },
            },
        };
        Ok(Self {
            fields,
            id: wire::FactRowId(value.id),
            run_id: value.run_id.map(wire::CaptureRunId),
            segment_id: value.segment_id.map(ClockSegmentId),
            start_utc_ms: value.start_utc_ms,
            end_utc_ms: value.end.closed(),
            confirmed_utc_ms: value.end.confirmed(),
            start_mono_ms: value.start_mono_ms,
            end_mono_ms: value.end_mono_ms,
            confirmed_mono_ms: value.confirmed_mono_ms,
            duration_ms: value.duration_ms,
            end_reason: value.end_reason.map(Into::into),
        })
    }
}

impl From<FactEndReason> for wire::FactEndReason {
    fn from(value: FactEndReason) -> Self {
        match value {
            FactEndReason::Run(enums::RunEndReason::Shutdown) => Self::Shutdown,
            FactEndReason::Run(enums::RunEndReason::UserExit) => Self::UserExit,
            FactEndReason::Run(enums::RunEndReason::CrashRecovered) => Self::CrashRecovered,
            FactEndReason::Run(enums::RunEndReason::Update) => Self::Update,
            FactEndReason::Clock(enums::ClockEndReason::TimeChange) => Self::TimeChange,
            FactEndReason::Clock(enums::ClockEndReason::Resume) => Self::Resume,
            FactEndReason::Clock(enums::ClockEndReason::Drift) => Self::Drift,
            FactEndReason::Clock(enums::ClockEndReason::RunEnd) => Self::RunEnd,
            FactEndReason::Clock(enums::ClockEndReason::CrashRecovered) => Self::CrashRecovered,
            FactEndReason::Interval(enums::IntervalEndReason::Switch) => Self::Switch,
            FactEndReason::Interval(enums::IntervalEndReason::Title) => Self::Title,
            FactEndReason::Interval(enums::IntervalEndReason::NoForeground) => Self::NoForeground,
            FactEndReason::Interval(enums::IntervalEndReason::Locked) => Self::Locked,
            FactEndReason::Interval(enums::IntervalEndReason::Suspended) => Self::Suspended,
            FactEndReason::Interval(enums::IntervalEndReason::Paused) => Self::Paused,
            FactEndReason::Interval(enums::IntervalEndReason::Disconnected) => Self::Disconnected,
            FactEndReason::Interval(enums::IntervalEndReason::Shutdown) => Self::Shutdown,
            FactEndReason::Interval(enums::IntervalEndReason::CrashRecovered) => {
                Self::CrashRecovered
            }
            FactEndReason::Interval(enums::IntervalEndReason::ClockJump) => Self::ClockJump,
            FactEndReason::Interval(enums::IntervalEndReason::MidnightSplit) => Self::MidnightSplit,
            FactEndReason::Interval(enums::IntervalEndReason::PolicyChanged) => Self::PolicyChanged,
            FactEndReason::Interval(enums::IntervalEndReason::CaptureGap) => Self::CaptureGap,
            FactEndReason::Availability(enums::AvailabilityEndReason::Resumed) => Self::Resumed,
            FactEndReason::Availability(enums::AvailabilityEndReason::Shutdown) => Self::Shutdown,
            FactEndReason::Availability(enums::AvailabilityEndReason::CrashRecovered) => {
                Self::CrashRecovered
            }
            FactEndReason::Availability(enums::AvailabilityEndReason::ClockJump) => Self::ClockJump,
            FactEndReason::Availability(enums::AvailabilityEndReason::MidnightSplit) => {
                Self::MidnightSplit
            }
            FactEndReason::Availability(enums::AvailabilityEndReason::PolicyChanged) => {
                Self::PolicyChanged
            }
        }
    }
}
