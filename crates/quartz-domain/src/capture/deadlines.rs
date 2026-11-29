//! One-shot deadline selection without timers or clock reads.

use super::time::{AdvanceTimeError, MonoInstant, Timestamp, UtcInstant};
use std::collections::BTreeMap;

/// Owner and purpose of a replaceable deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SchedulerKind {
    /// Combined confirmation and foreground review wakeup.
    Maintenance,
    /// Adaptive last-input check.
    Idle,
    /// UTC midnight foreground boundary.
    Midnight,
}

/// A scheduler slot or a persisted policy's expiration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeadlineKind {
    /// Derived or temporary capture scheduling.
    Scheduler(SchedulerKind),
    /// Expiration owned by a complete persisted policy.
    Policy(super::TimedPolicyKind),
}
impl From<SchedulerKind> for DeadlineKind {
    fn from(kind: SchedulerKind) -> Self {
        Self::Scheduler(kind)
    }
}
impl From<super::TimedPolicyKind> for DeadlineKind {
    fn from(kind: super::TimedPolicyKind) -> Self {
        Self::Policy(kind)
    }
}

/// Deadline clock domain; persisted policy deadlines use UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deadline {
    /// Wall-clock deadline, recalculated after a clock change.
    Utc(UtcInstant),
    /// Unbiased monotonic deadline for elapsed-time work.
    Mono(MonoInstant),
}
impl Deadline {
    /// Resolves an absolute deadline to a monotonic timer target, clamping expired work to now.
    pub fn mono_at(self, now: Timestamp) -> Result<MonoInstant, AdvanceTimeError> {
        if let Self::Utc(at) = self {
            i64::try_from(at)?;
        }
        match self {
            Self::Mono(at) => Ok(at.max(now.mono)),
            Self::Utc(at) if at <= now.utc => Ok(now.mono),
            Self::Utc(at) => now.mono.checked_add_rounded_up(at.duration_since(now.utc)?),
        }
    }
    fn expired(self, now: Timestamp) -> bool {
        match self {
            Self::Utc(at) => at <= now.utc,
            Self::Mono(at) => at <= now.mono,
        }
    }
}

/// Bounded-by-owner deadline collection; an empty collection produces no wakeup.
#[derive(Debug, Clone)]
pub struct DeadlineScheduler<K = DeadlineKind>(BTreeMap<K, Deadline>);
impl<K> Default for DeadlineScheduler<K> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}
impl<K: Ord> DeadlineScheduler<K> {
    /// Replaces the deadline owned by this kind.
    pub fn register(&mut self, owner: impl Into<K>, deadline: Deadline) {
        self.0.insert(owner.into(), deadline);
    }
    /// Removes an owner's deadline.
    pub fn cancel(&mut self, owner: impl Into<K>) {
        self.0.remove(&owner.into());
    }
    /// Returns only the nearest timer target, resolving UTC against the supplied clock pair.
    pub fn next(&self, now: Timestamp) -> Result<Option<MonoInstant>, AdvanceTimeError> {
        self.0
            .values()
            .map(|deadline| deadline.mono_at(now))
            .collect::<Result<Vec<_>, _>>()
            .map(|deadlines| deadlines.into_iter().min())
    }
    /// Removes all due owners in key order, including deadlines expired when loaded at startup.
    #[must_use]
    pub fn take_due(&mut self, now: Timestamp) -> Vec<K>
    where
        K: Clone,
    {
        let due: Vec<_> = self
            .0
            .iter()
            .filter(|(_, deadline)| deadline.expired(now))
            .map(|(owner, _)| owner.clone())
            .collect();
        for owner in &due {
            self.0.remove(owner);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct Owner(u8);

    fn at(utc: i64, mono: u64) -> Timestamp {
        Timestamp {
            utc: UtcInstant::try_from(utc).expect("test UTC"),
            mono: MonoInstant::from_millis(mono),
        }
    }

    #[test]
    fn arbitrary_clone_keys_need_neither_copy_nor_default() {
        let mut deadlines = DeadlineScheduler::<Owner>::default();
        assert_eq!(deadlines.next(at(0, 0)).expect("empty scheduler"), None);
        assert!(deadlines.take_due(at(0, 0)).is_empty());
        deadlines.register(Owner(2), Deadline::Mono(MonoInstant::from_millis(10)));
        deadlines.register(Owner(1), Deadline::Utc(at(10, 0).utc));
        assert_eq!(deadlines.take_due(at(10, 10)), vec![Owner(1), Owner(2)]);
        assert!(deadlines.take_due(at(10, 10)).is_empty());
        assert_eq!(deadlines.next(at(10, 10)).expect("drained scheduler"), None);
    }

    #[test]
    fn due_keys_are_ordered_independently_of_insertion_and_deadline_order() {
        let mut deadlines = DeadlineScheduler::<Owner>::default();
        for (key, millis) in [(3, 10), (2, 20), (1, 20)] {
            deadlines.register(Owner(key), Deadline::Mono(MonoInstant::from_millis(millis)));
        }
        assert_eq!(
            deadlines.next(at(0, 0)).expect("nearest"),
            Some(MonoInstant::from_millis(10))
        );
        assert_eq!(
            deadlines.take_due(at(20, 20)),
            vec![Owner(1), Owner(2), Owner(3)]
        );
    }

    #[test]
    fn replacement_and_idempotent_cancellation_leave_other_owners_intact() {
        let mut deadlines = DeadlineScheduler::<Owner>::default();
        deadlines.register(Owner(1), Deadline::Utc(at(10, 0).utc));
        deadlines.register(Owner(2), Deadline::Mono(MonoInstant::from_millis(30)));
        deadlines.register(Owner(1), Deadline::Utc(at(50, 0).utc));
        assert_eq!(
            deadlines.next(at(0, 0)).expect("replacement"),
            Some(MonoInstant::from_millis(30))
        );
        assert!(deadlines.take_due(at(10, 10)).is_empty());
        deadlines.cancel(Owner(2));
        deadlines.cancel(Owner(2));
        assert_eq!(
            deadlines.next(at(0, 0)).expect("remaining owner"),
            Some(MonoInstant::from_millis(50))
        );
        deadlines.cancel(Owner(1));
        assert_eq!(deadlines.next(at(0, 0)).expect("cancelled scheduler"), None);
    }

    #[test]
    fn wall_clock_rollback_recomputes_utc_without_moving_monotonic_deadlines() {
        let mut deadlines = DeadlineScheduler::<Owner>::default();
        deadlines.register(Owner(1), Deadline::Utc(at(100, 0).utc));
        deadlines.register(Owner(2), Deadline::Mono(MonoInstant::from_millis(150)));
        assert_eq!(
            deadlines.next(at(0, 0)).expect("initial clock"),
            Some(MonoInstant::from_millis(100))
        );
        assert_eq!(
            deadlines.next(at(-100, 50)).expect("rolled back UTC"),
            Some(MonoInstant::from_millis(150))
        );
        assert!(deadlines.take_due(at(-100, 50)).is_empty());
        assert_eq!(deadlines.take_due(at(100, 150)), vec![Owner(1), Owner(2)]);
    }

    #[test]
    fn expired_restored_deadlines_clamp_to_now_and_keep_future_work() {
        let mut deadlines = DeadlineScheduler::<Owner>::default();
        deadlines.register(Owner(1), Deadline::Utc(at(-10, 0).utc));
        deadlines.register(Owner(2), Deadline::Utc(at(20, 0).utc));
        assert_eq!(
            deadlines.next(at(0, 5)).expect("restored deadline"),
            Some(MonoInstant::from_millis(5))
        );
        assert_eq!(deadlines.take_due(at(0, 5)), vec![Owner(1)]);
        assert_eq!(
            deadlines.next(at(0, 5)).expect("future deadline"),
            Some(MonoInstant::from_millis(25))
        );
    }

    #[test]
    fn conversion_overflow_does_not_remove_registered_work() {
        let mut deadlines = DeadlineScheduler::<Owner>::default();
        deadlines.register(Owner(1), Deadline::Utc(at(1, 0).utc));
        assert!(matches!(
            deadlines.next(at(0, u64::MAX)),
            Err(AdvanceTimeError::Monotonic)
        ));
        assert_eq!(
            deadlines.next(at(0, u64::MAX - 1)).expect("exact maximum"),
            Some(MonoInstant::from_millis(u64::MAX))
        );
        assert_eq!(deadlines.take_due(at(1, u64::MAX)), vec![Owner(1)]);
        deadlines.register(Owner(2), Deadline::Mono(MonoInstant::from_millis(u64::MAX)));
        assert_eq!(
            deadlines.next(at(1, u64::MAX)).expect("maximum due time"),
            Some(MonoInstant::from_millis(u64::MAX))
        );
        assert_eq!(deadlines.take_due(at(1, u64::MAX)), vec![Owner(2)]);
    }

    #[test]
    fn submillisecond_utc_deadlines_keep_the_existing_conversion_error() {
        let mut deadlines = DeadlineScheduler::<Owner>::default();
        let utc = jiff::Timestamp::from_millisecond(0)
            .expect("test UTC")
            .checked_add(std::time::Duration::from_nanos(1))
            .expect("submillisecond deadline");
        deadlines.register(Owner(1), Deadline::Utc(UtcInstant::new(utc)));
        assert!(matches!(
            deadlines.next(at(0, 0)),
            Err(AdvanceTimeError::Submillisecond)
        ));
        deadlines.cancel(Owner(1));
        assert_eq!(
            deadlines
                .next(at(0, 0))
                .expect("cancelled invalid deadline"),
            None
        );
    }
}
