use super::{PrecedentId, SuspectId};
use snafu::Snafu;

/// 配置、操作、事件或裁决不允许本次转换。
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum Error {
    #[snafu(transparent)]
    Configuration { source: ConfigurationError },
    #[snafu(transparent)]
    Operation { source: OperationError },
    #[snafu(transparent)]
    Event { source: EventError },
    #[snafu(transparent)]
    Judgment { source: JudgmentError },
}

/// CTDP configuration validation failures.
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum ConfigurationError {
    #[snafu(display("unsupported configuration version {version}"))]
    UnsupportedVersion { version: u32 },
    #[snafu(display("invalid protocol definition"))]
    InvalidDefinition,
    #[snafu(display("invalid hierarchy configuration"))]
    InvalidHierarchy,
    #[snafu(display("unit type must not be blank"))]
    InvalidUnitType,
    #[snafu(display("completed node {node} does not exist"))]
    UnknownNode { node: u64 },
    #[snafu(display("duration must be positive whole milliseconds within range"))]
    InvalidDuration,
    #[snafu(display("invalid reservation count"))]
    InvalidCount,
}

/// CTDP operation validation failures.
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum OperationError {
    #[snafu(display("object already exists"))]
    ObjectExists,
    #[snafu(display("object does not exist"))]
    UnknownObject,
    #[snafu(display("object is archived"))]
    Archived,
    #[snafu(display("object has an active task or reservation"))]
    Busy,
    #[snafu(display("no task is running"))]
    NoSession,
    #[snafu(display("no reservation is waiting"))]
    NoReservation,
    #[snafu(display("fixed task duration has not elapsed"))]
    TaskNotComplete,
    #[snafu(display("reservation deadline has elapsed"))]
    ReservationOverdue,
    #[snafu(display("deadline has not elapsed"))]
    NotDue,
    #[snafu(display("user judgment is pending"))]
    PendingJudgment,
    #[snafu(display("unexpected reservation signal"))]
    UnexpectedSignal,
}

/// CTDP event validation failures.
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum EventError {
    #[snafu(display("invalid logical day or event clock"))]
    InvalidContext,
    #[snafu(display("event clock precedes the active operation"))]
    TimeOrder,
    #[snafu(display("protocol arithmetic overflow"))]
    Overflow,
    #[snafu(display("event does not match the current state"))]
    InvalidEvent,
    #[snafu(display("signal is not supported by the ctdp foundation"))]
    UnsupportedSignal,
    #[snafu(display("invalid signal evidence or object"))]
    InvalidSignal,
}

/// CTDP judgment validation failures.
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum JudgmentError {
    #[snafu(display("precedent text must not be blank"))]
    InvalidPrecedentText,
    #[snafu(display("precedent text exceeds 2000 characters"))]
    PrecedentTextTooLong,
    #[snafu(display("generation precedent text exceeds 256 KiB"))]
    PrecedentBudgetExceeded,
    #[snafu(display("invalid machine condition reference"))]
    InvalidMachineCondition,
    #[snafu(display("precedent text already exists as {id}"))]
    PrecedentTextExists { id: PrecedentId },
    #[snafu(display("precedent id already exists as {id}"))]
    PrecedentIdExists { id: PrecedentId },
    #[snafu(display("precedent {id} is not in the current generation"))]
    UnknownPrecedent { id: PrecedentId },
    #[snafu(display("suspected event {id} does not exist"))]
    UnknownSuspect { id: SuspectId },
    #[snafu(display("suspected event {id} already exists"))]
    SuspectExists { id: SuspectId },
    #[snafu(display("suspected event {id} has already been judged"))]
    AlreadyJudged { id: SuspectId },
    #[snafu(display("judgment generation {actual} does not match current generation {expected}"))]
    StaleGeneration { expected: u64, actual: u64 },
}

impl From<crate::selfreg::common::ValidationError> for Error {
    fn from(_: crate::selfreg::common::ValidationError) -> Self {
        EventError::InvalidContext.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_errors_preserve_every_display_message() {
        let uuid = "00000000-0000-0000-0000-000000000001";
        let precedent = PrecedentId::new(uuid.parse().expect("request UUID"));
        let suspect = SuspectId::new(uuid.parse().expect("request UUID"));
        let cases: Vec<(Error, String)> = vec![
            (
                ConfigurationError::UnsupportedVersion { version: 9 }.into(),
                "unsupported configuration version 9".into(),
            ),
            (
                ConfigurationError::InvalidDefinition.into(),
                "invalid protocol definition".into(),
            ),
            (
                ConfigurationError::InvalidHierarchy.into(),
                "invalid hierarchy configuration".into(),
            ),
            (
                ConfigurationError::InvalidUnitType.into(),
                "unit type must not be blank".into(),
            ),
            (
                ConfigurationError::UnknownNode { node: 7 }.into(),
                "completed node 7 does not exist".into(),
            ),
            (
                ConfigurationError::InvalidDuration.into(),
                "duration must be positive whole milliseconds within range".into(),
            ),
            (
                ConfigurationError::InvalidCount.into(),
                "invalid reservation count".into(),
            ),
            (
                EventError::InvalidContext.into(),
                "invalid logical day or event clock".into(),
            ),
            (
                OperationError::ObjectExists.into(),
                "object already exists".into(),
            ),
            (
                OperationError::UnknownObject.into(),
                "object does not exist".into(),
            ),
            (OperationError::Archived.into(), "object is archived".into()),
            (
                OperationError::Busy.into(),
                "object has an active task or reservation".into(),
            ),
            (
                OperationError::NoSession.into(),
                "no task is running".into(),
            ),
            (
                OperationError::NoReservation.into(),
                "no reservation is waiting".into(),
            ),
            (
                OperationError::TaskNotComplete.into(),
                "fixed task duration has not elapsed".into(),
            ),
            (
                OperationError::ReservationOverdue.into(),
                "reservation deadline has elapsed".into(),
            ),
            (
                OperationError::NotDue.into(),
                "deadline has not elapsed".into(),
            ),
            (
                OperationError::PendingJudgment.into(),
                "user judgment is pending".into(),
            ),
            (
                OperationError::UnexpectedSignal.into(),
                "unexpected reservation signal".into(),
            ),
            (
                EventError::TimeOrder.into(),
                "event clock precedes the active operation".into(),
            ),
            (
                EventError::Overflow.into(),
                "protocol arithmetic overflow".into(),
            ),
            (
                EventError::InvalidEvent.into(),
                "event does not match the current state".into(),
            ),
            (
                EventError::UnsupportedSignal.into(),
                "signal is not supported by the ctdp foundation".into(),
            ),
            (
                EventError::InvalidSignal.into(),
                "invalid signal evidence or object".into(),
            ),
            (
                JudgmentError::InvalidPrecedentText.into(),
                "precedent text must not be blank".into(),
            ),
            (
                JudgmentError::InvalidMachineCondition.into(),
                "invalid machine condition reference".into(),
            ),
            (
                JudgmentError::PrecedentTextExists {
                    id: precedent.clone(),
                }
                .into(),
                format!("precedent text already exists as {uuid}"),
            ),
            (
                JudgmentError::PrecedentIdExists {
                    id: precedent.clone(),
                }
                .into(),
                format!("precedent id already exists as {uuid}"),
            ),
            (
                JudgmentError::UnknownPrecedent {
                    id: precedent.clone(),
                }
                .into(),
                format!("precedent {uuid} is not in the current generation"),
            ),
            (
                JudgmentError::UnknownSuspect {
                    id: suspect.clone(),
                }
                .into(),
                format!("suspected event {uuid} does not exist"),
            ),
            (
                JudgmentError::SuspectExists {
                    id: suspect.clone(),
                }
                .into(),
                format!("suspected event {uuid} already exists"),
            ),
            (
                JudgmentError::AlreadyJudged {
                    id: suspect.clone(),
                }
                .into(),
                format!("suspected event {uuid} has already been judged"),
            ),
            (
                JudgmentError::StaleGeneration {
                    expected: 3,
                    actual: 2,
                }
                .into(),
                "judgment generation 2 does not match current generation 3".into(),
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected, "{error:?}");
        }
    }
}
