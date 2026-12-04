//! Capture and self-regulation deadlines sharing one next timer target.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "reserved for C2 deadline integration")
)]

use quartz_domain::capture::{
    AdvanceTimeError, Deadline, DeadlineScheduler, MonoInstant, Timestamp,
};
use quartz_domain::selfreg::{
    ctdp,
    signal::{ObjectId, RequestId, UtcMillis},
};
use quartz_protocol::selfreg::ChainId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) struct DeadlineGeneration(u64);
impl DeadlineGeneration {
    pub(super) fn new(value: u64) -> Self {
        Self(value)
    }
    pub(super) fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) enum SelfregPurpose {
    TaskCompletion,
    ReservationStage,
    MonitorGrace,
    PolicySettlement,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeadlineOccurrence {
    Monitor(Box<super::selfreg::monitor::Due>),
    Task { started_by: RequestId },
    Reservation { chain_generation: u64, stage: usize },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolDeadline {
    object: ChainId,
    pub uuid: ObjectId,
    pub(super) purpose: SelfregPurpose,
    generation: DeadlineGeneration,
    pub at: UtcMillis,
    pub occurrence: DeadlineOccurrence,
}
impl ProtocolDeadline {
    pub(super) fn new(
        object: ChainId,
        uuid: ObjectId,
        generation: u64,
        at: UtcMillis,
        occurrence: DeadlineOccurrence,
    ) -> Self {
        let purpose = match occurrence {
            DeadlineOccurrence::Monitor(_) => SelfregPurpose::MonitorGrace,
            DeadlineOccurrence::Task { .. } => SelfregPurpose::TaskCompletion,
            DeadlineOccurrence::Reservation { .. } => SelfregPurpose::ReservationStage,
        };
        Self {
            object,
            uuid,
            purpose,
            generation: DeadlineGeneration::new(generation),
            at,
            occurrence,
        }
    }
    fn key(&self) -> DeadlineKey {
        DeadlineKey::Selfreg {
            object: self.object,
            purpose: self.purpose,
            generation: self.generation,
        }
    }
    pub(super) fn request_uuid(&self) -> RequestId {
        if let DeadlineOccurrence::Monitor(due) = &self.occurrence {
            return due.request_uuid.clone();
        }
        let encoded = serde_json::to_vec(self).expect("deadline fields are json-safe");
        let digest = quartz_domain::text::encode_hex(&Sha256::digest(encoded));
        format!(
            "{}-{}-{}-{}-{}",
            &digest[..8],
            &digest[8..12],
            &digest[12..16],
            &digest[16..20],
            &digest[20..32]
        )
        .parse()
        .expect("sha256 produces a canonical uuid")
    }
    pub(super) fn is_current(&self, state: &ctdp::State) -> bool {
        match &self.occurrence {
            DeadlineOccurrence::Monitor(due) => {
                state.chains().get(&self.uuid).is_some_and(|chain| {
                    chain.generation == due.task.generation
                        && matches!(&chain.phase,
                    ctdp::ChainPhase::Running(session) if session.request_uuid == due.task.session)
                })
            }
            DeadlineOccurrence::Task { started_by } => {
                state.chains().get(&self.uuid).is_some_and(|chain| {
                    let session = match &chain.phase {
                        ctdp::ChainPhase::Running(session)
                        | ctdp::ChainPhase::AwaitingJudgment(session) => session,
                        ctdp::ChainPhase::Ready => return false,
                    };
                    chain.generation == self.generation.get()
                        && &session.request_uuid == started_by
                        && session.deadline == Some(self.at)
                })
            }
            DeadlineOccurrence::Reservation {
                chain_generation,
                stage,
            } => state.reservations().get(&self.uuid).is_some_and(|chain| {
                let active = match &chain.phase {
                    ctdp::ReservationPhase::Waiting(active)
                    | ctdp::ReservationPhase::AwaitingJudgment(active) => active,
                    ctdp::ReservationPhase::Ready => return false,
                };
                chain.generation == *chain_generation
                    && active.generation == self.generation.get()
                    && active.stage == *stage
                    && active.deadline == Some(self.at)
            }),
        }
    }
    pub(super) fn generation(&self) -> u64 {
        self.generation.get()
    }
    pub(super) fn order(left: &Self, right: &Self) -> std::cmp::Ordering {
        (left.at, left.key()).cmp(&(right.at, right.key()))
    }
}

pub(super) struct DeadlinePublisher {
    sender: crossbeam_channel::Sender<Vec<ProtocolDeadline>>,
    replace: crossbeam_channel::Receiver<Vec<ProtocolDeadline>>,
}
impl DeadlinePublisher {
    pub(super) fn channel() -> (Self, crossbeam_channel::Receiver<Vec<ProtocolDeadline>>) {
        let (sender, receiver) = crossbeam_channel::bounded(super::CONTROL_CAPACITY);
        (
            Self {
                sender,
                replace: receiver.clone(),
            },
            receiver,
        )
    }
    pub(super) fn publish(
        &self,
        mut deadlines: Vec<ProtocolDeadline>,
    ) -> Result<(), super::SelfregAdmissionError> {
        match self.sender.try_send(deadlines) {
            Ok(()) => Ok(()),
            Err(crossbeam_channel::TrySendError::Disconnected(_)) => {
                Err(super::SelfregAdmissionError::Disconnected)
            }
            Err(crossbeam_channel::TrySendError::Full(pending)) => {
                deadlines = self.replace.try_recv().unwrap_or_default();
                for deadline in pending {
                    if !deadlines.contains(&deadline) {
                        deadlines.push(deadline);
                    }
                }
                deadlines.sort_by(ProtocolDeadline::order);
                self.sender
                    .try_send(deadlines)
                    .map_err(super::SelfregAdmissionError::from_send)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum DeadlineKey {
    CaptureWake,
    Selfreg {
        object: ChainId,
        purpose: SelfregPurpose,
        generation: DeadlineGeneration,
    },
}
impl DeadlineKey {
    fn is_current(
        self,
        mut current: impl FnMut(ChainId, SelfregPurpose) -> Option<DeadlineGeneration>,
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
        object: ChainId,
        purpose: SelfregPurpose,
    ) -> Option<DeadlineGeneration>;
    fn deadline_due(&mut self, key: DeadlineKey);
}

#[derive(Debug, Default)]
pub(super) struct AppDeadlines {
    scheduler: DeadlineScheduler<DeadlineKey>,
    protocol: BTreeMap<DeadlineKey, ProtocolDeadline>,
}
impl AppDeadlines {
    pub(super) fn replace_protocol(
        &mut self,
        deadlines: Vec<ProtocolDeadline>,
    ) -> Result<(), AdvanceTimeError> {
        for key in self.protocol.keys() {
            self.scheduler.cancel(*key);
        }
        self.protocol.clear();
        for deadline in deadlines {
            let at = quartz_domain::capture::UtcInstant::try_from(deadline.at.get())?;
            self.scheduler.register(deadline.key(), Deadline::Utc(at));
            self.protocol.insert(deadline.key(), deadline);
        }
        Ok(())
    }
    pub(super) fn protocol_due(&mut self, now: Timestamp) -> Vec<ProtocolDeadline> {
        let keys: Vec<_> = self
            .protocol
            .iter()
            .filter(|(_, deadline)| deadline.at.get() <= now.utc.get().as_millisecond())
            .map(|(key, _)| *key)
            .collect();
        let mut due = Vec::new();
        for key in keys {
            self.scheduler.cancel(key);
            if let Some(deadline) = self.protocol.remove(&key) {
                due.push(deadline);
            }
        }
        due.sort_by(ProtocolDeadline::order);
        due
    }
    pub(super) fn register(&mut self, key: DeadlineKey, deadline: Deadline) {
        self.scheduler.register(key, deadline);
    }
    pub(super) fn cancel(&mut self, key: DeadlineKey) {
        self.scheduler.cancel(key);
        self.protocol.remove(&key);
    }
    pub(super) fn next(&self, now: Timestamp) -> Result<Option<MonoInstant>, AdvanceTimeError> {
        self.scheduler.next(now)
    }
    pub(super) fn take_due(
        &mut self,
        now: Timestamp,
        mut current: impl FnMut(ChainId, SelfregPurpose) -> Option<DeadlineGeneration>,
    ) -> Vec<DeadlineKey> {
        let due = self.scheduler.take_due(now);
        for key in &due {
            self.protocol.remove(key);
        }
        due.into_iter()
            .filter(|key| key.is_current(&mut current))
            .collect()
    }
    pub(super) fn dispatch_due(&mut self, now: Timestamp, target: &mut impl DeadlineDispatch) {
        for key in self.scheduler.take_due(now) {
            self.protocol.remove(&key);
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
            object: ChainId(object),
            purpose,
            generation: DeadlineGeneration::new(generation),
        }
    }
    fn mono(value: u64) -> Deadline {
        Deadline::Mono(MonoInstant::from_millis(value))
    }

    fn ticket(id: i64, at: i64) -> ProtocolDeadline {
        ProtocolDeadline::new(
            ChainId(id),
            format!("00000000-0000-0000-0000-{id:012x}")
                .parse()
                .expect("object"),
            0,
            UtcMillis::new(at),
            DeadlineOccurrence::Task {
                started_by: format!("00000000-0000-0000-0001-{id:012x}")
                    .parse()
                    .expect("request"),
            },
        )
    }

    #[test]
    fn typed_chain_id_preserves_deadline_bytes_and_request_identity() {
        let deadline = ticket(1, 10);
        assert_eq!(
            serde_json::to_string(&deadline).expect("encode deadline"),
            r#"{"object":1,"uuid":"00000000-0000-0000-0000-000000000001","purpose":"TaskCompletion","generation":0,"at":10,"occurrence":{"Task":{"started_by":"00000000-0000-0000-0001-000000000001"}}}"#,
        );
        assert_eq!(
            deadline.request_uuid().as_str(),
            "d4bb1a47-d154-2205-f631-d329b8947ceb"
        );
    }

    #[test]
    fn protocol_reconciliation_cancels_removed_keys_and_preserves_capture_wake() {
        let mut deadlines = AppDeadlines::default();
        deadlines.register(DeadlineKey::CaptureWake, mono(50));
        deadlines
            .replace_protocol(vec![ticket(1, 10)])
            .expect("register");
        assert_eq!(
            deadlines.next(at(0, 0)).expect("nearest"),
            Some(MonoInstant::from_millis(10))
        );
        deadlines
            .replace_protocol(vec![ticket(2, 80)])
            .expect("replace");
        assert_eq!(
            deadlines.next(at(0, 0)).expect("capture"),
            Some(MonoInstant::from_millis(50))
        );
        assert!(deadlines.protocol_due(at(20, 20)).is_empty());
        deadlines.cancel(ticket(2, 80).key());
        assert!(deadlines.protocol_due(at(100, 100)).is_empty());
        deadlines.replace_protocol(Vec::new()).expect("disabled");
        assert!(deadlines.protocol_due(at(100, 100)).is_empty());
        assert_eq!(
            deadlines.take_due(at(100, 100), |_, _| None),
            vec![DeadlineKey::CaptureWake]
        );
    }

    #[test]
    fn overdue_protocol_work_is_ordered_by_original_deadline_then_key() {
        let mut deadlines = AppDeadlines::default();
        let first = ticket(3, 10);
        let second = ticket(1, 20);
        let third = ticket(2, 20);
        deadlines
            .replace_protocol(vec![third.clone(), second.clone(), first.clone()])
            .expect("restore");
        assert_eq!(
            deadlines.protocol_due(at(100, 0)),
            vec![first, second, third]
        );
        assert!(deadlines.protocol_due(at(100, 0)).is_empty());
    }

    #[test]
    fn deadline_mailbox_merges_full_batches_without_dropping_older_work() {
        let (publisher, receiver) = DeadlinePublisher::channel();
        publisher.publish(vec![ticket(2, 20)]).expect("first");
        publisher
            .publish(vec![ticket(1, 10), ticket(2, 20)])
            .expect("merge");
        assert_eq!(receiver.len(), 1);
        assert_eq!(
            receiver.try_recv().expect("merged"),
            vec![ticket(1, 10), ticket(2, 20)]
        );
    }

    #[test]
    fn deterministic_deadline_identity_binds_generation_time_and_occurrence() {
        let original = ticket(1, 10);
        assert_eq!(original.request_uuid(), original.clone().request_uuid());
        let mut changed = original.clone();
        changed.generation = DeadlineGeneration::new(1);
        assert_ne!(original.request_uuid(), changed.request_uuid());
        changed = original.clone();
        changed.at = UtcMillis::new(11);
        assert_ne!(original.request_uuid(), changed.request_uuid());
        changed = original.clone();
        changed.occurrence = DeadlineOccurrence::Task {
            started_by: ticket(2, 10).request_uuid(),
        };
        assert_ne!(original.request_uuid(), changed.request_uuid());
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
            |object: ChainId, _| (object == ChainId(1)).then_some(DeadlineGeneration::new(2));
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
        generations: BTreeMap<(ChainId, SelfregPurpose), DeadlineGeneration>,
        delivered: Vec<DeadlineKey>,
    }
    impl DeadlineDispatch for Target {
        fn current_generation(
            &self,
            object: ChainId,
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
            target
                .generations
                .insert((ChainId(1), purpose), DeadlineGeneration::new(1));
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
