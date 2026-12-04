//! Owns self-regulation monitoring and the shared capture/protocol timer target.

use super::RunCaptureLoopError;
use crate::core::app::{
    MainCommand, MainPort, MonitorPlan,
    deadlines::{AppDeadlines, DeadlineKey, DeadlinePublisher},
    selfreg::{CaptureBarrier, monitor::Monitor},
};
use quartz_domain::capture::{CaptureCore, CaptureEffect, Deadline, Timer, Timestamp};

pub(in crate::core::app) struct CaptureSchedule {
    deadlines: AppDeadlines,
    requests: DeadlinePublisher,
    plan_version: Option<i64>,
    monitor: Option<Monitor>,
}

impl CaptureSchedule {
    pub(in crate::core::app) fn new(requests: DeadlinePublisher) -> Self {
        Self {
            deadlines: AppDeadlines::default(),
            requests,
            plan_version: None,
            monitor: None,
        }
    }

    pub(super) fn accepts(&self, plan: &MonitorPlan) -> bool {
        self.plan_version
            .is_none_or(|previous| plan.version >= previous)
    }

    pub(super) fn configure(
        &mut self,
        mut plan: MonitorPlan,
        now: Timestamp,
        core: &CaptureCore,
        barrier: CaptureBarrier,
        main: &MainPort,
    ) -> Result<(), RunCaptureLoopError> {
        self.deadlines
            .replace_protocol(plan.deadlines)
            .map_err(|source| RunCaptureLoopError::Deadline { source })?;
        match plan.monitoring.take() {
            Some(plan) => match &mut self.monitor {
                Some(monitor) => monitor.configure(plan, &mut self.deadlines),
                None => self.monitor = Some(Monitor::new(plan, &mut self.deadlines)),
            },
            None => {
                if let Some(monitor) = self.monitor.take() {
                    monitor.stop(&mut self.deadlines);
                }
            }
        }
        self.plan_version = plan.snapshot.is_some().then_some(plan.version);
        self.observe(core, now, barrier)?;
        self.protocol_turn(now, main)
    }

    pub(super) fn after_capture(
        &mut self,
        now: Timestamp,
        core: &CaptureCore,
        barrier: CaptureBarrier,
        monitor_changed: bool,
        main: &MainPort,
    ) -> Result<(), RunCaptureLoopError> {
        if monitor_changed {
            self.observe(core, now, barrier)?;
        }
        if self.plan_version.is_some() {
            self.protocol_turn(now, main)?;
        }
        Ok(())
    }

    pub(super) fn capture_timer(
        &mut self,
        timer: Timer,
        now: Timestamp,
        main: &MainPort,
    ) -> Result<(), RunCaptureLoopError> {
        match timer {
            Timer::Arm(at) => self
                .deadlines
                .register(DeadlineKey::CaptureWake, Deadline::Mono(at)),
            Timer::Cancel => self.deadlines.cancel(DeadlineKey::CaptureWake),
        }
        self.schedule_timer(now, main)
    }

    fn schedule_timer(&self, now: Timestamp, main: &MainPort) -> Result<(), RunCaptureLoopError> {
        let next = self
            .deadlines
            .next(now)
            .map_err(|source| RunCaptureLoopError::Deadline { source })?;
        let timer = next.map_or(Timer::Cancel, Timer::Arm);
        main.send(MainCommand::Effect(CaptureEffect::ScheduleTimer(timer)))?;
        Ok(())
    }

    fn protocol_turn(
        &mut self,
        now: Timestamp,
        main: &MainPort,
    ) -> Result<(), RunCaptureLoopError> {
        let due = self.deadlines.protocol_due(now);
        if !due.is_empty() {
            self.requests
                .publish(due)
                .map_err(|source| RunCaptureLoopError::ProtocolDeadline { source })?;
        }
        self.schedule_timer(now, main)
    }

    fn observe(
        &mut self,
        core: &CaptureCore,
        now: Timestamp,
        barrier: CaptureBarrier,
    ) -> Result<(), RunCaptureLoopError> {
        if let Some(monitor) = &mut self.monitor
            && monitor.is_active()
        {
            let due = monitor
                .observe(core.monitoring_input(), now, barrier, &mut self.deadlines)
                .map_err(|source| RunCaptureLoopError::Deadline { source })?;
            if !due.is_empty() {
                self.requests
                    .publish(due)
                    .map_err(|source| RunCaptureLoopError::ProtocolDeadline { source })?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::app::{
        MainChannel,
        deadlines::{DeadlineOccurrence, ProtocolDeadline},
        selfreg,
    };
    use quartz_domain::{
        capture::{MonoInstant, RunId, UtcInstant},
        selfreg::signal::UtcMillis,
    };
    use quartz_protocol::selfreg::ChainId;
    use std::sync::Arc;

    fn at(millis: u64) -> Timestamp {
        Timestamp {
            utc: UtcInstant::try_from(i64::try_from(millis).expect("test time")).expect("UTC"),
            mono: MonoInstant::from_millis(millis),
        }
    }

    fn plan(version: i64) -> MonitorPlan {
        MonitorPlan {
            version,
            snapshot: Some(Arc::new(selfreg::Snapshot::default())),
            monitoring: None,
            deadlines: Vec::new(),
        }
    }

    fn task_deadline() -> ProtocolDeadline {
        ProtocolDeadline::new(
            ChainId(1),
            "00000000-0000-0000-0000-000000000001"
                .parse()
                .expect("object"),
            0,
            UtcMillis::new(10),
            DeadlineOccurrence::Task {
                started_by: "00000000-0000-0000-0000-000000000002"
                    .parse()
                    .expect("request"),
            },
        )
    }

    #[test]
    fn protocol_deadline_shares_capture_timer_and_is_delivered_once() {
        let (publisher, requests) = DeadlinePublisher::channel();
        let mut schedule = CaptureSchedule::new(publisher);
        let channel = MainChannel::new(8);
        let main = MainPort {
            sender: channel.sender,
            wake: Arc::new(|| {}),
        };
        let run = RunId::new(1);
        let core = CaptureCore::start(run, at(0)).expect("capture").core;
        let barrier = CaptureBarrier { run, sequence: 7 };
        schedule
            .capture_timer(Timer::Arm(at(20).mono), at(0), &main)
            .expect("capture timer");
        assert!(matches!(channel.receiver.try_recv().expect("capture wake"),
            MainCommand::Effect(CaptureEffect::ScheduleTimer(Timer::Arm(deadline))) if deadline == at(20).mono));
        let deadline = task_deadline();
        let mut enabled = plan(2);
        enabled.deadlines.push(deadline.clone());
        schedule
            .configure(enabled, at(0), &core, barrier, &main)
            .expect("plan");
        assert!(
            matches!(channel.receiver.try_recv().expect("protocol wake"),
            MainCommand::Effect(CaptureEffect::ScheduleTimer(Timer::Arm(target))) if target == at(10).mono)
        );
        assert!(!schedule.accepts(&plan(1)));
        assert!(schedule.accepts(&plan(2)));
        schedule
            .after_capture(at(10), &core, barrier, true, &main)
            .expect("due");
        assert_eq!(requests.try_recv().expect("due request"), vec![deadline]);
        assert!(
            matches!(channel.receiver.try_recv().expect("remaining capture wake"),
            MainCommand::Effect(CaptureEffect::ScheduleTimer(Timer::Arm(target))) if target == at(20).mono)
        );
        schedule
            .after_capture(at(10), &core, barrier, true, &main)
            .expect("repeat turn");
        assert!(requests.is_empty());
    }

    #[test]
    fn disabling_protocol_cancels_its_deadlines_and_retains_capture_wake() {
        let (publisher, requests) = DeadlinePublisher::channel();
        let mut schedule = CaptureSchedule::new(publisher);
        let channel = MainChannel::new(8);
        let main = MainPort {
            sender: channel.sender,
            wake: Arc::new(|| {}),
        };
        let run = RunId::new(1);
        let core = CaptureCore::start(run, at(0)).expect("capture").core;
        let barrier = CaptureBarrier { run, sequence: 0 };
        schedule
            .capture_timer(Timer::Arm(at(20).mono), at(0), &main)
            .expect("capture timer");
        let mut enabled = plan(2);
        enabled.deadlines.push(task_deadline());
        schedule
            .configure(enabled, at(0), &core, barrier, &main)
            .expect("enable");
        let mut disabled = plan(3);
        disabled.snapshot = None;
        schedule
            .configure(disabled, at(0), &core, barrier, &main)
            .expect("disable");
        assert!(
            schedule.accepts(&plan(1)),
            "disabled plans release the version guard"
        );
        assert!(schedule.deadlines.protocol_due(at(10)).is_empty());
        assert_eq!(
            schedule.deadlines.next(at(0)).expect("capture wake"),
            Some(at(20).mono)
        );
        assert!(requests.is_empty());
    }
}
