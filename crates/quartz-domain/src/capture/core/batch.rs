//! Transaction acknowledgement and durable window registration.

use super::super::{BatchId, WindowId, ids::IdAllocator};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug)]
pub(super) struct BatchLedger {
    emitted: BatchId,
    committed: BatchId,
    finalized: BatchId,
    settlements: BTreeSet<BatchId>,
}
#[derive(Debug, Clone, Copy)]
pub(super) enum BatchSettlement {
    Committed,
    Discarded,
}
impl BatchLedger {
    pub(super) fn emitted(&self) -> BatchId {
        self.emitted
    }
    pub(super) fn committed(&self) -> BatchId {
        self.committed
    }
    pub(super) fn new() -> Self {
        Self {
            emitted: IdAllocator::origin_batch(),
            committed: IdAllocator::origin_batch(),
            finalized: IdAllocator::origin_batch(),
            settlements: BTreeSet::new(),
        }
    }
    pub(super) fn accepts(&self, batch: BatchId) -> bool {
        batch > self.finalized && batch <= self.emitted && !self.settlements.contains(&batch)
    }
    pub(super) fn settle(&mut self, batch: BatchId, outcome: BatchSettlement) {
        self.settlements.insert(batch);
        if matches!(outcome, BatchSettlement::Committed) {
            self.committed = self.committed.max(batch);
        }
        while self
            .settlements
            .remove(&IdAllocator::next_batch(self.finalized))
        {
            self.finalized = IdAllocator::next_batch(self.finalized);
        }
    }
    pub(super) fn emit(&mut self, ids: &mut IdAllocator) -> BatchId {
        self.emitted = ids.batch();
        self.emitted
    }
}
/// First observations must be queued before use and acknowledged before becoming durable.
#[derive(Debug, Default)]
pub(super) struct WindowRegistrations {
    entries: BTreeMap<WindowId, WindowRegistration>,
}
#[derive(Debug, Clone, Copy)]
enum WindowRegistration {
    Unbatched,
    Queued(BatchId),
    Durable,
}
impl WindowRegistrations {
    pub(super) fn observe(&mut self, instance: WindowId) {
        self.entries
            .entry(instance)
            .or_insert(WindowRegistration::Unbatched);
    }
    pub(super) fn enqueue(&mut self, batch: BatchId) {
        for registration in self.entries.values_mut() {
            if matches!(registration, WindowRegistration::Unbatched) {
                *registration = WindowRegistration::Queued(batch);
            }
        }
    }
    pub(super) fn settle(
        &mut self,
        batch: BatchId,
        outcome: BatchSettlement,
    ) -> BTreeSet<WindowId> {
        let mut lost = BTreeSet::new();
        self.entries.retain(|instance, registration| {
            if matches!(registration, WindowRegistration::Queued(queued) if *queued == batch) {
                match outcome {
                    BatchSettlement::Committed => *registration = WindowRegistration::Durable,
                    BatchSettlement::Discarded => {
                        lost.insert(*instance);
                        return false;
                    }
                }
            }
            true
        });
        lost
    }
    pub(super) fn retire(&mut self, instance: WindowId) -> bool {
        self.entries.remove(&instance).is_some()
    }
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}
