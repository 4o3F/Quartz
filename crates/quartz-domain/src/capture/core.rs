//! Capture event orchestration and transaction plans.

mod availability;
mod batch;
mod clock;
mod foreground;
mod gaps;
mod monitoring;
mod timed_policy;
mod web;

use availability::{AvailabilityAction, AvailabilityEvidence, AvailabilityTracker};
use batch::{BatchLedger, BatchSettlement};
use clock::{ClockLedger, CoverageStart};
use gaps::GapLedger;
pub use monitoring::{MonitoringForeground, MonitoringInput};
use timed_policy::TimedPolicyState;
use web::WebCorrelator;

use super::{
    AvailabilityEndReason, AvailabilityReason, BatchId, BrowserFamily, CaptureEffect, CaptureEvent,
    CaptureInput, CaptureState, CaptureStep, CaptureWrite, Checkpoint, ClockEndReason, Deadline,
    DeadlineKind, Foreground, ForegroundView, GapReason, IdleRecord, IdleSample, IntervalEndReason,
    MetadataRefresh, ObservationSource, PolicyObservation, RunEndReason, RunId, SchedulerKind,
    SegmentRange, SessionStatus, StopChange, StopReason, TimeRange, TimedPolicyKind, Timer,
    Timestamp, WebEndReason, WindowId, ids::IdAllocator, limits,
};
use crate::rules::registry::{RuleSnapshot, SnapshotEpoch};
use foreground::{EvaluationContext, ForegroundReading, ForegroundTracker, ForegroundTransition};
use std::collections::BTreeSet;

use super::{
    AdvanceTimeError,
    phase::{GapSpan, Phase, ResumeTarget},
};

/// Invalid capture work units are rejected before any state transition.
#[derive(Debug, snafu::Snafu)]
pub enum StepCaptureError {
    /// The input clock precedes the last accepted work unit.
    #[snafu(display("capture monotonic time moved backward"))]
    BackwardMonotonicTime,
    /// The batch was never emitted, was already settled, or precedes the finalized frontier.
    #[snafu(display("capture batch acknowledgement is outside the emitted sequence"))]
    InvalidAcknowledgement,
    /// A clock calculation cannot be represented by the domain time types.
    #[snafu(display("capture time is outside the supported range"))]
    Time {
        /// Original checked arithmetic error.
        source: AdvanceTimeError,
    },
}
impl From<AdvanceTimeError> for StepCaptureError {
    fn from(source: AdvanceTimeError) -> Self {
        Self::Time { source }
    }
}
/// Capture startup could not represent its initial deadlines.
#[derive(Debug, snafu::Snafu)]
#[snafu(display("could not start capture"))]
pub struct StartCaptureError {
    /// Original checked time failure.
    source: AdvanceTimeError,
}
/// Started run and the initial transaction and shell commands.
#[derive(Debug)]
#[must_use]
pub struct StartedCapture {
    /// Stateful pure core.
    pub core: CaptureCore,
    /// Initial run/segment writes and session query.
    pub step: CaptureStep,
}
/// Sans-IO capture state owned by one capture event loop.
#[derive(Debug)]
pub struct CaptureCore {
    clock: ClockLedger,
    ledger: BatchLedger,
    ids: IdAllocator,
    phase: Phase,
    tracker: ForegroundTracker,
    web: WebCorrelator,
    availability: AvailabilityTracker,
    gaps: GapLedger,
    epoch: Option<SnapshotEpoch>,
    timed: TimedPolicyState,
}
impl CaptureCore {
    pub fn monitoring_input(&self) -> MonitoringInput {
        monitoring::input(
            &self.phase,
            &self.ledger,
            &self.tracker,
            &self.web,
            &self.availability,
        )
    }
    fn transition(&mut self) -> ForegroundTransition<'_> {
        ForegroundTransition {
            phase: &mut self.phase,
            gaps: &mut self.gaps,
            clock: &self.clock,
            privacy_mode: self.timed.privacy(self.clock.observed()),
            ids: &mut self.ids,
            web: &mut self.web,
        }
    }
    fn close_interval(&mut self, at: Timestamp, reason: IntervalEndReason, step: &mut CaptureStep) {
        self.transition().close_interval(at, reason, step);
    }
    fn split_foreground(
        &mut self,
        at: Timestamp,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        self.transition().split_foreground(at, step)
    }
    fn close_gap(&mut self, at: Timestamp, step: &mut CaptureStep) {
        self.transition().close_gap(at, step);
    }
    fn foreground(
        &mut self,
        reading: ForegroundReading,
        context: EvaluationContext<'_>,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let mut transition = ForegroundTransition {
            phase: &mut self.phase,
            gaps: &mut self.gaps,
            clock: &self.clock,
            privacy_mode: self.timed.privacy(self.clock.observed()),
            ids: &mut self.ids,
            web: &mut self.web,
        };
        self.tracker
            .foreground(&mut transition, reading, context, step)
    }
    fn policy_boundary(
        &mut self,
        at: Timestamp,
        foreground: PolicyObservation,
        rules: &RuleSnapshot,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let mut transition = ForegroundTransition {
            phase: &mut self.phase,
            gaps: &mut self.gaps,
            clock: &self.clock,
            privacy_mode: self.timed.privacy(self.clock.observed()),
            ids: &mut self.ids,
            web: &mut self.web,
        };
        self.tracker
            .policy_boundary(&mut transition, at, foreground, rules, step)
    }
    fn reevaluate_browser(
        &mut self,
        family: BrowserFamily,
        at: Timestamp,
        rules: &RuleSnapshot,
        web_end: WebEndReason,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let mut transition = ForegroundTransition {
            phase: &mut self.phase,
            gaps: &mut self.gaps,
            clock: &self.clock,
            privacy_mode: self.timed.privacy(self.clock.observed()),
            ids: &mut self.ids,
            web: &mut self.web,
        };
        self.tracker
            .reevaluate_browser(&mut transition, family, at, rules, web_end, step)
    }

    /// Starts a run and its first segment, requesting session initialization before foreground capture.
    pub fn start(run: RunId, at: Timestamp) -> Result<StartedCapture, StartCaptureError> {
        at.validate_capture()
            .map_err(|source| StartCaptureError { source })?;
        at.mono
            .checked_add(limits::CHECKPOINT_PERIOD)
            .map_err(|source| StartCaptureError { source })?;
        let midnight = at
            .next_midnight()
            .map_err(|source| StartCaptureError { source })?;
        Deadline::Utc(midnight)
            .mono_at(at)
            .map_err(|source| StartCaptureError { source })?;
        let mut ids = IdAllocator::default();
        let clock = ClockLedger::new(run, at, &mut ids);
        let mut timed = TimedPolicyState::default();
        timed.register(
            SchedulerKind::Maintenance,
            Deadline::Mono(clock.maintenance_deadline()),
        );
        timed.register(
            SchedulerKind::Midnight,
            Deadline::Mono(
                Deadline::Utc(midnight)
                    .mono_at(at)
                    .map_err(|source| StartCaptureError { source })?,
            ),
        );
        let mut core = Self {
            clock,
            ledger: BatchLedger::new(),
            ids,
            phase: Phase::startup(),
            tracker: ForegroundTracker::new(),
            web: WebCorrelator::default(),
            availability: AvailabilityTracker::new(at),
            gaps: GapLedger::default(),
            epoch: None,
            timed,
        };
        let mut step = CaptureStep {
            writes: vec![
                CaptureWrite::OpenRun { run, at },
                CaptureWrite::OpenClockSegment {
                    segment: core.clock.segment(),
                    at,
                },
            ],
            effects: vec![CaptureEffect::QuerySession],
            ..CaptureStep::default()
        };
        core.finish(at, &mut step);
        Ok(StartedCapture { core, step })
    }

    /// Returns session-wide policies after the most recent capture boundary.
    pub fn timed_states(&self) -> Vec<super::TimedState> {
        self.timed.active()
    }

    /// Produces one atomic write plan; persistence acknowledgements never allocate row identifiers.
    pub fn step(&mut self, input: CaptureInput) -> Result<CaptureStep, StepCaptureError> {
        let mut step = CaptureStep::default();
        if self.phase.ended() {
            return Ok(step);
        }
        let CaptureInput { at, rules, event } = input;
        self.clock.validate_input(at, &event, &self.ledger)?;
        self.clock.observe(at);
        let context = self.prepare_step(at, &rules, &event, &mut step)?;
        let at = self.clock.ordered_boundary(at)?;
        self.dispatch(event, at, &rules, &mut step)?;
        self.confirm_boundary(at, &mut step);
        self.append_coverage(at, context, &mut step);
        Ok(step)
    }
    fn prepare_step(
        &mut self,
        at: Timestamp,
        rules: &RuleSnapshot,
        event: &CaptureEvent,
        step: &mut CaptureStep,
    ) -> Result<StepContext, AdvanceTimeError> {
        let mut previous_at = if self.phase.initialized() {
            self.clock.last_at()
        } else {
            self.clock.startup_boundary()
        };
        if let Some(waiting) = self.phase.waiting()
            && waiting.mono < previous_at.mono
        {
            previous_at = waiting;
        }
        let context = StepContext {
            coverage: self.clock.coverage_start(previous_at, self.gaps.coverage()),
            old_state: self.state(),
        };
        // Settle first observations before policy or midnight work can reference their instances.
        match event {
            CaptureEvent::Committed(batch) => {
                self.settle_batch(*batch, BatchSettlement::Committed, step)
            }
            CaptureEvent::BatchDiscarded(batch) => {
                self.settle_batch(*batch, BatchSettlement::Discarded, step)
            }
            _ => {}
        }
        if let Some(reason) = self.clock.change_reason(at, event, &self.phase) {
            self.clock_boundary(at, reason, step)?;
        }
        let at = self.clock.ordered_boundary(at)?;
        if !matches!(
            event,
            CaptureEvent::PersistenceGap { .. } | CaptureEvent::BatchDiscarded(_)
        ) {
            self.restore_availability(at, step);
        }
        if !matches!(event, CaptureEvent::BatchDiscarded(_)) {
            self.adopt_rules(at, rules, event, step)?;
        }
        // Every input can arrive after midnight even if its timer notification was delayed.
        if !matches!(
            event,
            CaptureEvent::EventOverload
                | CaptureEvent::PersistenceGap { .. }
                | CaptureEvent::BatchDiscarded(_)
        ) {
            self.split_foreground(at, step)?;
        }
        Ok(context)
    }
    fn adopt_rules(
        &mut self,
        at: Timestamp,
        rules: &RuleSnapshot,
        event: &CaptureEvent,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let epoch_changed = self.epoch.is_some_and(|epoch| rules.epoch() > epoch);
        self.epoch = Some(match self.epoch {
            Some(epoch) => epoch.max(rules.epoch()),
            None => rules.epoch(),
        });
        if epoch_changed
            && !matches!(
                event,
                CaptureEvent::PolicyChanged(_)
                    | CaptureEvent::Shutdown
                    | CaptureEvent::EventOverload
                    | CaptureEvent::PersistenceGap { .. }
            )
        {
            self.policy_boundary(at, PolicyObservation::Refresh, rules, step)?;
        }
        Ok(())
    }
    fn dispatch(
        &mut self,
        event: CaptureEvent,
        at: Timestamp,
        rules: &RuleSnapshot,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        match event {
            CaptureEvent::Session(status) => self.session(status, at, step)?,
            CaptureEvent::Foreground { source, foreground } => {
                self.on_foreground(source, foreground, at, rules, step)?
            }
            CaptureEvent::BrowserState { stream, snapshot } => {
                self.web.update(stream, snapshot);
                self.reevaluate_browser(
                    stream.family,
                    at,
                    rules,
                    WebEndReason::BrowserState,
                    step,
                )?;
            }
            CaptureEvent::BrowserStreamClosed { stream } => {
                self.web.remove(stream.id);
                self.reevaluate_browser(
                    stream.family,
                    at,
                    rules,
                    WebEndReason::Disconnected,
                    step,
                )?;
            }
            CaptureEvent::UntriggeredChange {
                previous_window,
                reviewed_window,
            } => {
                step.effects.push(CaptureEffect::UntriggeredChange {
                    previous_window,
                    reviewed_window,
                });
            }
            CaptureEvent::Destroy(id) => self.destroy(id, at, step),
            CaptureEvent::DestroyWindow { handle, .. } => {
                if let Some(id) = self.tracker.live_id(handle) {
                    self.destroy(id, at, step);
                }
            }
            CaptureEvent::Stop(change) => self.stop(change, at, step)?,
            CaptureEvent::ClockChanged(_) => {}
            CaptureEvent::Wake => self.wake(at, rules, step)?,
            CaptureEvent::Idle(sample) => self.idle(sample, at, step)?,
            CaptureEvent::PolicyChanged(foreground) => {
                self.policy_boundary(at, foreground, rules, step)?
            }
            CaptureEvent::RegisterDeadline { owner, deadline } => {
                self.register_deadline(owner, deadline, at, rules, step)?
            }
            CaptureEvent::SetTimedState(state) => {
                self.set_timed_state(state, super::timed::GrantEvidence::Live, at, rules, step)?
            }
            CaptureEvent::RestoreTimedState(state) => self.set_timed_state(
                state,
                super::timed::GrantEvidence::Restored,
                at,
                rules,
                step,
            )?,
            CaptureEvent::CancelTimedPolicy(owner) => {
                self.cancel_timed_state(owner, at, rules, step)?
            }
            CaptureEvent::CancelDeadline(owner) => {
                self.timed.cancel_deadline(owner, step);
            }
            CaptureEvent::EventOverload => {
                self.begin_gap(self.clock.last_at(), GapReason::EventOverload, step)?
            }
            CaptureEvent::PersistenceGap {
                reason,
                lost_through,
            } => self.persistence_gap(reason, lost_through, step)?,
            CaptureEvent::Committed(_) | CaptureEvent::BatchDiscarded(_) => {}
            CaptureEvent::Shutdown => self.shutdown(at, step)?,
        }
        Ok(())
    }
    fn on_foreground(
        &mut self,
        source: ObservationSource,
        mut foreground: Foreground,
        at: Timestamp,
        rules: &RuleSnapshot,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        if let Foreground::Window { privacy, .. } = &mut foreground
            && let Some(mode) = self.timed.privacy(self.clock.observed())
        {
            privacy.mode = mode;
        }
        self.foreground(
            ForegroundReading {
                source,
                foreground,
                at,
            },
            EvaluationContext::fresh(rules),
            step,
        )?;
        Ok(())
    }
    #[cfg(test)]
    pub(super) fn retained_windows(&self) -> usize {
        self.tracker.retained_windows()
    }
    #[cfg(test)]
    pub(super) fn allowed_window_count(&self) -> usize {
        self.tracker.allowed_window_count()
    }
    #[cfg(test)]
    pub(super) fn title_history_count(&self) -> usize {
        self.tracker.history_count()
    }
    fn destroy(&mut self, id: WindowId, at: Timestamp, step: &mut CaptureStep) {
        self.tracker.destroy(id, at, step);
        if self.tracker.instance() == Some(id) {
            self.phase.request_review();
            step.effects.push(CaptureEffect::ReviewForeground);
        }
    }
    fn set_timed_state(
        &mut self,
        state: super::TimedState,
        evidence: super::timed::GrantEvidence,
        at: Timestamp,
        rules: &RuleSnapshot,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let state = state.normalized()?;
        let owner = state.owner();
        let until = state.until;
        if owner == TimedPolicyKind::Privacy {
            self.tracker.expire_privacy();
        }
        self.timed.install(state.clone(), evidence);
        step.writes.push(CaptureWrite::SetTimedState(state));
        if owner == TimedPolicyKind::Pause && until > self.clock.observed().utc {
            self.stop(StopChange::Begin(StopReason::Paused), at, step)?;
        }
        self.timed.register(owner, Deadline::Utc(until));
        self.wake(at, rules, step)?;
        if until > self.clock.observed().utc {
            self.policy_boundary(at, PolicyObservation::Refresh, rules, step)?;
        }
        step.effects.push(CaptureEffect::CheckIdle);
        Ok(())
    }
    fn cancel_timed_state(
        &mut self,
        owner: TimedPolicyKind,
        at: Timestamp,
        rules: &RuleSnapshot,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        self.timed.cancel_policy(owner);
        step.writes.push(CaptureWrite::ClearTimedPolicy(owner));
        if owner == TimedPolicyKind::Pause {
            self.stop(StopChange::End(StopReason::Paused), at, step)?;
        }
        if owner == TimedPolicyKind::Privacy {
            self.tracker.expire_privacy();
        }
        self.policy_boundary(at, PolicyObservation::Refresh, rules, step)?;
        step.effects.push(CaptureEffect::CheckIdle);
        Ok(())
    }
    fn register_deadline(
        &mut self,
        owner: SchedulerKind,
        deadline: Deadline,
        at: Timestamp,
        rules: &RuleSnapshot,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        self.timed.register_persisted(owner, deadline, step);
        self.wake(at, rules, step)?;
        Ok(())
    }
    fn persistence_gap(
        &mut self,
        reason: GapReason,
        lost_through: Timestamp,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        self.phase.take_interval();
        self.web.clear();
        self.phase.take_waiting();
        self.gaps.clear();
        self.availability.defer_reopen();
        let boundary = self.clock.ordered_boundary(Timestamp {
            mono: lost_through.mono.max(self.clock.anchor().mono),
            ..lost_through
        })?;
        self.begin_gap(boundary, reason, step)?;
        Ok(())
    }
    fn restore_availability(&mut self, at: Timestamp, step: &mut CaptureStep) {
        // Loss feedback must not allocate another batch while an in-flight transaction fills the budget.
        // Rebuild masks on subsequent work or a durable acknowledgement instead.
        let boundary = self.clock.anchor().project(at.mono);
        self.availability
            .restore(self.clock.position(boundary), &mut self.ids, step);
    }
    fn shutdown(&mut self, at: Timestamp, step: &mut CaptureStep) -> Result<(), AdvanceTimeError> {
        self.clock.record_startup_gap(&self.phase, at, step);
        self.gaps.finish_waiting(
            &mut self.phase,
            self.clock.segment(),
            at,
            IntervalEndReason::Shutdown,
        );
        self.gaps.record_waiting_gaps(step);
        self.close_interval(at, IntervalEndReason::Shutdown, step);
        self.close_all_availability(at, AvailabilityEndReason::Shutdown, step)?;
        self.close_gap(at, step);
        step.writes.push(CaptureWrite::CloseClockSegment {
            segment: self.clock.segment(),
            at,
            reason: ClockEndReason::RunEnd,
        });
        step.writes.push(CaptureWrite::CloseRun {
            run: self.clock.run(),
            at,
            reason: RunEndReason::Shutdown,
        });
        self.phase = Phase::Ended;
        Ok(())
    }
    fn confirm_boundary(&mut self, at: Timestamp, step: &mut CaptureStep) {
        let boundary = step.writes.iter().any(|write| {
            matches!(
                write,
                CaptureWrite::OpenInterval(_)
                    | CaptureWrite::CloseInterval { .. }
                    | CaptureWrite::OpenWebInterval(_)
                    | CaptureWrite::CloseWebInterval { .. }
                    | CaptureWrite::OpenAvailability(_)
                    | CaptureWrite::CloseAvailability { .. }
                    | CaptureWrite::ObserveWindow { .. }
                    | CaptureWrite::OpenClockSegment { .. }
            )
        });
        if boundary
            && !self.phase.ended()
            && !step
                .writes
                .iter()
                .any(|write| matches!(write, CaptureWrite::Checkpoint(_)))
        {
            self.checkpoint(at, step);
        }
    }
    fn append_coverage(&mut self, at: Timestamp, mut context: StepContext, step: &mut CaptureStep) {
        self.clock.append_coverage(
            at,
            &mut context.coverage,
            self.gaps.is_empty(),
            self.phase.ended(),
            step,
        );
        if context.old_state != self.state() {
            step.effects.push(CaptureEffect::StateChanged(self.state()));
        }
        self.finish(at, step);
    }

    /// Returns only sanitized state, suitable for subscriptions and tray rendering.
    pub fn state(&self) -> CaptureState {
        self.phase.state()
    }
    /// Projects the current interval's allowed fields for subscriptions and tray state.
    #[must_use]
    pub fn foreground_view(&self) -> Option<ForegroundView> {
        self.tracker.view(&self.phase)
    }
    /// Last transaction acknowledged by the store shell.
    pub fn committed_batch(&self) -> BatchId {
        self.ledger.committed()
    }

    fn settle_batch(&mut self, batch: BatchId, outcome: BatchSettlement, step: &mut CaptureStep) {
        self.ledger.settle(batch, outcome);
        if self.tracker.settle(batch, outcome) {
            // The dependent interval was discarded too; closing it would reference a missing row.
            self.phase.take_interval();
            self.web.clear();
            self.phase.request_review();
            self.tracker.forget();
            step.effects.push(CaptureEffect::ReviewForeground);
        }
    }
    fn finish(&mut self, at: Timestamp, step: &mut CaptureStep) {
        if !step.writes.is_empty() {
            if step.coverage.is_empty() {
                step.coverage.push(SegmentRange {
                    segment: self.clock.segment(),
                    range: TimeRange { start: at, end: at },
                });
            }
            let batch = self.ledger.emit(&mut self.ids);
            self.tracker.enqueue(batch);
            step.batch = Some(batch);
        }
        step.effects
            .push(CaptureEffect::ScheduleTimer(if self.phase.ended() {
                Timer::Cancel
            } else {
                match self
                    .timed
                    .next(self.clock.observed())
                    .expect("deadline arithmetic validated before the transition")
                {
                    Some(at) => Timer::Arm(at),
                    None => Timer::Cancel,
                }
            }));
    }
    fn open_availability(
        &mut self,
        reason: AvailabilityReason,
        at: Timestamp,
        idle: Option<IdleRecord>,
        step: &mut CaptureStep,
    ) {
        self.availability
            .open(reason, self.clock.position(at), idle, &mut self.ids, step);
    }
    fn close_availability(
        &mut self,
        reason: AvailabilityReason,
        at: Timestamp,
        end: AvailabilityEndReason,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        self.availability
            .close(reason, at, end, &mut self.ids, step)
    }
    fn close_all_availability(
        &mut self,
        at: Timestamp,
        end: AvailabilityEndReason,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        self.availability.close_all(at, end, &mut self.ids, step)
    }
    fn session(
        &mut self,
        status: SessionStatus,
        at: Timestamp,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let write_start = step.writes.len();
        match status {
            SessionStatus::Unavailable => self.session_unavailable(at, step),
            SessionStatus::Ready(reasons) => self.session_ready(reasons, at, step)?,
        }
        for write in step
            .writes
            .get_mut(write_start..)
            .expect("write boundary is within the current batch")
        {
            if let CaptureWrite::Checkpoint(point) = write {
                point.at = at;
                point.commit_by_mono = at.mono.advance(limits::BATCH_WAIT);
            }
        }
        Ok(())
    }
    fn session_unavailable(&mut self, at: Timestamp, step: &mut CaptureStep) {
        if self.phase.ready() {
            self.close_interval(at, IntervalEndReason::Disconnected, step);
            self.open_availability(
                AvailabilityReason::Stopped(StopReason::Disconnected),
                at,
                None,
                step,
            );
            let mut reasons = self.phase.reasons();
            reasons.insert(StopReason::Disconnected);
            self.phase.stop(reasons, self.phase.resume_target());
        }
        self.phase.session_unavailable();
        step.effects.push(CaptureEffect::QuerySession);
    }
    fn session_ready(
        &mut self,
        reasons: BTreeSet<StopReason>,
        at: Timestamp,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let boundary = if self.phase.initialized() {
            at
        } else {
            self.clock.startup_boundary()
        };
        self.phase.session_ready();
        for reason in [StopReason::Locked, StopReason::Disconnected] {
            self.stop(
                if reasons.contains(&reason) {
                    StopChange::Begin(reason)
                } else {
                    StopChange::End(reason)
                },
                boundary,
                step,
            )?;
        }
        for reason in reasons {
            self.stop(StopChange::Begin(reason), boundary, step)?;
        }
        if self.phase.reasons().is_empty()
            && self.phase.interval().is_none()
            && self.phase.gap().is_none()
        {
            self.phase.wait(boundary);
        }
        self.phase.request_review();
        step.effects.push(CaptureEffect::ReviewForeground);
        Ok(())
    }
    fn stop(
        &mut self,
        change: StopChange,
        at: Timestamp,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        match change {
            StopChange::Begin(reason) => self.begin_stop(reason, at, step),
            StopChange::End(reason) => self.end_stop(reason, at, step)?,
        }
        Ok(())
    }
    fn begin_stop(&mut self, reason: StopReason, at: Timestamp, step: &mut CaptureStep) {
        let mut reasons = self.phase.reasons();
        if !reasons.insert(reason) {
            return;
        }
        if !self.phase.initialized() {
            self.clock.record_startup_gap(&self.phase, at, step);
            self.clock.set_startup_boundary(at);
        }
        let resume = self.phase.resume_target();
        self.gaps.finish_waiting(
            &mut self.phase,
            self.clock.segment(),
            at,
            reason.end_reason(),
        );
        self.close_gap(at, step);
        self.close_interval(at, reason.end_reason(), step);
        self.phase.stop(reasons, resume);
        self.open_availability(AvailabilityReason::Stopped(reason), at, None, step);
        self.checkpoint(at, step);
    }
    fn end_stop(
        &mut self,
        reason: StopReason,
        at: Timestamp,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let mut reasons = self.phase.reasons();
        if !reasons.remove(&reason) {
            return Ok(());
        }
        if !self.phase.initialized() {
            self.clock.set_startup_boundary(at);
        }
        let resume = self.phase.resume_target();
        self.phase.stop(reasons, resume);
        self.close_availability(
            AvailabilityReason::Stopped(reason),
            at,
            AvailabilityEndReason::Resumed,
            step,
        )?;
        if self.phase.reasons().is_empty() && self.phase.ready() {
            match resume {
                ResumeTarget::Gap(reason) => self.phase.mark_gap(GapSpan { since: at, reason }),
                ResumeTarget::Review => self.phase.wait(at),
            }
            step.effects.push(CaptureEffect::ReviewForeground);
        }
        Ok(())
    }

    fn checkpoint(&mut self, at: Timestamp, step: &mut CaptureStep) {
        self.gaps.checkpoint(&mut self.phase, &self.clock, at, step);
        step.writes.push(CaptureWrite::Checkpoint(Checkpoint {
            run: self.clock.run(),
            segment: self.clock.segment(),
            interval: self.phase.interval().as_ref().map(|row| row.id),
            web: self.web.id(),
            availability: self.availability.open_ids(),
            at,
            commit_by_mono: at.mono.advance(limits::BATCH_WAIT),
        }));
    }
    fn clock_boundary(
        &mut self,
        at: Timestamp,
        reason: ClockEndReason,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let old_end = self.clock.ordered_boundary(at)?;
        self.clock.record_startup_gap(&self.phase, old_end, step);
        self.gaps.finish_waiting(
            &mut self.phase,
            self.clock.segment(),
            old_end,
            IntervalEndReason::ClockJump,
        );
        self.split_foreground(old_end, step)?;
        self.close_interval(old_end, IntervalEndReason::ClockJump, step);
        let active = self.availability.evidence();
        // A resume supplies wall time for the suspended mask, while foreground ends
        // through the old segment's monotonic projection.
        let availability_end = if reason == ClockEndReason::Resume && at.utc >= old_end.utc {
            at
        } else {
            old_end
        };
        self.close_all_availability(availability_end, AvailabilityEndReason::ClockJump, step)?;
        let gap = self.phase.gap().map(|gap| gap.reason);
        self.close_gap(old_end, step);
        step.writes.push(CaptureWrite::CloseClockSegment {
            segment: self.clock.segment(),
            at: old_end,
            reason,
        });
        self.clock.reopen(at, &mut self.ids);
        step.writes.push(CaptureWrite::OpenClockSegment {
            segment: self.clock.segment(),
            at,
        });
        for AvailabilityEvidence { reason, idle } in active {
            self.open_availability(reason, at, idle, step);
        }
        if let Some(reason) = gap {
            self.phase.mark_gap(GapSpan { since: at, reason });
        } else if self.phase.ready() && self.phase.reasons().is_empty() {
            self.phase.wait(at);
        }
        self.phase.request_review();
        self.timed.register(
            SchedulerKind::Midnight,
            Deadline::Mono(Deadline::Utc(at.next_midnight()?).mono_at(at)?),
        );
        step.effects.push(CaptureEffect::ReviewForeground);
        Ok(())
    }
    fn idle(
        &mut self,
        sample: IdleSample,
        at: Timestamp,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        if !self.phase.initialized() {
            return Ok(());
        }
        let mut sample = sample;
        let app = if self.phase.ready()
            && !self.phase.needs_review()
            && self.phase.reasons().is_empty()
        {
            self.tracker.app()
        } else {
            None
        };
        sample
            .exceptions
            .extend(self.timed.grants(self.clock.observed(), app));
        let decision = sample.decide_at(self.clock.observed(), at)?;
        self.timed.register(
            SchedulerKind::Idle,
            Deadline::Mono(decision.next_check_mono),
        );
        match self
            .availability
            .apply_idle(decision, at.mono, self.clock.anchor().mono)
        {
            AvailabilityAction::Preserve(error) => {
                step.effects.push(CaptureEffect::IdleSampleFailed(error))
            }
            AvailabilityAction::Open(mut record) => {
                record.start = self.clock.ordered_boundary(record.start)?;
                self.open_availability(AvailabilityReason::Idle, record.start, Some(record), step)
            }
            AvailabilityAction::Close(reason) => {
                self.close_availability(AvailabilityReason::Idle, at, reason, step)?
            }
        }
        Ok(())
    }
    fn begin_gap(
        &mut self,
        at: Timestamp,
        reason: GapReason,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        if self.phase.gap().is_none() && self.phase.reasons().is_empty() {
            let at = self.clock.ordered_boundary(Timestamp {
                mono: at.mono.max(self.clock.anchor().mono),
                ..at
            })?;
            self.gaps.finish_waiting(
                &mut self.phase,
                self.clock.segment(),
                at,
                IntervalEndReason::CaptureGap,
            );
            self.gaps.record_waiting_gaps(step);
            self.split_foreground(at, step)?;
            self.close_interval(at, IntervalEndReason::CaptureGap, step);
            self.phase.mark_gap(GapSpan { since: at, reason });
        }
        if !self.phase.reasons().is_empty() {
            self.phase
                .stop(self.phase.reasons(), ResumeTarget::Gap(reason));
        }
        self.phase.request_review();
        self.tracker.forget();
        step.effects.push(CaptureEffect::DiscardQueuedObservations);
        step.effects.push(CaptureEffect::ReviewForeground);
        Ok(())
    }
    fn wake(
        &mut self,
        at: Timestamp,
        rules: &RuleSnapshot,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let due = self.timed.take_due(self.clock.observed());
        for owner in due {
            match owner {
                DeadlineKind::Scheduler(owner) => self.wake_scheduler(owner, at, step)?,
                DeadlineKind::Policy(owner) => self.expire_policy(owner, at, rules, step)?,
            }
        }
        Ok(())
    }
    fn wake_scheduler(
        &mut self,
        owner: SchedulerKind,
        at: Timestamp,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        self.timed.settle_scheduler(owner, step);
        match owner {
            SchedulerKind::Maintenance => {
                self.tracker.prune_histories(at.mono);
                if at.mono
                    > self
                        .clock
                        .maintenance_deadline()
                        .advance(limits::BATCH_WAIT)
                {
                    self.begin_gap(self.clock.last_at(), GapReason::EventOverload, step)?;
                }
                self.checkpoint(at, step);
                self.clock.maintain(at);
                let refresh = match self.phase.interval() {
                    Some(_) => self.tracker.metadata_refresh(),
                    None => MetadataRefresh::Settled,
                };
                step.effects.push(match refresh {
                    MetadataRefresh::Pending => CaptureEffect::ReviewForeground,
                    MetadataRefresh::Settled => CaptureEffect::FallbackReviewForeground,
                });
                self.timed.register(
                    owner,
                    Deadline::Mono(at.mono.advance(limits::CHECKPOINT_PERIOD)),
                );
            }
            SchedulerKind::Midnight => {
                self.split_foreground(at, step)?;
                self.timed.register(
                    owner,
                    Deadline::Mono(Deadline::Utc(at.next_midnight()?).mono_at(at)?),
                );
            }
            SchedulerKind::Idle => step.effects.push(CaptureEffect::CheckIdle),
        }
        Ok(())
    }
    fn expire_policy(
        &mut self,
        owner: TimedPolicyKind,
        at: Timestamp,
        rules: &RuleSnapshot,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        step.writes.push(CaptureWrite::ClearTimedPolicy(owner));
        self.timed.remove(owner);
        if owner == TimedPolicyKind::Pause {
            self.stop(StopChange::End(StopReason::Paused), at, step)?;
        }
        if owner == TimedPolicyKind::Privacy {
            self.tracker.expire_privacy();
        }
        self.policy_boundary(at, PolicyObservation::Refresh, rules, step)?;
        step.effects.push(CaptureEffect::PolicyExpired(owner));
        step.effects.push(CaptureEffect::CheckIdle);
        Ok(())
    }
}

#[derive(Debug)]
struct StepContext {
    coverage: CoverageStart,
    old_state: CaptureState,
}
