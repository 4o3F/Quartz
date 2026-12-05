use crate::store::enums;
use quartz_domain::facts::{ClockSegmentId, FactId};

#[derive(Debug, Clone, Copy)]
pub(in crate::store) struct StartCursor<Id> {
    pub(super) start_utc_ms: i64,
    pub(super) id: Id,
}
impl<Id> StartCursor<Id> {
    pub(super) fn initial(id: Id) -> Self {
        Self {
            start_utc_ms: i64::MIN,
            id,
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub(in crate::store) struct StoredRunId(pub(super) i64);
#[derive(Debug, Clone, Copy)]
pub(in crate::store) struct AvailabilityCursor {
    pub(super) run: StoredRunId,
    pub(super) reason: Option<enums::AvailabilityReason>,
}
#[derive(Debug, Clone, Copy)]
pub(in crate::store) enum ScanCursor {
    Runs(StartCursor<FactId>),
    TimedPolicies,
    Clock(StartCursor<ClockSegmentId>),
    ForegroundClosed(StartCursor<FactId>),
    ForegroundOpen(StoredRunId),
    AvailabilityClosed(StartCursor<FactId>),
    AvailabilityOpen(AvailabilityCursor),
    Gaps(StartCursor<FactId>),
    Annotations(StartCursor<FactId>),
    Done,
}
impl ScanCursor {
    pub(in crate::store) fn initial() -> Self {
        Self::Runs(StartCursor::initial(FactId::from(i64::MIN)))
    }

    pub(super) fn next(self) -> Self {
        match self {
            Self::Runs(_) => Self::Clock(StartCursor::initial(ClockSegmentId(i64::MIN))),
            Self::TimedPolicies => Self::Done,
            Self::Clock(_) => {
                Self::ForegroundClosed(StartCursor::initial(FactId::from(i64::from(i32::MIN))))
            }
            Self::ForegroundClosed(_) => Self::ForegroundOpen(StoredRunId(i64::from(i32::MIN))),
            Self::ForegroundOpen(_) => {
                Self::AvailabilityClosed(StartCursor::initial(FactId::from(i64::from(i32::MIN))))
            }
            Self::AvailabilityClosed(_) => Self::AvailabilityOpen(AvailabilityCursor {
                run: StoredRunId(i64::MIN),
                reason: None,
            }),
            Self::AvailabilityOpen(_) => {
                Self::Gaps(StartCursor::initial(FactId::from(i64::from(i32::MIN))))
            }
            Self::Gaps(_) => Self::Annotations(StartCursor::initial(FactId::from(i64::MIN))),
            Self::Annotations(_) => Self::TimedPolicies,
            Self::Done => Self::Done,
        }
    }
}
