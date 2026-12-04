//! Delayed foreground review coverage and gap materialization.

use super::super::{
    AdvanceTimeError, CaptureEffect, CaptureGap, CaptureStep, CaptureWrite, GapReason,
    IntervalEndReason, IntervalFact, NoForegroundReason, OpenInterval, SegmentId, SegmentRange,
    TimeRange, Timestamp,
    ids::IdAllocator,
    phase::{GapSpan, Phase},
};
use super::clock::ClockLedger;
#[derive(Debug, Clone, Copy)]
struct WaitingRange {
    segment: SegmentId,
    range: TimeRange,
    reason: IntervalEndReason,
}
#[derive(Debug, Default)]
pub(super) struct GapLedger {
    ranges: Vec<WaitingRange>,
}
impl GapLedger {
    fn take(&mut self) -> Vec<WaitingRange> {
        std::mem::take(&mut self.ranges)
    }
    pub(super) fn clear(&mut self) {
        self.ranges.clear();
    }
    pub(super) fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }
    pub(super) fn coverage(&self) -> Vec<SegmentRange> {
        self.ranges
            .iter()
            .map(|waiting| SegmentRange {
                segment: waiting.segment,
                range: waiting.range,
            })
            .collect()
    }
    pub(super) fn finish_waiting(
        &mut self,
        phase: &mut Phase,
        segment: SegmentId,
        at: Timestamp,
        reason: IntervalEndReason,
    ) {
        if let Some(start) = phase.take_waiting()
            && at.mono > start.mono
        {
            self.ranges.push(WaitingRange {
                segment,
                range: TimeRange { start, end: at },
                reason,
            });
        }
    }
    pub(super) fn record_waiting_gaps(&mut self, step: &mut CaptureStep) {
        for WaitingRange { segment, range, .. } in self.take() {
            step.writes.push(CaptureWrite::RecordGap(CaptureGap {
                segment,
                range,
                reason: GapReason::EventOverload,
            }));
        }
    }
    pub(super) fn flush_waiting(
        &mut self,
        ids: &mut IdAllocator,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        for WaitingRange {
            segment,
            range,
            reason,
        } in self.take()
        {
            let session = ids.session();
            let pieces = range.split_midnights()?;
            for (index, piece) in pieces.iter().enumerate() {
                let row = OpenInterval {
                    id: ids.row(),
                    segment,
                    session,
                    start: piece.start,
                    fact: IntervalFact::NoForeground(NoForegroundReason::Empty),
                };
                let id = row.id;
                step.writes.push(CaptureWrite::OpenInterval(row));
                step.writes.push(CaptureWrite::CloseInterval {
                    id,
                    at: piece.end,
                    reason: if index + 1 == pieces.len() {
                        reason
                    } else {
                        IntervalEndReason::MidnightSplit
                    },
                });
            }
        }
        Ok(())
    }
}

impl GapLedger {
    pub(super) fn checkpoint(
        &mut self,
        phase: &mut Phase,
        clock: &ClockLedger,
        at: Timestamp,
        step: &mut CaptureStep,
    ) {
        if let Some(start) = phase.waiting()
            && start.mono < at.mono
        {
            self.finish_waiting(phase, clock.segment(), at, IntervalEndReason::CaptureGap);

            phase.mark_gap(GapSpan {
                since: at,
                reason: GapReason::EventOverload,
            });
            phase.request_review();
            step.effects.push(CaptureEffect::ReviewForeground);
        }
        // A review wait settled before a review succeeded is unknown coverage.
        self.record_waiting_gaps(step);
        if let Some(GapSpan {
            since: start,
            reason,
        }) = phase.gap()
            && start.mono < at.mono
        {
            step.writes.push(CaptureWrite::RecordGap(CaptureGap {
                segment: clock.segment(),
                range: TimeRange { start, end: at },
                reason,
            }));
            phase.mark_gap(GapSpan { since: at, reason });
        }
    }
}
