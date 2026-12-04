//! Timed policies and their scheduler ownership.

use super::super::{
    AdvanceTimeError, AppIdentity, CaptureStep, CaptureWrite, Deadline, DeadlineKind,
    DeadlineScheduler, ExceptionGrant, MonoInstant, PrivacyMode, SchedulerKind, TimedPolicy,
    TimedPolicyKind, TimedState, Timestamp, timed::GrantEvidence,
};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug)]
struct ActiveState {
    state: TimedState,
    evidence: GrantEvidence,
}
#[derive(Debug, Default)]
pub(super) struct TimedPolicyState {
    states: BTreeMap<TimedPolicyKind, ActiveState>,
    deadlines: DeadlineScheduler<DeadlineKind>,
    persisted: BTreeSet<SchedulerKind>,
}
impl TimedPolicyState {
    pub(super) fn active(&self) -> Vec<TimedState> {
        self.states
            .values()
            .filter(|active| {
                matches!(
                    active.state.policy,
                    TimedPolicy::Pause | TimedPolicy::Privacy(_) | TimedPolicy::KeepTiming
                )
            })
            .map(|active| active.state.clone())
            .collect()
    }
    pub(super) fn install(&mut self, state: TimedState, evidence: GrantEvidence) {
        self.states
            .insert(state.owner(), ActiveState { state, evidence });
    }
    pub(super) fn remove(&mut self, owner: TimedPolicyKind) {
        self.states.remove(&owner);
    }
    pub(super) fn privacy(&self, now: Timestamp) -> Option<PrivacyMode> {
        self.states
            .get(&TimedPolicyKind::Privacy)
            .and_then(|active| match active.state.policy {
                TimedPolicy::Privacy(mode)
                    if active.state.started <= now.utc && now.utc < active.state.until =>
                {
                    Some(mode)
                }
                _ => None,
            })
    }
    pub(super) fn grants(
        &self,
        now: Timestamp,
        foreground: Option<&AppIdentity>,
    ) -> Vec<ExceptionGrant> {
        self.states
            .values()
            .filter(|active| {
                active.state.started <= now.utc
                    && now.utc < active.state.until
                    && !matches!(
                        (&active.state.policy, active.evidence),
                        (TimedPolicy::Audible(_), GrantEvidence::Restored)
                    )
            })
            .filter_map(|active| active.state.grant(foreground))
            .collect()
    }
}
impl TimedPolicyState {
    pub(super) fn register(&mut self, owner: impl Into<DeadlineKind>, deadline: Deadline) {
        self.deadlines.register(owner, deadline);
    }
    pub(super) fn register_persisted(
        &mut self,
        owner: SchedulerKind,
        deadline: Deadline,
        step: &mut CaptureStep,
    ) {
        self.deadlines.register(owner, deadline);
        if let Deadline::Utc(at) = deadline {
            self.persisted.insert(owner);
            step.writes.push(CaptureWrite::SetDeadline { owner, at });
        }
    }
    pub(super) fn cancel_deadline(&mut self, owner: SchedulerKind, step: &mut CaptureStep) {
        self.deadlines.cancel(owner);
        self.persisted.remove(&owner);
        step.writes.push(CaptureWrite::ClearDeadline { owner });
    }
    pub(super) fn cancel_policy(&mut self, owner: TimedPolicyKind) {
        self.deadlines.cancel(owner);
        self.remove(owner);
    }
    pub(super) fn settle_scheduler(&mut self, owner: SchedulerKind, step: &mut CaptureStep) {
        if self.persisted.remove(&owner) {
            step.writes.push(CaptureWrite::ClearDeadline { owner });
        }
    }
    pub(super) fn take_due(&mut self, now: Timestamp) -> Vec<DeadlineKind> {
        self.deadlines.take_due(now)
    }
    pub(super) fn next(&self, now: Timestamp) -> Result<Option<MonoInstant>, AdvanceTimeError> {
        self.deadlines.next(now)
    }
}
