//! Availability masks, idle suppression and deferred restoration.

use super::super::{
    AdvanceTimeError, AvailabilityEndReason, AvailabilityReason, CaptureStep, CaptureWrite,
    IdleDecision, IdleRecord, IdleStatus, MonoInstant, OpenAvailability, ReadLastInputError, RowId,
    TimeRange, Timestamp, ids::IdAllocator,
};
use super::clock::SegmentPoint;
use std::collections::BTreeMap;
#[derive(Debug)]
pub(super) struct AvailabilityTracker {
    rows: BTreeMap<AvailabilityReason, OpenAvailability>,
    idle: IdleSuppression,
    pending: Vec<AvailabilityEvidence>,
}
impl AvailabilityTracker {
    pub(super) fn monitor_rows(&self) -> Vec<OpenAvailability> {
        self.rows.values().cloned().collect()
    }
    pub(super) fn new(at: Timestamp) -> Self {
        Self {
            rows: BTreeMap::new(),
            pending: Vec::new(),
            idle: IdleSuppression::Eligible {
                not_before: at.mono,
            },
        }
    }
    pub(super) fn open_ids(&self) -> Vec<RowId> {
        self.rows.values().map(|row| row.id).collect()
    }
    pub(super) fn evidence(&self) -> Vec<AvailabilityEvidence> {
        self.rows
            .values()
            .map(|row| AvailabilityEvidence {
                reason: row.reason,
                idle: row.idle,
            })
            .collect()
    }
    pub(super) fn apply_idle(
        &mut self,
        decision: IdleDecision,
        at: MonoInstant,
        anchor: MonoInstant,
    ) -> AvailabilityAction {
        if let IdleStatus::Failed(error) = decision.status {
            return AvailabilityAction::Preserve(error);
        }
        if let IdleStatus::Suppressed(exception) = decision.status {
            self.idle = IdleSuppression::Suppressed {
                until: decision.next_check_mono,
            };
            return AvailabilityAction::Close(AvailabilityEndReason::Exception(exception));
        }
        if let IdleSuppression::Suppressed { until } = self.idle {
            self.idle = IdleSuppression::Eligible {
                not_before: until.min(at),
            };
        }
        match decision.status {
            IdleStatus::Idle(mut record) => {
                if let IdleSuppression::Eligible { not_before } = self.idle {
                    record.start.mono = record.start.mono.max(not_before);
                }
                record.start.mono = record.start.mono.max(anchor);
                AvailabilityAction::Open(record)
            }
            IdleStatus::Active => AvailabilityAction::Close(AvailabilityEndReason::Resumed),
            IdleStatus::Failed(_) | IdleStatus::Suppressed(_) => {
                unreachable!("failure and suppression handled above")
            }
        }
    }
    pub(super) fn defer_reopen(&mut self) {
        let active: Vec<AvailabilityEvidence> = self
            .rows
            .values()
            .map(|row| AvailabilityEvidence {
                reason: row.reason,
                idle: row.idle,
            })
            .collect();
        self.rows.clear();
        for evidence in active {
            self.pending
                .retain(|pending| pending.reason != evidence.reason);
            self.pending.push(evidence);
        }
    }
    pub(super) fn restore(
        &mut self,
        position: SegmentPoint,
        ids: &mut IdAllocator,
        step: &mut CaptureStep,
    ) {
        for AvailabilityEvidence { reason, idle } in std::mem::take(&mut self.pending) {
            self.open(reason, position, idle, ids, step);
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub(super) struct AvailabilityEvidence {
    pub reason: AvailabilityReason,
    pub idle: Option<IdleRecord>,
}
impl AvailabilityTracker {
    pub(super) fn open(
        &mut self,
        reason: AvailabilityReason,
        position: SegmentPoint,
        idle: Option<IdleRecord>,
        ids: &mut IdAllocator,
        step: &mut CaptureStep,
    ) {
        if self.rows.contains_key(&reason) {
            return;
        }
        let row = OpenAvailability {
            id: ids.row(),
            segment: position.segment,
            reason,
            start: position.at,
            idle,
        };
        step.writes
            .push(CaptureWrite::OpenAvailability(row.clone()));
        self.rows.insert(reason, row);
    }
    pub(super) fn close(
        &mut self,
        reason: AvailabilityReason,
        at: Timestamp,
        end_reason: AvailabilityEndReason,
        ids: &mut IdAllocator,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        if let Some(mut row) = self.rows.remove(&reason) {
            let end = Timestamp {
                utc: at.utc.max(row.start.utc),
                mono: at.mono.max(row.start.mono),
            };
            let pieces = TimeRange {
                start: row.start,
                end,
            }
            .split_midnights()?;
            for (index, piece) in pieces.iter().enumerate() {
                if index > 0 {
                    row.id = ids.row();
                    row.start = piece.start;
                    step.writes
                        .push(CaptureWrite::OpenAvailability(row.clone()));
                }
                step.writes.push(CaptureWrite::CloseAvailability {
                    id: row.id,
                    at: piece.end,
                    reason: if index + 1 == pieces.len() {
                        end_reason
                    } else {
                        AvailabilityEndReason::MidnightSplit
                    },
                });
            }
        }
        Ok(())
    }
    pub(super) fn close_all(
        &mut self,
        at: Timestamp,
        reason: AvailabilityEndReason,
        ids: &mut IdAllocator,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let reasons: Vec<_> = self.rows.keys().copied().collect();
        for availability in reasons {
            self.close(availability, at, reason, ids, step)?;
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy)]
enum IdleSuppression {
    Eligible { not_before: MonoInstant },
    Suppressed { until: MonoInstant },
}
#[derive(Debug)]
pub(super) enum AvailabilityAction {
    Open(IdleRecord),
    Close(AvailabilityEndReason),
    Preserve(ReadLastInputError),
}
