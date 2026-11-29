//! Capture and self-regulation deadlines sharing one next timer target.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "reserved for C2 deadline integration")
)]

use quartz_domain::capture::{
    AdvanceTimeError, Deadline, DeadlineScheduler, MonoInstant, Timestamp,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ProtocolObjectId(i64);
impl ProtocolObjectId {
    pub(super) fn from_persisted(value: i64) -> Self {
        Self(value)
    }
    pub(super) fn get(self) -> i64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct DeadlineGeneration(u64);
impl DeadlineGeneration {
    pub(super) fn new(value: u64) -> Self {
        Self(value)
    }
    pub(super) fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SelfregPurpose {
    TaskCompletion,
    ReservationStage,
    MonitorGrace,
    PolicySettlement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum DeadlineKey {
    CaptureWake,
    Selfreg {
        object: ProtocolObjectId,
        purpose: SelfregPurpose,
        generation: DeadlineGeneration,
    },
}
impl DeadlineKey {
    fn is_current(
        self,
        mut current: impl FnMut(ProtocolObjectId, SelfregPurpose) -> Option<DeadlineGeneration>,
    ) -> bool {
        match self {
            Self::CaptureWake => true,
            Self::Selfreg {
                object,
                purpose,
                generation,
            } => current(object, purpose) == Some(generation),
        }
    }
}

pub(super) trait DeadlineDispatch {
    fn current_generation(
        &self,
        object: ProtocolObjectId,
        purpose: SelfregPurpose,
    ) -> Option<DeadlineGeneration>;
    fn deadline_due(&mut self, key: DeadlineKey);
}

#[derive(Debug, Default)]
pub(super) struct AppDeadlines {
    scheduler: DeadlineScheduler<DeadlineKey>,
}
impl AppDeadlines {
    pub(super) fn register(&mut self, key: DeadlineKey, deadline: Deadline) {
        self.scheduler.register(key, deadline);
    }
    pub(super) fn cancel(&mut self, key: DeadlineKey) {
        self.scheduler.cancel(key);
    }
    pub(super) fn next(&self, now: Timestamp) -> Result<Option<MonoInstant>, AdvanceTimeError> {
        self.scheduler.next(now)
    }
    pub(super) fn take_due(
        &mut self,
        now: Timestamp,
        mut current: impl FnMut(ProtocolObjectId, SelfregPurpose) -> Option<DeadlineGeneration>,
    ) -> Vec<DeadlineKey> {
        self.scheduler
            .take_due(now)
            .into_iter()
            .filter(|key| key.is_current(&mut current))
            .collect()
    }
    pub(super) fn dispatch_due(&mut self, now: Timestamp, target: &mut impl DeadlineDispatch) {
        for key in self.scheduler.take_due(now) {
            if key.is_current(|object, purpose| target.current_generation(object, purpose)) {
                target.deadline_due(key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_domain::capture::UtcInstant;
    use std::collections::BTreeMap;

    fn at(utc: i64, mono: u64) -> Timestamp {
        Timestamp {
            utc: UtcInstant::try_from(utc).expect("test UTC"),
            mono: MonoInstant::from_millis(mono),
        }
    }
    fn key(object: i64, purpose: SelfregPurpose, generation: u64) -> DeadlineKey {
        DeadlineKey::Selfreg {
            object: ProtocolObjectId::from_persisted(object),
            purpose,
            generation: DeadlineGeneration::new(generation),
        }
    }
    fn mono(value: u64) -> Deadline {
        Deadline::Mono(MonoInstant::from_millis(value))
    }

    #[test]
    fn empty_scheduler_and_cancelled_capture_have_no_timer_or_dispatch() {
        let mut deadlines = AppDeadlines::default();
        assert_eq!(deadlines.next(at(0, 0)).expect("empty"), None);
        assert!(deadlines.take_due(at(0, 0), |_, _| None).is_empty());
        deadlines.register(DeadlineKey::CaptureWake, mono(10));
        deadlines.cancel(DeadlineKey::CaptureWake);
        deadlines.cancel(DeadlineKey::CaptureWake);
        assert_eq!(deadlines.next(at(0, 0)).expect("cancelled"), None);
        let mut target = Target::default();
        deadlines.dispatch_due(at(10, 10), &mut target);
        assert!(target.delivered.is_empty());
    }

    #[test]
    fn mixed_deadlines_replace_cancel_and_select_one_nearest_target() {
        let mut deadlines = AppDeadlines::default();
        let completion = key(1, SelfregPurpose::TaskCompletion, 0);
        let grace = key(2, SelfregPurpose::MonitorGrace, 0);
        deadlines.register(DeadlineKey::CaptureWake, mono(50));
        deadlines.register(completion, Deadline::Utc(at(100, 0).utc));
        deadlines.register(grace, mono(30));
        assert_eq!(
            deadlines.next(at(0, 0)).expect("selfreg nearest"),
            Some(MonoInstant::from_millis(30))
        );
        deadlines.register(grace, mono(60));
        assert_eq!(
            deadlines.next(at(0, 0)).expect("capture nearest"),
            Some(MonoInstant::from_millis(50))
        );
        deadlines.cancel(DeadlineKey::CaptureWake);
        assert_eq!(
            deadlines.next(at(0, 0)).expect("replacement nearest"),
            Some(MonoInstant::from_millis(60))
        );
        assert_eq!(
            deadlines.take_due(at(60, 60), |_, _| Some(DeadlineGeneration::new(0))),
            vec![grace]
        );
        assert_eq!(
            deadlines.next(at(60, 60)).expect("completion remains"),
            Some(MonoInstant::from_millis(100))
        );
        deadlines.cancel(completion);
        assert_eq!(deadlines.next(at(60, 60)).expect("drained"), None);
    }

    #[test]
    fn simultaneous_equal_deadlines_return_all_current_keys_in_key_order() {
        let mut deadlines = AppDeadlines::default();
        let first = key(1, SelfregPurpose::TaskCompletion, 3);
        let reservation = key(1, SelfregPurpose::ReservationStage, 3);
        let second = key(2, SelfregPurpose::PolicySettlement, 3);
        for owner in [second, reservation, DeadlineKey::CaptureWake, first] {
            deadlines.register(owner, mono(10));
        }
        assert_eq!(
            deadlines.take_due(at(10, 10), |_, _| Some(DeadlineGeneration::new(3))),
            vec![DeadlineKey::CaptureWake, first, reservation, second]
        );
        assert!(deadlines.take_due(at(10, 10), |_, _| None).is_empty());
        assert_eq!(deadlines.next(at(10, 10)).expect("all due removed"), None);
    }

    #[test]
    fn stale_and_deleted_objects_are_discarded_without_dropping_future_work() {
        let mut deadlines = AppDeadlines::default();
        let stale = key(1, SelfregPurpose::ReservationStage, 1);
        let current = key(1, SelfregPurpose::ReservationStage, 2);
        let deleted = key(2, SelfregPurpose::MonitorGrace, 1);
        deadlines.register(stale, mono(10));
        deadlines.register(current, mono(25));
        deadlines.register(deleted, mono(10));
        deadlines.register(DeadlineKey::CaptureWake, mono(10));
        let generation =
            |object: ProtocolObjectId, _| (object.get() == 1).then_some(DeadlineGeneration::new(2));
        assert_eq!(
            deadlines.take_due(at(10, 10), generation),
            vec![DeadlineKey::CaptureWake]
        );
        assert_eq!(
            deadlines.next(at(10, 10)).expect("future generation"),
            Some(MonoInstant::from_millis(25))
        );
        assert_eq!(deadlines.take_due(at(25, 25), generation), vec![current]);
        assert_eq!(
            deadlines.next(at(25, 25)).expect("stale entries drained"),
            None
        );
    }

    #[derive(Default)]
    struct Target {
        generations: BTreeMap<(ProtocolObjectId, SelfregPurpose), DeadlineGeneration>,
        delivered: Vec<DeadlineKey>,
    }
    impl DeadlineDispatch for Target {
        fn current_generation(
            &self,
            object: ProtocolObjectId,
            purpose: SelfregPurpose,
        ) -> Option<DeadlineGeneration> {
            self.generations.get(&(object, purpose)).copied()
        }
        fn deadline_due(&mut self, key: DeadlineKey) {
            self.delivered.push(key);
            if let DeadlineKey::Selfreg {
                object,
                purpose: SelfregPurpose::TaskCompletion,
                generation,
            } = key
            {
                self.generations.insert(
                    (object, SelfregPurpose::MonitorGrace),
                    DeadlineGeneration::new(generation.get() + 1),
                );
            }
        }
    }

    #[test]
    fn dispatch_rechecks_generation_after_each_callback() {
        let mut deadlines = AppDeadlines::default();
        let completion = key(1, SelfregPurpose::TaskCompletion, 1);
        let grace = key(1, SelfregPurpose::MonitorGrace, 1);
        let mut target = Target::default();
        for purpose in [SelfregPurpose::TaskCompletion, SelfregPurpose::MonitorGrace] {
            target.generations.insert(
                (ProtocolObjectId::from_persisted(1), purpose),
                DeadlineGeneration::new(1),
            );
        }
        for owner in [grace, completion, DeadlineKey::CaptureWake] {
            deadlines.register(owner, mono(10));
        }
        deadlines.dispatch_due(at(10, 10), &mut target);
        assert_eq!(target.delivered, vec![DeadlineKey::CaptureWake, completion]);
        assert_eq!(deadlines.next(at(10, 10)).expect("dispatch drained"), None);
    }

    #[test]
    fn purposes_have_independent_cancellation_and_generation_checks() {
        let mut deadlines = AppDeadlines::default();
        let reservation = key(1, SelfregPurpose::ReservationStage, 1);
        let grace = key(1, SelfregPurpose::MonitorGrace, 1);
        let settlement = key(1, SelfregPurpose::PolicySettlement, u64::MAX);
        for owner in [reservation, grace, settlement] {
            deadlines.register(owner, mono(10));
        }
        deadlines.cancel(grace);
        let due = deadlines.take_due(at(10, 10), |_, purpose| {
            Some(DeadlineGeneration::new(match purpose {
                SelfregPurpose::PolicySettlement => u64::MAX,
                _ => 1,
            }))
        });
        assert_eq!(due, vec![reservation, settlement]);
        assert_eq!(DeadlineGeneration::new(u64::MAX).get(), u64::MAX);
    }

    #[test]
    fn rollback_and_overflow_keep_capture_and_protocol_clocks_distinct() {
        let mut deadlines = AppDeadlines::default();
        let protocol = key(1, SelfregPurpose::TaskCompletion, 0);
        deadlines.register(DeadlineKey::CaptureWake, mono(150));
        deadlines.register(protocol, Deadline::Utc(at(100, 0).utc));
        assert_eq!(
            deadlines.next(at(0, 0)).expect("UTC nearest"),
            Some(MonoInstant::from_millis(100))
        );
        assert_eq!(
            deadlines.next(at(-100, 50)).expect("UTC rollback"),
            Some(MonoInstant::from_millis(150))
        );
        assert_eq!(
            deadlines.take_due(at(100, 150), |_, _| Some(DeadlineGeneration::new(0))),
            vec![DeadlineKey::CaptureWake, protocol]
        );
        deadlines.register(protocol, Deadline::Utc(at(1, 0).utc));
        assert!(matches!(
            deadlines.next(at(0, u64::MAX)),
            Err(AdvanceTimeError::Monotonic)
        ));
        assert_eq!(
            deadlines.take_due(at(1, u64::MAX), |_, _| Some(DeadlineGeneration::new(0))),
            vec![protocol]
        );
        assert_eq!(
            deadlines
                .next(at(1, u64::MAX))
                .expect("overflow entry drained"),
            None
        );
    }

    #[test]
    fn reconstructed_utc_deadlines_expire_immediately_or_remain_scheduled() {
        let mut deadlines = AppDeadlines::default();
        let expired = key(1, SelfregPurpose::TaskCompletion, 0);
        let future = key(2, SelfregPurpose::PolicySettlement, 0);
        deadlines.register(expired, Deadline::Utc(at(-10, 0).utc));
        deadlines.register(future, Deadline::Utc(at(20, 0).utc));
        deadlines.register(DeadlineKey::CaptureWake, mono(30));
        assert_eq!(
            deadlines.next(at(0, 0)).expect("startup due"),
            Some(MonoInstant::from_millis(0))
        );
        assert_eq!(
            deadlines.take_due(at(0, 0), |_, _| Some(DeadlineGeneration::new(0))),
            vec![expired]
        );
        assert_eq!(
            deadlines.next(at(0, 0)).expect("startup future"),
            Some(MonoInstant::from_millis(20))
        );
    }
}
