//! Clock mapping and ordered capture boundaries.

use super::super::{
    AdvanceTimeError, CaptureEvent, CaptureGap, CaptureStep, CaptureWrite, ClockChange,
    ClockEndReason, Deadline, GapReason, MonoInstant, RunId, SegmentId, SegmentRange, StopChange,
    StopReason, TimeRange, Timestamp, ids::IdAllocator, limits, phase::Phase,
};
use super::{StepCaptureError, batch::BatchLedger};
#[derive(Debug)]
pub(super) struct ClockLedger {
    run: RunId,
    /// Last accepted fact boundary in the segment mapping.
    last_at: Timestamp,
    /// Raw reading used to evaluate UTC policy deadlines.
    observed: Timestamp,
    /// Startup boundary following any previously recorded stop notifications.
    startup_boundary: Timestamp,
    anchor: Timestamp,
    segment: SegmentId,
    maintenance_deadline: MonoInstant,
}
impl ClockLedger {
    pub(super) fn run(&self) -> RunId {
        self.run
    }
    pub(super) fn last_at(&self) -> Timestamp {
        self.last_at
    }
    pub(super) fn observed(&self) -> Timestamp {
        self.observed
    }
    pub(super) fn startup_boundary(&self) -> Timestamp {
        self.startup_boundary
    }
    pub(super) fn anchor(&self) -> Timestamp {
        self.anchor
    }
    pub(super) fn segment(&self) -> SegmentId {
        self.segment
    }
    pub(super) fn maintenance_deadline(&self) -> MonoInstant {
        self.maintenance_deadline
    }
    pub(super) fn observe(&mut self, at: Timestamp) {
        self.observed = at;
    }
    pub(super) fn set_startup_boundary(&mut self, at: Timestamp) {
        self.startup_boundary = at;
    }
    pub(super) fn maintain(&mut self, at: Timestamp) {
        self.maintenance_deadline = at.mono.advance(limits::CHECKPOINT_PERIOD);
    }

    pub(super) fn new(run: RunId, at: Timestamp, ids: &mut IdAllocator) -> Self {
        Self {
            run,
            last_at: at,
            observed: at,
            startup_boundary: at,
            anchor: at,
            segment: ids.segment(),
            maintenance_deadline: at.mono.advance(limits::CHECKPOINT_PERIOD),
        }
    }
    /// Uses one UTC mapping for all fact boundaries within the active segment.
    pub(super) fn ordered_boundary(&self, at: Timestamp) -> Result<Timestamp, AdvanceTimeError> {
        self.anchor.checked_project(at.mono)
    }
    pub(super) fn reopen(&mut self, at: Timestamp, ids: &mut IdAllocator) {
        self.segment = ids.segment();
        self.anchor = at;
        self.startup_boundary = at;
    }
}
#[derive(Debug, Clone, Copy)]
pub(super) struct SegmentPoint {
    pub segment: SegmentId,
    pub at: Timestamp,
}
impl ClockLedger {
    pub(super) fn position(&self, at: Timestamp) -> SegmentPoint {
        SegmentPoint {
            segment: self.segment,
            at,
        }
    }
}

impl ClockLedger {
    pub(super) fn change_reason(
        &self,
        at: Timestamp,
        event: &CaptureEvent,
        phase: &Phase,
    ) -> Option<ClockEndReason> {
        match event {
            CaptureEvent::ClockChanged(ClockChange::Resume) => Some(ClockEndReason::Resume),
            CaptureEvent::Stop(StopChange::End(StopReason::Suspended))
                if phase.reasons().contains(&StopReason::Suspended) =>
            {
                Some(ClockEndReason::Resume)
            }
            CaptureEvent::ClockChanged(ClockChange::TimeChange) if at.drifted_from(self.anchor) => {
                Some(ClockEndReason::TimeChange)
            }
            CaptureEvent::Shutdown
            | CaptureEvent::EventOverload
            | CaptureEvent::PersistenceGap { .. }
            | CaptureEvent::Committed(_)
            | CaptureEvent::BatchDiscarded(_) => None,
            _ if at.drifted_from(self.anchor) => Some(ClockEndReason::Drift),
            _ => None,
        }
    }
    pub(super) fn validate_input(
        &self,
        at: Timestamp,
        event: &CaptureEvent,
        ledger: &BatchLedger,
    ) -> Result<(), StepCaptureError> {
        if at.mono < self.last_at.mono {
            return Err(StepCaptureError::BackwardMonotonicTime);
        }
        if let CaptureEvent::Committed(batch) | CaptureEvent::BatchDiscarded(batch) = event
            && !ledger.accepts(*batch)
        {
            return Err(StepCaptureError::InvalidAcknowledgement);
        }
        let validate_time = || -> Result<(), AdvanceTimeError> {
            at.validate_capture()?;
            self.ordered_boundary(at)?.validate_capture()?;
            if let CaptureEvent::RegisterDeadline { deadline, .. } = event {
                deadline.mono_at(at)?;
            }
            if let CaptureEvent::SetTimedState(state) | CaptureEvent::RestoreTimedState(state) =
                event
            {
                i64::try_from(state.started)?;
                i64::try_from(state.until)?;
                let state = state.clone().normalized()?;
                Deadline::Utc(state.until).mono_at(at)?;
            }
            if let CaptureEvent::Idle(sample) = event {
                sample.validate(at)?;
            }
            if let CaptureEvent::PersistenceGap { lost_through, .. } = event {
                i64::try_from(lost_through.utc)?;
                self.ordered_boundary(Timestamp {
                    mono: lost_through.mono.max(self.anchor.mono),
                    ..*lost_through
                })?
                .validate_capture()?;
                if lost_through.mono > at.mono {
                    return Err(AdvanceTimeError::Monotonic);
                }
            }
            Ok(())
        };
        validate_time().map_err(|source| StepCaptureError::Time { source })
    }
    pub(super) fn record_startup_gap(&self, phase: &Phase, at: Timestamp, step: &mut CaptureStep) {
        if !phase.initialized() && phase.reasons().is_empty() {
            step.writes.push(CaptureWrite::RecordGap(CaptureGap {
                segment: self.segment,
                range: TimeRange {
                    start: self.startup_boundary,
                    end: at,
                },
                reason: GapReason::EventOverload,
            }));
        }
    }
    pub(super) fn append_coverage(
        &mut self,
        at: Timestamp,
        context: &mut CoverageStart,
        review_settled: bool,
        ended: bool,
        step: &mut CaptureStep,
    ) {
        if !step.writes.is_empty() {
            if review_settled {
                step.coverage.append(&mut context.previous_waiting);
            }
            let mut segment = context.previous_segment;
            let mut start = context.previous_at;
            for write in &step.writes {
                match write {
                    CaptureWrite::CloseClockSegment {
                        segment: closed,
                        at: end,
                        ..
                    } if *closed == segment => {
                        step.coverage.push(SegmentRange {
                            segment,
                            range: TimeRange { start, end: *end },
                        });
                    }
                    CaptureWrite::OpenClockSegment {
                        segment: opened,
                        at: boundary,
                    } => {
                        segment = *opened;
                        start = *boundary;
                    }
                    _ => {}
                }
            }
            if !ended {
                step.coverage.push(SegmentRange {
                    segment: self.segment,
                    range: TimeRange { start, end: at },
                });
            }
        }
        self.last_at = at;
    }
}

/// Coverage frontier before the current event changes clock segments or review ranges.
#[derive(Debug)]
pub(super) struct CoverageStart {
    previous_segment: SegmentId,
    previous_at: Timestamp,
    previous_waiting: Vec<SegmentRange>,
}
impl ClockLedger {
    pub(super) fn coverage_start(
        &self,
        at: Timestamp,
        waiting: Vec<SegmentRange>,
    ) -> CoverageStart {
        CoverageStart {
            previous_segment: self.segment,
            previous_at: at,
            previous_waiting: waiting,
        }
    }
}
