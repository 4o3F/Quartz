//! Capture work units and nonblocking submission to the shared command budget.

use super::timed::PublishTimedPolicies;
use super::{
    DatabaseCommand, Feedback, MainCommand, MainPort, Observation, ObservedEvent,
    SendMainCommandError, Shutdown,
};
use crate::core::{
    foreground::{CreateForeground, EventKind, ForegroundResolve, Resolution},
    sources::ClockReader,
};
use crate::persistence::WriteQueue;
use crate::store::capture::CaptureStartup;
use crossbeam_channel::{Receiver, Sender, TrySendError, select_biased};
use quartz_domain::{
    capture::{
        BrowserAudible, BrowserFamily, BrowserFocus, BrowserSnapshot, BrowserStreamKey,
        BrowserStreamRef, BrowserTab, BrowserWindowState, CaptureCore, CaptureEffect, CaptureEvent,
        CaptureInput, CaptureParts, CaptureState, CaptureStep, CaptureWrite, ClockChange, Deadline,
        MonoInstant, PolicyObservation, RunEndReason, RunId, SchedulerKind, SessionStatus,
        StepCaptureError, StopChange, StopReason, Timestamp, Title,
    },
    rules::registry::SnapshotCell,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub(crate) enum RunCaptureLoopError {
    #[snafu(display("could not schedule protocol deadline"))]
    Deadline {
        source: quartz_domain::capture::AdvanceTimeError,
    },
    #[snafu(display("could not deliver protocol deadline"))]
    ProtocolDeadline {
        source: crate::core::app::SelfregAdmissionError,
    },
    #[snafu(display("could not create foreground resolver"))]
    CreateResolver {
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[snafu(display("capture input channel disconnected"))]
    Receive {
        source: crossbeam_channel::RecvError,
    },
    #[snafu(display("could not publish capture effects"))]
    Publish { source: SendMainCommandError },
    #[snafu(display("could not advance capture"))]
    Step { source: StepCaptureError },
    #[snafu(display("could not notify database"))]
    Notify,
    #[snafu(display("database ended before capture shutdown"))]
    UnexpectedDatabaseEnd,
    #[snafu(display("could not await database shutdown"))]
    Shutdown {
        source: crossbeam_channel::RecvTimeoutError,
    },
}
impl From<SendMainCommandError> for RunCaptureLoopError {
    fn from(source: SendMainCommandError) -> Self {
        Self::Publish { source }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Settlement {
    Deferred,
    Final {
        reason: RunEndReason,
        deadline: Instant,
    },
}
enum CaptureWork {
    Monitor(super::MonitorPlan),
    Shutdown(Shutdown),
    Observation(Observation),
    Feedback(Feedback),
}

pub(super) struct CaptureLoop {
    pub deadlines: super::deadlines::AppDeadlines,
    pub deadline_requests: super::deadlines::DeadlinePublisher,
    pub committed_sequence: u64,
    pub monitor: Receiver<super::MonitorPlan>,
    pub monitor_plan: Option<super::MonitorPlan>,
    pub task_monitor: Option<super::selfreg::monitor::Monitor>,
    pub core: CaptureCore,
    pub run: RunId,
    pub at: Timestamp,
    pub snapshots: SnapshotCell,
    pub observed: Receiver<Observation>,
    pub pending_control: Option<ObservedEvent>,
    pub discard_remaining: usize,
    pub replies: Receiver<Feedback>,
    pub stop: Receiver<Shutdown>,
    pub database: Sender<DatabaseCommand>,
    pub writer: WriteQueue,
    pub main: MainPort,
    pub overloaded: Arc<AtomicBool>,
    pub clock: Arc<dyn ClockReader>,
}
impl CaptureLoop {
    pub(super) fn initialize(
        &mut self,
        step: CaptureStep,
        startup: CaptureStartup,
    ) -> Result<(), RunCaptureLoopError> {
        self.main.send(MainCommand::CaptureSnapshot {
            state: self.core.state(),
            foreground: self.core.foreground_view(),
            timed: self.core.published_timed_policies(),
        })?;
        self.publish(step, self.at, Settlement::Deferred)?;
        for deadline in startup.deadlines {
            let event = CaptureEvent::RegisterDeadline {
                owner: deadline.owner,
                deadline: Deadline::Utc(deadline.at),
            };
            self.step(ObservedEvent { at: self.at, event }, Settlement::Deferred)?;
        }
        for state in startup.policies {
            self.step(
                ObservedEvent {
                    at: self.at,
                    event: CaptureEvent::RestoreTimedState(state),
                },
                Settlement::Deferred,
            )?;
        }
        Ok(())
    }
    pub(super) fn run(
        &mut self,
        create_foreground: CreateForeground,
    ) -> Result<(), RunCaptureLoopError> {
        let mut foreground =
            create_foreground().map_err(|source| RunCaptureLoopError::CreateResolver { source })?;
        loop {
            match self.next_work()? {
                CaptureWork::Shutdown(stop) => return self.shutdown(stop, foreground.as_mut()),
                CaptureWork::Observation(observation) => {
                    self.observe(observation, foreground.as_mut())?
                }
                CaptureWork::Feedback(feedback) => self.feedback(feedback)?,
                CaptureWork::Monitor(mut plan) => {
                    if self
                        .monitor_plan
                        .as_ref()
                        .is_none_or(|previous| plan.version >= previous.version)
                    {
                        let now = self.clock.read().map_err(|source| {
                            RunCaptureLoopError::CreateResolver {
                                source: Box::new(source),
                            }
                        })?;
                        self.deadlines
                            .replace_protocol(plan.deadlines.clone())
                            .map_err(|source| RunCaptureLoopError::Deadline { source })?;
                        match plan.monitoring.take() {
                            Some(plan) => match &mut self.task_monitor {
                                Some(monitor) => monitor.configure(plan, &mut self.deadlines),
                                None => {
                                    self.task_monitor = Some(super::selfreg::monitor::Monitor::new(
                                        plan,
                                        &mut self.deadlines,
                                    ))
                                }
                            },
                            None => {
                                if let Some(monitor) = self.task_monitor.take() {
                                    monitor.stop(&mut self.deadlines);
                                }
                            }
                        }
                        self.monitor_plan = if plan.snapshot.is_some() {
                            Some(plan)
                        } else {
                            None
                        };
                        self.monitor_turn(now)?;
                        self.protocol_turn(now)?;
                    }
                }
            }
        }
    }
    fn next_work(&mut self) -> Result<CaptureWork, RunCaptureLoopError> {
        if let Ok(stop) = self.stop.try_recv() {
            return Ok(CaptureWork::Shutdown(stop));
        }
        self.drain_discarded();
        if let Some(event) = self.pending_control.take() {
            return Ok(CaptureWork::Observation(Observation::Event(event)));
        }
        select_biased! {
            recv(self.stop) -> stop => stop.map(CaptureWork::Shutdown).map_err(|_| RunCaptureLoopError::Receive { source: crossbeam_channel::RecvError }),
            recv(self.replies) -> reply => reply.map(CaptureWork::Feedback).map_err(|_| RunCaptureLoopError::Receive { source: crossbeam_channel::RecvError }),
            recv(self.monitor) -> plan => plan.map(CaptureWork::Monitor).map_err(|_| RunCaptureLoopError::Receive { source: crossbeam_channel::RecvError }),
            recv(self.observed) -> observation => observation.map(CaptureWork::Observation).map_err(|_| RunCaptureLoopError::Receive { source: crossbeam_channel::RecvError }),
        }
    }
    fn shutdown(
        &mut self,
        stop: Shutdown,
        foreground: &mut dyn ForegroundResolve,
    ) -> Result<(), RunCaptureLoopError> {
        self.drain_observations(foreground)?;
        self.step(
            ObservedEvent {
                at: match stop.at {
                    super::ShutdownTime::Sampled(at) => at,
                    super::ShutdownTime::LastObservation => self.at,
                },
                event: CaptureEvent::Shutdown,
            },
            Settlement::Final {
                reason: stop.reason,
                deadline: stop.deadline,
            },
        )?;
        self.wait_for_database(stop.deadline)
    }
    fn drain_observations(
        &mut self,
        foreground: &mut dyn ForegroundResolve,
    ) -> Result<(), RunCaptureLoopError> {
        loop {
            self.drain_discarded();
            if let Some(event) = self.pending_control.take() {
                self.step(event, Settlement::Deferred)?;
            } else if let Ok(observation) = self.observed.try_recv() {
                self.observe(observation, foreground)?;
            } else {
                break;
            }
        }
        Ok(())
    }
    fn wait_for_database(&self, deadline: Instant) -> Result<(), RunCaptureLoopError> {
        loop {
            match self
                .replies
                .recv_deadline(deadline)
                .map_err(|source| RunCaptureLoopError::Shutdown { source })?
            {
                Feedback::Ended => return Ok(()),
                Feedback::Events(_) | Feedback::RulesChanged => {}
            }
        }
    }
    fn observe(
        &mut self,
        observation: Observation,
        foreground: &mut dyn ForegroundResolve,
    ) -> Result<(), RunCaptureLoopError> {
        if self.overloaded.swap(false, Ordering::AcqRel) {
            let observed_at = match &observation {
                Observation::Event(event) => event.at,
                Observation::Foreground(snapshot) => snapshot.at,
                Observation::Browser(input) => input.at(),
            };
            let at = if observed_at.mono < self.at.mono {
                self.at
            } else {
                observed_at
            };
            match observation {
                Observation::Event(event)
                    if matches!(
                        event.event,
                        CaptureEvent::SetTimedState(_)
                            | CaptureEvent::CancelTimedPolicy(_)
                            | CaptureEvent::BrowserStreamClosed { .. }
                    ) =>
                {
                    self.pending_control = Some(event);
                }
                Observation::Browser(
                    input @ crate::ipc::browser::BrowserInput::StreamClosed(_),
                ) => {
                    self.pending_control = Some(browser_observation(input));
                }
                Observation::Event(_)
                | Observation::Foreground(_)
                | Observation::Browser(crate::ipc::browser::BrowserInput::State { .. }) => {}
            }
            self.discard_observations();
            self.step(
                ObservedEvent {
                    at,
                    event: CaptureEvent::EventOverload,
                },
                Settlement::Deferred,
            )
        } else {
            match observation {
                Observation::Event(event) => self.step(event, Settlement::Deferred),
                Observation::Foreground(snapshot) => {
                    let callback_at = snapshot.at.mono;
                    let kind = snapshot.kind;
                    let event_time_ms = snapshot.event_time_ms;
                    match foreground.resolve(snapshot) {
                        Resolution::Event(event) => {
                            self.step(event, Settlement::Deferred)?;
                            if let Some(event_time_ms) = event_time_ms {
                                self.trace_callback_latency(callback_at, kind, event_time_ms);
                            }
                            Ok(())
                        }
                        Resolution::Review => {
                            self.main
                                .send(MainCommand::Effect(CaptureEffect::ReviewForeground))?;
                            Ok(())
                        }
                    }
                }
                Observation::Browser(input) => {
                    self.step(browser_observation(input), Settlement::Deferred)
                }
            }
        }
    }
    fn trace_callback_latency(
        &self,
        callback_at: MonoInstant,
        kind: EventKind,
        event_time_ms: u32,
    ) {
        if !tracing::enabled!(tracing::Level::DEBUG) {
            return;
        }
        let completed = match self.clock.read() {
            Ok(at) => at.mono,
            Err(error) => {
                tracing::debug!(%error, "could not sample foreground completion clock");
                return;
            }
        };
        match completed.duration_since(callback_at) {
            Ok(elapsed) => tracing::debug!(
                ?kind,
                event_time_ms,
                callback_to_fact_ms = %elapsed.as_millis(),
                "foreground callback processed"
            ),
            Err(error) => tracing::debug!(%error, "could not measure foreground callback latency"),
        }
    }
    fn discard_observations(&mut self) {
        self.discard_remaining = self.observed.len();
        self.drain_discarded();
    }
    fn drain_discarded(&mut self) {
        // Retain one control at a time; the remaining commands stay in the bounded ingress.
        while self.pending_control.is_none() && self.discard_remaining > 0 {
            self.discard_remaining -= 1;
            match self.observed.try_recv() {
                Ok(Observation::Event(event))
                    if matches!(
                        event.event,
                        CaptureEvent::SetTimedState(_)
                            | CaptureEvent::CancelTimedPolicy(_)
                            | CaptureEvent::BrowserStreamClosed { .. }
                    ) =>
                {
                    self.pending_control = Some(event);
                }
                Ok(Observation::Browser(
                    input @ crate::ipc::browser::BrowserInput::StreamClosed(_),
                )) => {
                    self.pending_control = Some(browser_observation(input));
                }
                Ok(_) | Err(_) => {}
            }
        }
    }
    fn feedback(&mut self, feedback: Feedback) -> Result<(), RunCaptureLoopError> {
        let events = match feedback {
            Feedback::Events(events) => events,
            Feedback::RulesChanged => vec![CaptureEvent::PolicyChanged(PolicyObservation::Refresh)],
            Feedback::Ended => return Err(RunCaptureLoopError::UnexpectedDatabaseEnd),
        };
        for event in events {
            if let CaptureEvent::Committed(batch) = &event {
                self.committed_sequence = self.committed_sequence.max(batch.get());
            }
            self.step(ObservedEvent { at: self.at, event }, Settlement::Deferred)?;
        }
        Ok(())
    }
    pub(super) fn step(
        &mut self,
        mut observation: ObservedEvent,
        settlement: Settlement,
    ) -> Result<(), RunCaptureLoopError> {
        // Preserve dequeue order across producers. Late work takes effect at the last
        // accepted clock pair; payload deadlines and input evidence remain unchanged.
        // Shutdown uses this same admission after draining queued observations.
        if observation.at.mono < self.at.mono {
            observation.at = self.at;
        }
        let calendar_change = match observation.event {
            CaptureEvent::ClockChanged(_) => Some(MainCommand::ClockChanged),
            _ => None,
        };
        let policy_changed = matches!(
            observation.event,
            CaptureEvent::PolicyChanged(_)
                | CaptureEvent::SetTimedState(_)
                | CaptureEvent::CancelTimedPolicy(_)
        );
        let monitor_changed = !matches!(
            observation.event,
            CaptureEvent::Committed(_)
                | CaptureEvent::BatchDiscarded(_)
                | CaptureEvent::RegisterDeadline { .. }
                | CaptureEvent::CancelDeadline(_)
        );
        let followup = self.followup(&observation.event, observation.at);
        let event = self.normalize(observation.event);
        let step = self
            .core
            .step(CaptureInput {
                at: observation.at,
                event,
                rules: self.snapshots.load(),
            })
            .map_err(|source| RunCaptureLoopError::Step { source })?;
        self.at = observation.at;
        self.publish(step, observation.at, settlement)?;
        if monitor_changed {
            self.monitor_turn(observation.at)?;
        }
        if self.monitor_plan.is_some() {
            self.protocol_turn(observation.at)?;
        }
        if let Some(command) = calendar_change {
            self.main.send(command)?;
        }
        if policy_changed {
            self.main.send(MainCommand::PolicyChanged)?;
        }
        if let Some(event) = followup {
            self.step(
                ObservedEvent {
                    at: observation.at,
                    event,
                },
                Settlement::Deferred,
            )?;
        }
        Ok(())
    }
    fn followup(&self, event: &CaptureEvent, at: Timestamp) -> Option<CaptureEvent> {
        match event {
            CaptureEvent::Session(SessionStatus::Ready(_)) => {
                Some(CaptureEvent::RegisterDeadline {
                    owner: SchedulerKind::Idle,
                    deadline: Deadline::Mono(at.mono),
                })
            }
            _ => None,
        }
    }
    fn normalize(&self, event: CaptureEvent) -> CaptureEvent {
        match event {
            // Ending suspension already creates the resume clock segment in CaptureCore.
            CaptureEvent::ClockChanged(ClockChange::Resume) if matches!(self.core.state(), CaptureState::Stopped { ref reasons, .. } if reasons.contains(&StopReason::Suspended)) => {
                CaptureEvent::Stop(StopChange::End(StopReason::Suspended))
            }
            event => event,
        }
    }
    fn notify_database(&self) -> Result<(), RunCaptureLoopError> {
        match self.database.try_send(DatabaseCommand::Drain) {
            Ok(()) | Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Disconnected(_)) => Err(RunCaptureLoopError::Notify),
        }
    }
    fn publish(
        &mut self,
        step: CaptureStep,
        at: Timestamp,
        settlement: Settlement,
    ) -> Result<(), RunCaptureLoopError> {
        let mut parts = step.into_parts(self.run);
        if let Some(batch) = &parts.batch {
            for write in &batch.writes {
                use super::annotation::IdleAvailability;
                let change = match write {
                    CaptureWrite::OpenAvailability(row)
                        if row.reason == quartz_domain::capture::AvailabilityReason::Idle =>
                    {
                        Some(IdleAvailability::Opened {
                            id: row.id,
                            start: row.start,
                        })
                    }
                    CaptureWrite::CloseAvailability { id, at, reason } => {
                        Some(IdleAvailability::Closed {
                            id: *id,
                            at: *at,
                            reason: *reason,
                        })
                    }
                    _ => None,
                };
                if let Some(change) = change {
                    self.main.send(MainCommand::IdleAvailability(change))?;
                }
            }
        }
        if parts
            .effects
            .iter()
            .any(|effect| matches!(effect, CaptureEffect::StateChanged(_)))
            || parts.batch.as_ref().is_some_and(|batch| {
                batch.writes.iter().any(|write| {
                    matches!(
                        write,
                        CaptureWrite::OpenInterval(_)
                            | CaptureWrite::SetTimedState(_)
                            | CaptureWrite::ClearTimedPolicy(_)
                    )
                })
            })
        {
            self.main.send(MainCommand::CaptureSnapshot {
                state: self.core.state(),
                foreground: self.core.foreground_view(),
                timed: self.core.published_timed_policies(),
            })?;
        }
        for effect in std::mem::take(&mut parts.effects) {
            self.publish_effect(effect)?;
        }
        Self::set_end_reason(&mut parts, settlement);
        if parts.batch.is_some() {
            self.submit(parts, at)?;
        }
        if let Settlement::Final { deadline, .. } = settlement {
            self.writer
                .finish(crate::persistence::QueueShutdown { at, deadline });
            self.notify_database()?;
        }
        Ok(())
    }
    fn publish_effect(&mut self, effect: CaptureEffect) -> Result<(), RunCaptureLoopError> {
        if matches!(effect, CaptureEffect::StateChanged(_)) {
            return Ok(());
        }
        if effect == CaptureEffect::DiscardQueuedObservations {
            self.discard_observations();
        }
        if let CaptureEffect::ScheduleTimer(timer) = effect {
            use super::deadlines::DeadlineKey;
            match timer {
                quartz_domain::capture::Timer::Arm(at) => self
                    .deadlines
                    .register(DeadlineKey::CaptureWake, Deadline::Mono(at)),
                quartz_domain::capture::Timer::Cancel => {
                    self.deadlines.cancel(DeadlineKey::CaptureWake)
                }
            }
            return self.schedule_timer(self.at);
        }
        self.main
            .send(MainCommand::Effect(effect))
            .map_err(RunCaptureLoopError::from)
    }
    fn schedule_timer(&self, now: Timestamp) -> Result<(), RunCaptureLoopError> {
        let next = self
            .deadlines
            .next(now)
            .map_err(|source| RunCaptureLoopError::Deadline { source })?;
        let timer = next.map_or(
            quartz_domain::capture::Timer::Cancel,
            quartz_domain::capture::Timer::Arm,
        );
        self.main
            .send(MainCommand::Effect(CaptureEffect::ScheduleTimer(timer)))?;
        Ok(())
    }
    fn protocol_turn(&mut self, now: Timestamp) -> Result<(), RunCaptureLoopError> {
        let due = self.deadlines.protocol_due(now);
        if !due.is_empty() {
            self.deadline_requests
                .publish(due)
                .map_err(|source| RunCaptureLoopError::ProtocolDeadline { source })?;
        }
        self.schedule_timer(now)
    }
    fn monitor_turn(&mut self, now: Timestamp) -> Result<(), RunCaptureLoopError> {
        if self
            .task_monitor
            .as_ref()
            .is_none_or(|monitor| !monitor.is_active())
        {
            return Ok(());
        }
        let input = self.core.monitoring_input();
        let barrier = self.capture_barrier();
        if let Some(monitor) = &mut self.task_monitor {
            let due = monitor
                .observe(input, now, barrier, &mut self.deadlines)
                .map_err(|source| RunCaptureLoopError::Deadline { source })?;
            if !due.is_empty() {
                self.deadline_requests
                    .publish(due)
                    .map_err(|source| RunCaptureLoopError::ProtocolDeadline { source })?;
            }
        }
        Ok(())
    }
    pub(super) fn capture_barrier(&self) -> super::selfreg::CaptureBarrier {
        super::selfreg::CaptureBarrier {
            run: self.run,
            sequence: self.committed_sequence,
        }
    }
    fn set_end_reason(parts: &mut CaptureParts, settlement: Settlement) {
        if let Settlement::Final { reason, .. } = settlement
            && let Some(batch) = &mut parts.batch
        {
            for write in &mut batch.writes {
                if let CaptureWrite::CloseRun { reason: end, .. } = write {
                    *end = reason;
                }
            }
        }
    }
    fn submit(&mut self, parts: CaptureParts, at: Timestamp) -> Result<(), RunCaptureLoopError> {
        let result = self.writer.accept(parts, at);
        self.main.send(MainCommand::Persistence(result.state()))?;
        self.notify_database()?;
        self.feedback(Feedback::Events(result.feedback))
    }
}

fn browser_observation(input: crate::ipc::browser::BrowserInput) -> ObservedEvent {
    match input {
        crate::ipc::browser::BrowserInput::State {
            stream_id,
            key,
            at,
            state,
        } => ObservedEvent {
            at,
            event: CaptureEvent::BrowserState {
                stream: browser_stream_ref(stream_id, key.browser),
                snapshot: browser_snapshot(state),
            },
        },
        crate::ipc::browser::BrowserInput::StreamClosed(closed) => ObservedEvent {
            at: closed.at,
            event: CaptureEvent::BrowserStreamClosed {
                stream: browser_stream_ref(closed.stream_id, closed.key.browser),
            },
        },
    }
}

fn browser_stream_ref(
    stream_id: crate::store::browser::BrowserStreamRowId,
    kind: quartz_protocol::browser::BrowserKind,
) -> BrowserStreamRef {
    BrowserStreamRef {
        id: BrowserStreamKey::new(stream_id.get()),
        family: browser_family(kind),
    }
}

const fn browser_family(kind: quartz_protocol::browser::BrowserKind) -> BrowserFamily {
    match kind {
        quartz_protocol::browser::BrowserKind::Chrome => BrowserFamily::Chrome,
        quartz_protocol::browser::BrowserKind::Edge => BrowserFamily::Edge,
        quartz_protocol::browser::BrowserKind::Firefox => BrowserFamily::Firefox,
    }
}

fn browser_snapshot(state: quartz_protocol::browser::BrowserStateRequest) -> BrowserSnapshot {
    let focus = match state.focused {
        quartz_protocol::browser::BrowserFocus::Focused => BrowserFocus::Focused,
        quartz_protocol::browser::BrowserFocus::Unfocused => BrowserFocus::Unfocused,
    };
    let window_id = state.window.map(|window| window.id);
    let window_state = state.window.map(|window| match window.state {
        quartz_protocol::browser::BrowserWindowState::Normal => BrowserWindowState::Normal,
        quartz_protocol::browser::BrowserWindowState::Maximized => BrowserWindowState::Maximized,
        quartz_protocol::browser::BrowserWindowState::Minimized => BrowserWindowState::Minimized,
        quartz_protocol::browser::BrowserWindowState::Fullscreen => BrowserWindowState::Fullscreen,
    });
    let tab = state.tab.map(|tab| {
        let title = match tab.title_status {
            quartz_protocol::browser::BrowserTitleStatus::Truncated => Title::truncated(&tab.title),
            quartz_protocol::browser::BrowserTitleStatus::Ok
            | quartz_protocol::browser::BrowserTitleStatus::Empty => Title::readable(&tab.title),
        };
        let audible = match tab.audible {
            quartz_protocol::browser::BrowserAudible::Audible => BrowserAudible::Audible,
            quartz_protocol::browser::BrowserAudible::Silent => BrowserAudible::Silent,
        };
        BrowserTab {
            id: tab.id,
            domain: tab.domain,
            title,
            audible,
        }
    });
    BrowserSnapshot {
        focus,
        window_id,
        window_state,
        tab,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::app::{CONTROL_CAPACITY, CaptureSender};
    use crate::core::sources::ReadClockError;
    use crate::persistence::PersistenceState;
    use crossbeam_channel::bounded;
    use quartz_domain::capture::*;
    use quartz_domain::rules::registry::{RegistryState, RuleRegistry};
    use std::{thread, time::Duration};

    struct TestClock(Timestamp);
    impl ClockReader for TestClock {
        fn read(&self) -> Result<Timestamp, ReadClockError> {
            Ok(self.0)
        }
    }

    fn at(millis: u64) -> Timestamp {
        Timestamp {
            utc: UtcInstant::try_from(i64::try_from(millis).expect("test time")).expect("UTC"),
            mono: MonoInstant::from_millis(millis),
        }
    }
    #[test]
    fn browser_wire_snapshots_preserve_shared_extension_contract_in_capture() {
        let wire: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../quartz-protocol/tests/fixtures/browser_contract.json"
        ))
        .expect("shared browser contract");
        for vector in wire["cases"].as_array().expect("browser cases") {
            let state: quartz_protocol::browser::BrowserStateRequest =
                serde_json::from_value(vector["expected"].clone()).expect("decode extension state");
            let snapshot = browser_snapshot(state);
            let window = snapshot.window_id.map(|id| {
                serde_json::json!({
                    "id": id,
                    "state": match snapshot.window_state.expect("window state") {
                        BrowserWindowState::Normal => "normal",
                        BrowserWindowState::Maximized => "maximized",
                        BrowserWindowState::Minimized => "minimized",
                        BrowserWindowState::Fullscreen => "fullscreen",
                    },
                })
            });
            let tab = snapshot.tab.map(|tab| {
                serde_json::json!({
                    "id": tab.id,
                    "domain": tab.domain,
                    "title": tab.title.text(),
                    "title_status": match tab.title.status() {
                        TitleStatus::Ok => "ok",
                        TitleStatus::Empty => "empty",
                        TitleStatus::Truncated => "truncated",
                        status => panic!("unexpected browser title status: {status:?}"),
                    },
                    "audible": tab.audible == BrowserAudible::Audible,
                })
            });
            let actual = serde_json::json!({
                "focused": snapshot.focus == BrowserFocus::Focused,
                "window": window,
                "tab": tab,
            });
            assert_eq!(
                actual, vector["expected"],
                "browser case {}",
                vector["name"]
            );
        }
    }

    #[test]
    fn main_queue_overload_discards_stale_events_and_keeps_exact_gap_until_review() {
        let run = RunId::new(1);
        let mut started = CaptureCore::start(run, at(0)).expect("core");
        let rules = RuleRegistry::from_state(RegistryState::default())
            .expect("rules")
            .snapshots();
        for event in [
            CaptureEvent::Session(SessionStatus::Ready(Default::default())),
            CaptureEvent::Foreground {
                source: ObservationSource::Review,
                foreground: Foreground::None(NoForegroundReason::Empty),
            },
        ] {
            // Seed the core's trusted foreground state; this test examines later overload writes.
            let _ = started
                .core
                .step(CaptureInput {
                    at: at(10),
                    rules: rules.load(),
                    event,
                })
                .expect("trusted foreground");
        }
        let (sender, observed) = bounded(limits::MAIN_QUEUE_CAPACITY);
        let overloaded = Arc::new(AtomicBool::new(false));
        let ingress = CaptureSender {
            life: Default::default(),
            sender,
            overloaded: Arc::clone(&overloaded),
        };
        let (done, completion) = bounded(CONTROL_CAPACITY);
        let producer = thread::spawn(move || {
            for _ in 0..=limits::MAIN_QUEUE_CAPACITY {
                ingress
                    .observe(ObservedEvent {
                        at: at(20),
                        event: CaptureEvent::Wake,
                    })
                    .expect("nonblocking observation");
            }
            done.send(()).expect("producer completion");
        });
        completion
            .recv_timeout(Duration::from_secs(2))
            .expect("full queue cannot block the main thread");
        producer.join().expect("producer");
        assert_eq!(observed.len(), limits::MAIN_QUEUE_CAPACITY);
        assert!(overloaded.load(Ordering::Acquire));
        let (_feedback, replies) = bounded(CONTROL_CAPACITY);
        let (_shutdown, stop) = bounded(CONTROL_CAPACITY);
        let (database, _writes) = bounded(CONTROL_CAPACITY);
        let channel = crate::core::app::MainChannel::new(limits::MAIN_QUEUE_CAPACITY);
        let main = channel.sender;
        let commands = channel.receiver;
        let mut capture = CaptureLoop {
            deadlines: Default::default(),
            deadline_requests: super::super::deadlines::DeadlinePublisher::channel().0,
            committed_sequence: 0,
            monitor: crossbeam_channel::never(),
            monitor_plan: None,
            task_monitor: None,
            pending_control: None,
            discard_remaining: 0,
            core: started.core,
            run,
            at: at(10),
            snapshots: rules.clone(),
            observed,
            replies,
            stop,
            database,
            writer: WriteQueue::new(),
            main: MainPort {
                sender: main,
                wake: Arc::new(|| {}),
            },
            overloaded,
            clock: Arc::new(TestClock(at(30))),
        };
        assert_eq!(capture.capture_barrier().run, run);
        capture
            .observe(
                capture.observed.recv().expect("first stale event"),
                &mut super::super::tests::FakeResolver,
            )
            .expect("consume overload");
        assert!(
            capture.observed.is_empty(),
            "queued events lose trust together"
        );
        assert!(!capture.overloaded.load(Ordering::Acquire));
        assert_eq!(
            capture.core.state(),
            CaptureState::Gap(GapReason::EventOverload)
        );
        let commands: Vec<_> = commands.try_iter().collect();
        assert!(commands.iter().any(|command| matches!(
            command,
            MainCommand::Effect(CaptureEffect::ReviewForeground)
        )));
        assert_eq!(
            commands
                .iter()
                .filter(|command| matches!(
                    command,
                    MainCommand::CaptureSnapshot {
                        state: CaptureState::Gap(GapReason::EventOverload),
                        ..
                    }
                ))
                .count(),
            1,
            "one main-thread snapshot per state change"
        );
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                MainCommand::Effect(CaptureEffect::StateChanged(_))
            )),
            "state changes use CaptureSnapshot exclusively"
        );
        let review = capture
            .core
            .step(CaptureInput {
                at: at(30),
                rules: rules.load(),
                event: CaptureEvent::Foreground {
                    source: ObservationSource::Review,
                    foreground: Foreground::None(NoForegroundReason::Empty),
                },
            })
            .expect("fresh foreground review");
        assert!(review.writes.iter().any(|write| matches!(write,
            CaptureWrite::RecordGap(gap)
                if gap.reason == GapReason::EventOverload
                    // The overload checkpoint already settled the gap through at(20).
                    && gap.range == TimeRange { start: at(20), end: at(30) }
        )));
        assert!(review.writes.iter().any(|write| matches!(write,
            CaptureWrite::OpenInterval(row) if row.start == at(30)
        )));
    }
    #[test]
    fn capture_loop_continues_after_command_overflow_with_database_wakeup_channel_full() {
        const CAPTURE_PROGRESS_WAIT: Duration = Duration::from_secs(2);
        let discarded_deadline = at(3);
        let fresh_deadline = at(4);
        let run = RunId::new(1);
        let mut started = CaptureCore::start(run, at(0)).expect("core");
        let extra = limits::WRITE_QUEUE_CAPACITY - started.step.writes.len();
        started.step.writes.extend(vec![
            CaptureWrite::RetireWindow {
                instance: WindowId::from_persisted(99),
                at: at(0)
            };
            extra
        ]);
        let (sender, observed) = bounded(limits::MAIN_QUEUE_CAPACITY);
        let (feedback, replies) = bounded(CONTROL_CAPACITY);
        let (shutdown, stop) = bounded(CONTROL_CAPACITY);
        // Keep this receiver alive without reading it, like a database busy with SQLite.
        let (database, busy_database) = bounded(CONTROL_CAPACITY);
        let channel = crate::core::app::MainChannel::new(limits::MAIN_QUEUE_CAPACITY);
        let main = channel.sender;
        let published = channel.receiver;
        let (reported, commands) = bounded(limits::MAIN_QUEUE_CAPACITY);
        let before_discard = sender.clone();
        let rules = RuleRegistry::from_state(RegistryState::default())
            .expect("rules")
            .snapshots();
        let mut capture = CaptureLoop {
            deadlines: Default::default(),
            deadline_requests: super::super::deadlines::DeadlinePublisher::channel().0,
            committed_sequence: 0,
            monitor: crossbeam_channel::never(),
            monitor_plan: None,
            task_monitor: None,
            pending_control: None,
            discard_remaining: 0,
            core: started.core,
            run,
            at: at(0),
            snapshots: rules,
            observed,
            replies,
            stop,
            database,
            writer: WriteQueue::new(),
            main: MainPort {
                sender: main,
                wake: Arc::new(move || {
                    let command = published.try_recv().expect("published main command");
                    if matches!(
                        &command,
                        MainCommand::CaptureSnapshot {
                            state: CaptureState::Gap(GapReason::WriteQueueOverload),
                            ..
                        }
                    ) {
                        // A fast main-thread response to Gap still precedes queue cleanup.
                        before_discard
                            .send(Observation::Event(ObservedEvent {
                                at: at(2),
                                event: CaptureEvent::RegisterDeadline {
                                    owner: SchedulerKind::Midnight,
                                    deadline: Deadline::Utc(discarded_deadline.utc),
                                },
                            }))
                            .expect("observation before queue cleanup");
                    }
                    if matches!(
                        &command,
                        MainCommand::Effect(CaptureEffect::DiscardQueuedObservations)
                    ) {
                        assert!(
                            before_discard.is_empty(),
                            "cleanup discards the response queued after Gap"
                        );
                    }
                    reported.send(command).expect("main-thread observation");
                }),
            },
            overloaded: Arc::new(AtomicBool::new(false)),
            clock: Arc::new(TestClock(at(0))),
        };
        let (finished, completion) = bounded(CONTROL_CAPACITY);
        let worker = thread::spawn(move || {
            let result = capture
                .initialize(
                    started.step,
                    CaptureStartup {
                        next_run: run,
                        last_segment: None,
                        deadlines: Vec::new(),
                        policies: Vec::new(),
                    },
                )
                .and_then(|()| capture.run(super::super::tests::create_foreground()));
            finished.send(result).expect("capture result");
        });
        sender
            .send(Observation::Event(ObservedEvent {
                at: at(0),
                event: CaptureEvent::Session(SessionStatus::Ready(Default::default())),
            }))
            .expect("session");
        sender
            .send(Observation::Event(ObservedEvent {
                at: at(1),
                event: CaptureEvent::Foreground {
                    source: ObservationSource::Review,
                    foreground: Foreground::None(NoForegroundReason::Empty),
                },
            }))
            .expect("overflow boundary");
        let overflow_deadline = Instant::now() + CAPTURE_PROGRESS_WAIT;
        loop {
            if let MainCommand::CaptureSnapshot {
                state: CaptureState::Gap(reason),
                ..
            } = commands
                .recv_deadline(overflow_deadline)
                .expect("overflow completes without a database wait")
            {
                assert_eq!(reason, GapReason::WriteQueueOverload);
                break;
            }
        }
        let cleanup_deadline = Instant::now() + CAPTURE_PROGRESS_WAIT;
        loop {
            if let MainCommand::Effect(CaptureEffect::DiscardQueuedObservations) = commands
                .recv_deadline(cleanup_deadline)
                .expect("overflow finishes discarding queued observations")
            {
                break;
            }
        }
        assert_eq!(busy_database.len(), CONTROL_CAPACITY);
        sender
            .send(Observation::Event(ObservedEvent {
                at: at(2),
                event: CaptureEvent::RegisterDeadline {
                    owner: SchedulerKind::Midnight,
                    deadline: Deadline::Utc(fresh_deadline.utc),
                },
            }))
            .expect("fresh work after discarded observations");
        let processing_deadline = Instant::now() + CAPTURE_PROGRESS_WAIT;
        loop {
            if let MainCommand::Effect(CaptureEffect::ScheduleTimer(Timer::Arm(timer_at))) =
                commands.recv_deadline(processing_deadline).expect(
                    "capture registers fresh work while the database wakeup channel is full",
                )
            {
                assert_ne!(
                    timer_at, discarded_deadline.mono,
                    "the pre-cleanup observation was discarded"
                );
                if timer_at == fresh_deadline.mono {
                    break;
                }
            }
        }
        loop {
            if let MainCommand::Persistence(PersistenceState::Buffered { commands }) = commands
                .recv_deadline(processing_deadline)
                .expect("fresh deadline write is buffered without a database-capacity wait")
            {
                assert!(
                    commands >= 1,
                    "the fresh registration adds a buffered write"
                );
                break;
            }
        }
        assert_eq!(busy_database.len(), CONTROL_CAPACITY);
        shutdown
            .send(Shutdown::new(at(3), RunEndReason::Shutdown))
            .expect("shutdown");
        feedback
            .send(Feedback::Ended)
            .expect("scripted database completion");
        completion
            .recv_timeout(CAPTURE_PROGRESS_WAIT)
            .expect("capture exits without a database-capacity wait")
            .expect("capture result");
        worker.join().expect("capture worker");
    }
    #[test]
    fn overload_cleanup_preserves_admitted_controls_in_order_and_publishes_stopped_updates() {
        use crate::ipc::{TimedCommand, TimedDeadline};
        let run = RunId::new(1);
        let started = CaptureCore::start(run, at(0)).expect("core");
        let rules = RuleRegistry::from_state(RegistryState::default())
            .expect("rules")
            .snapshots();
        let (sender, observed) = bounded(limits::MAIN_QUEUE_CAPACITY);
        let overloaded = Arc::new(AtomicBool::new(false));
        let ingress = CaptureSender {
            life: Default::default(),
            sender,
            overloaded: overloaded.clone(),
        };
        let port = ingress.timed_port(
            Arc::new(TestClock(at(10))),
            crate::query::calendar::DayStartOffset::MIDNIGHT,
        );
        port.call(TimedCommand::Pause(TimedDeadline::UtcMillis(100)))
            .expect("pause admitted");
        port.call(TimedCommand::Resume).expect("resume admitted");
        port.call(TimedCommand::EnablePrivacy(TimedDeadline::UtcMillis(200)))
            .expect("private admitted");
        let (_feedback, replies) = bounded(CONTROL_CAPACITY);
        let (_shutdown, stop) = bounded(CONTROL_CAPACITY);
        let (database, _writes) = bounded(CONTROL_CAPACITY);
        let channel = crate::core::app::MainChannel::new(limits::MAIN_QUEUE_CAPACITY);
        let main = channel.sender;
        let commands = channel.receiver;
        let mut capture = CaptureLoop {
            deadlines: Default::default(),
            deadline_requests: super::super::deadlines::DeadlinePublisher::channel().0,
            committed_sequence: 0,
            monitor: crossbeam_channel::never(),
            monitor_plan: None,
            task_monitor: None,
            core: started.core,
            run,
            at: at(20),
            snapshots: rules,
            observed,
            pending_control: None,
            discard_remaining: 0,
            replies,
            stop,
            database,
            writer: WriteQueue::new(),
            main: MainPort {
                sender: main,
                wake: Arc::new(|| {}),
            },
            overloaded: overloaded.clone(),
            clock: Arc::new(TestClock(at(20))),
        };
        overloaded.store(true, Ordering::Release);
        capture
            .observe(
                capture.observed.try_recv().expect("first admitted command"),
                &mut super::super::tests::FakeResolver,
            )
            .expect("overload");
        assert!(capture.pending_control.is_some());
        assert_eq!(capture.observed.len(), 2);
        // A second overload must retain the first command ahead of the remaining controls.
        overloaded.store(true, Ordering::Release);
        let CaptureWork::Observation(observation) = capture.next_work().expect("pending pause")
        else {
            panic!("expected pending control")
        };
        capture
            .observe(observation, &mut super::super::tests::FakeResolver)
            .expect("second overload");
        assert!(capture.pending_control.is_some());
        assert_eq!(capture.observed.len(), 2);
        let mut applied_policies = Vec::new();
        for _ in 0..3 {
            let CaptureWork::Observation(observation) =
                capture.next_work().expect("retained control")
            else {
                panic!("expected retained control")
            };
            capture
                .observe(observation, &mut super::super::tests::FakeResolver)
                .expect("apply retained control at current time");
            applied_policies.push(capture.core.published_timed_policies());
        }
        let policies = capture.core.published_timed_policies();
        assert_eq!(policies.pause_until_utc_ms, None);
        assert_eq!(
            policies
                .privacy_mode
                .expect("privacy retained")
                .until_utc_ms,
            200
        );
        assert!(capture.pending_control.is_none());
        let snapshots: Vec<_> = commands
            .try_iter()
            .filter_map(|command| match command {
                MainCommand::CaptureSnapshot { timed, .. } => Some(timed),
                _ => None,
            })
            .collect();
        assert!(
            applied_policies
                .iter()
                .any(|snapshot| snapshot.pause_until_utc_ms == Some(100))
        );
        assert_eq!(
            snapshots,
            [policies],
            "the main thread receives the latest replaceable state"
        );
    }
    #[test]
    fn cross_producer_observations_and_shutdown_use_the_accepted_boundary() {
        let run = RunId::new(1);
        let started = CaptureCore::start(run, at(0)).expect("core");
        let rules = RuleRegistry::from_state(RegistryState::default())
            .expect("rules")
            .snapshots();
        let (sender, observed) = bounded(limits::MAIN_QUEUE_CAPACITY);
        let (feedback, replies) = bounded(CONTROL_CAPACITY);
        let (_shutdown, stop) = bounded(CONTROL_CAPACITY);
        let (database, _writes) = bounded(CONTROL_CAPACITY);
        let channel = crate::core::app::MainChannel::new(limits::MAIN_QUEUE_CAPACITY);
        let main = channel.sender;
        let _commands = channel.receiver;
        let mut capture = CaptureLoop {
            deadlines: Default::default(),
            deadline_requests: super::super::deadlines::DeadlinePublisher::channel().0,
            committed_sequence: 0,
            monitor: crossbeam_channel::never(),
            monitor_plan: None,
            task_monitor: None,
            core: started.core,
            run,
            at: at(0),
            snapshots: rules,
            observed,
            pending_control: None,
            discard_remaining: 0,
            replies,
            stop,
            database,
            writer: WriteQueue::new(),
            main: MainPort {
                sender: main,
                wake: Arc::new(|| {}),
            },
            overloaded: Arc::new(AtomicBool::new(false)),
            clock: Arc::new(TestClock(at(30))),
        };
        let mut resolver = super::super::tests::FakeResolver;
        capture
            .step(
                ObservedEvent {
                    at: at(20),
                    event: CaptureEvent::Wake,
                },
                Settlement::Deferred,
            )
            .expect("newer producer");
        capture
            .feedback(Feedback::RulesChanged)
            .expect("database feedback");
        capture
            .observe(
                Observation::Event(ObservedEvent {
                    at: at(10),
                    event: CaptureEvent::Session(SessionStatus::Ready(Default::default())),
                }),
                &mut resolver,
            )
            .expect("late session producer");
        capture
            .observe(
                Observation::Foreground(crate::core::foreground::Snapshot {
                    at: at(15),
                    read_at: at(15),
                    event_time_ms: None,
                    source: ObservationSource::Review,
                    kind: EventKind::Foreground,
                    window: WindowHandle::new(0),
                    title: Title::readable(""),
                    desktop: crate::core::foreground::Desktop::Observable,
                }),
                &mut resolver,
            )
            .expect("late foreground producer");
        assert_eq!(capture.at, at(20));
        sender
            .send(Observation::Event(ObservedEvent {
                at: at(30),
                event: CaptureEvent::Wake,
            }))
            .expect("queued observation newer than shutdown");
        sender
            .send(Observation::Event(ObservedEvent {
                at: at(25),
                event: CaptureEvent::Wake,
            }))
            .expect("queued late observation");
        feedback
            .send(Feedback::Ended)
            .expect("scripted database completion");
        capture
            .shutdown(Shutdown::new(at(22), RunEndReason::Shutdown), &mut resolver)
            .expect("drain observations and clamp sampled shutdown");
        assert_eq!(capture.at, at(30));
        assert_eq!(capture.core.state(), CaptureState::Ended);
        assert_eq!(
            capture.writer.shutdown().expect("final settlement").at,
            at(30)
        );
    }

    #[test]
    fn browser_state_and_stream_closed_step_core_in_arrival_order() {
        use crate::ipc::browser::{
            BrowserInput, BrowserStreamClosed, BrowserStreamKey as WireStreamKey,
        };
        use crate::store::browser::BrowserStreamRowId;
        use quartz_protocol as wire;

        let run = RunId::new(1);
        let started = CaptureCore::start(run, at(0)).expect("core");
        let rules = RuleRegistry::from_state(RegistryState::default())
            .expect("rules")
            .snapshots();
        let (_sender, observed) = bounded(limits::MAIN_QUEUE_CAPACITY);
        let (_feedback, replies) = bounded(CONTROL_CAPACITY);
        let (_shutdown, stop) = bounded(CONTROL_CAPACITY);
        let (database, _writes) = bounded(CONTROL_CAPACITY);
        let channel = crate::core::app::MainChannel::new(limits::MAIN_QUEUE_CAPACITY);
        let _commands = channel.receiver;
        let mut capture = CaptureLoop {
            deadlines: Default::default(),
            deadline_requests: super::super::deadlines::DeadlinePublisher::channel().0,
            committed_sequence: 0,
            monitor: crossbeam_channel::never(),
            monitor_plan: None,
            task_monitor: None,
            core: started.core,
            run,
            at: at(0),
            snapshots: rules,
            observed,
            pending_control: None,
            discard_remaining: 0,
            replies,
            stop,
            database,
            writer: WriteQueue::new(),
            main: MainPort {
                sender: channel.sender,
                wake: Arc::new(|| {}),
            },
            overloaded: Arc::new(AtomicBool::new(false)),
            clock: Arc::new(TestClock(at(10))),
        };
        let key = WireStreamKey {
            browser: wire::browser::BrowserKind::Chrome,
            profile_instance_id: "a286737e-3855-43cb-98ee-c366344372d0"
                .parse::<wire::Uuid>()
                .expect("uuid"),
        };
        let stream_id = BrowserStreamRowId::new(7);
        let mut resolver = super::super::tests::FakeResolver;

        capture
            .observe(
                Observation::Event(ObservedEvent {
                    at: at(0),
                    event: CaptureEvent::Session(SessionStatus::Ready(Default::default())),
                }),
                &mut resolver,
            )
            .expect("session ready");

        capture
            .observe(
                Observation::Browser(BrowserInput::State {
                    stream_id,
                    key: key.clone(),
                    at: at(10),
                    state: wire::browser::BrowserStateRequest {
                        focused: wire::browser::BrowserFocus::Focused,
                        window: Some(wire::browser::BrowserWindow {
                            id: 1,
                            state: wire::browser::BrowserWindowState::Normal,
                        }),
                        tab: Some(wire::browser::BrowserTab {
                            id: 10,
                            domain: Some("other.example".to_owned()),
                            title: "Unrelated Tab".to_owned(),
                            title_status: wire::browser::BrowserTitleStatus::Ok,
                            audible: wire::browser::BrowserAudible::Silent,
                        }),
                    },
                }),
                &mut resolver,
            )
            .expect("initial browser state");
        assert_eq!(capture.at, at(10));

        capture
            .observe(
                Observation::Event(ObservedEvent {
                    at: at(20),
                    event: CaptureEvent::Foreground {
                        source: ObservationSource::Review,
                        foreground: Foreground::Window {
                            facts: Box::new(WindowFacts {
                                handle: WindowHandle::new(1),
                                process: ProcessId::new(42),
                                process_created_utc: Some(at(0).utc),
                                class: "Chrome_WidgetWin_1".into(),
                                app: AppIdentity::Exe(
                                    "c:\\program files\\google\\chrome\\application\\chrome.exe"
                                        .into(),
                                ),
                                metadata_source: MetadataSource::Process,
                                exe_name: Some("chrome.exe".into()),
                                display_name: "Google Chrome".into(),
                                title: Title::readable("Rust Docs - Google Chrome"),
                            }),
                            privacy: PrivacyContext::default(),
                        },
                    },
                }),
                &mut resolver,
            )
            .expect("chrome foreground");
        assert_eq!(
            capture
                .core
                .foreground_view()
                .expect("tracking chrome")
                .title,
            None,
            "connected unlinked browser hides foreground title"
        );

        let matching_state = wire::browser::BrowserStateRequest {
            focused: wire::browser::BrowserFocus::Focused,
            window: Some(wire::browser::BrowserWindow {
                id: 1,
                state: wire::browser::BrowserWindowState::Maximized,
            }),
            tab: Some(wire::browser::BrowserTab {
                id: 11,
                domain: Some("docs.rs".to_owned()),
                title: "Rust Docs".to_owned(),
                title_status: wire::browser::BrowserTitleStatus::Truncated,
                audible: wire::browser::BrowserAudible::Audible,
            }),
        };
        let converted = browser_snapshot(matching_state.clone());
        let tab = converted.tab.expect("converted tab");
        assert_eq!(tab.title.status(), TitleStatus::Truncated);
        assert_eq!(tab.title.text(), Some("Rust Docs"));
        assert_eq!(tab.audible, BrowserAudible::Audible);
        assert_eq!(converted.window_id, Some(1));
        assert_eq!(converted.window_state, Some(BrowserWindowState::Maximized));

        capture
            .observe(
                Observation::Browser(BrowserInput::State {
                    stream_id,
                    key: key.clone(),
                    at: at(30),
                    state: matching_state,
                }),
                &mut resolver,
            )
            .expect("matching browser state links foreground");
        assert_eq!(capture.at, at(30));
        assert_eq!(
            capture
                .core
                .foreground_view()
                .expect("linked tracking")
                .title
                .as_deref(),
            Some("Rust Docs - Google Chrome")
        );

        capture
            .observe(
                Observation::Browser(BrowserInput::StreamClosed(BrowserStreamClosed {
                    stream_id,
                    key,
                    at: at(40),
                })),
                &mut resolver,
            )
            .expect("stream closed steps core");
        assert_eq!(capture.at, at(40));
    }
}
