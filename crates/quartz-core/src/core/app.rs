//! Core assembly, worker loops, and ordered shutdown through injected platform ports.

pub mod annotation;
pub mod browser_input;
mod capture_loop;
pub mod coordinator;
mod database;
mod deadlines;
mod main_queue;
pub use main_queue::MainReceiver;
use main_queue::{MainChannel, MainSender};
pub mod ports;
mod runtime;
pub mod selfreg;
use selfreg::port::{
    AdmittedSelfregAction, HotkeyStatus, MonitorPlan, MonitorPublisher, SelfregRequest,
};
pub use selfreg::port::{
    SELFREG_REQUEST_CAPACITY, SelfregAction, SelfregAdmissionError, SelfregIntent, SelfregPort,
    SelfregPublication, SelfregResponse,
};
#[cfg(test)]
mod tests;
mod timed;
mod workers;
use crate::persistence::PersistenceState;
use crate::rules::registry::{RegistryResult, RunRegistryCommandError};
use browser_input::{BrowserCapturePort, BrowserInput, BrowserStreamClosed};
use crossbeam_channel::{Receiver, Sender, TrySendError};
use quartz_domain::{
    capture::{CaptureEffect, CaptureEvent, CaptureState, RunEndReason, Timestamp},
    rules::registry::RegistryCommand,
};
pub use runtime::{
    CallPlatformPortError, CorePipe, CoreRuntime, DataDirectoryCoreLogExt, PipePorts,
    PlatformPorts, RuntimeExit, StartCoreError, StopCoreError,
};
use snafu::Snafu;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
#[cfg(any(test, feature = "test-support"))]
pub use workers::Workers;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) use workers::Workers;
pub use workers::{JoinWorkersError, RequestShutdownError, StartWorkersError};

/// Bounds final database settlement and worker joining, including SQLite's busy timeout.
const WORKER_COUNT: usize = 2;
const CONTROL_CAPACITY: usize = 1;
/// Bounds database and capture notifications waiting for the main thread.
const MAIN_NOTIFICATION_CAPACITY: usize = 1024;
pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(8);
/// Begin a pending transaction before the one-second commit limit (03 §4.2).
pub(super) const COMMIT_HEADROOM: Duration = Duration::from_millis(100);

#[derive(Debug)]
pub struct ObservedEvent {
    pub at: Timestamp,
    pub event: CaptureEvent,
}

#[derive(Debug)]
pub enum Observation {
    Event(ObservedEvent),
    Foreground(crate::core::foreground::Snapshot),
    Browser(BrowserInput),
}
impl From<ObservedEvent> for Observation {
    fn from(event: ObservedEvent) -> Self {
        Self::Event(event)
    }
}

#[derive(Debug)]
pub enum MainCommand {
    Selfreg(SelfregPublication),
    ClockChanged,
    DayOffsetChanged {
        offset: crate::query::calendar::DayStartOffset,
    },
    IdleAvailability(annotation::IdleAvailability),
    PolicyChanged,
    CaptureSnapshot {
        state: CaptureState,
        timed: quartz_protocol::timed::TimedPolicies,
        foreground: Option<quartz_domain::capture::ForegroundView>,
    },
    Effect(CaptureEffect),
    Persistence(PersistenceState),
    WriteCompleted {
        kind: coordinator::WriteKind,
        succeeded: bool,
    },
    Fatal(Worker),
}
#[derive(Debug, Clone, Copy)]
pub enum Worker {
    Capture,
    Database,
}
#[derive(Debug)]
enum DatabaseCommand {
    Drain,
    #[expect(dead_code, reason = "M4 rule editing over IPC")]
    Registry {
        command: Box<RegistryCommand>,
        reply: Sender<Result<RegistryResult, RunRegistryCommandError>>,
    },
}
#[derive(Debug)]
enum Feedback {
    Events(Vec<CaptureEvent>),
    RulesChanged,
    Ended,
}

#[derive(Debug)]
struct Shutdown {
    at: ShutdownTime,
    reason: RunEndReason,
    deadline: Instant,
}
#[derive(Debug)]
enum ShutdownTime {
    Sampled(Timestamp),
    LastObservation,
}
impl Shutdown {
    fn new(at: Timestamp, reason: RunEndReason) -> Self {
        Self {
            at: ShutdownTime::Sampled(at),
            reason,
            deadline: Instant::now() + SHUTDOWN_TIMEOUT,
        }
    }
}
impl std::fmt::Display for Worker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Capture => "capture",
            Self::Database => "database",
        })
    }
}

#[derive(Debug, Snafu)]
#[snafu(module)]
pub enum SendMainCommandError {
    #[snafu(display("main command queue is full"))]
    Full,
    #[snafu(display("main command receiver disconnected"))]
    Disconnected,
}
#[derive(Debug, Snafu)]
#[snafu(module)]
pub enum ObserveCaptureError {
    #[snafu(display("capture event receiver disconnected"))]
    Disconnected,
}
#[derive(Debug, Snafu)]
#[snafu(module)]
pub enum CloseCaptureError {
    #[snafu(display("could not request capture shutdown"))]
    Disconnected,
    #[snafu(display("worker completion channel disconnected"))]
    Receive {
        source: crossbeam_channel::RecvError,
    },
    #[snafu(display("capture shutdown exceeded its deadline"))]
    Deadline,
}
#[derive(Debug, Snafu)]
#[snafu(module)]
pub enum RunWorkerError {
    #[snafu(display("capture worker failed: {source}"))]
    Capture {
        source: Box<capture_loop::RunCaptureLoopError>,
    },
    #[snafu(display("database worker failed: {source}"))]
    Database {
        source: Box<database::RunDatabaseLoopError>,
    },
}

#[derive(Clone)]
pub(crate) struct MainPort {
    sender: MainSender,
    wake: Arc<dyn Fn() + Send + Sync>,
}
impl std::fmt::Debug for MainPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MainPort").finish_non_exhaustive()
    }
}
impl MainPort {
    fn send(&self, command: MainCommand) -> Result<(), SendMainCommandError> {
        self.sender.send(command)?;
        (self.wake)();
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct CaptureLife(Arc<AtomicBool>);
impl CaptureLife {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
#[derive(Debug, Clone)]
pub struct CaptureSender {
    #[cfg(any(test, feature = "test-support"))]
    pub life: CaptureLife,
    #[cfg(not(any(test, feature = "test-support")))]
    life: CaptureLife,
    #[cfg(any(test, feature = "test-support"))]
    pub sender: Sender<Observation>,
    #[cfg(not(any(test, feature = "test-support")))]
    sender: Sender<Observation>,
    #[cfg(any(test, feature = "test-support"))]
    pub overloaded: Arc<AtomicBool>,
    #[cfg(not(any(test, feature = "test-support")))]
    overloaded: Arc<AtomicBool>,
}
impl CaptureSender {
    pub fn stop(&self) {
        self.life.stop();
    }
    pub fn is_stopped(&self) -> bool {
        self.life.is_stopped()
    }

    pub fn observe(&self, observation: ObservedEvent) -> Result<(), ObserveCaptureError> {
        self.send(Observation::Event(observation))
    }
    fn admit(&self, observation: ObservedEvent) -> Result<(), quartz_protocol::ProtocolError> {
        if self.is_stopped() {
            return Err(quartz_protocol::ProtocolError::new(
                quartz_protocol::ErrorKind::Busy,
            ));
        }
        self.sender
            .try_send(Observation::Event(observation))
            .map_err(|error| {
                quartz_protocol::ProtocolError::new(match error {
                    TrySendError::Full(_) => quartz_protocol::ErrorKind::Busy,
                    TrySendError::Disconnected(_) => quartz_protocol::ErrorKind::Internal,
                })
            })
    }
    fn admit_browser(&self, input: BrowserInput) -> Result<(), quartz_protocol::ProtocolError> {
        if self.is_stopped() {
            return Err(quartz_protocol::ProtocolError::new(
                quartz_protocol::ErrorKind::Busy,
            ));
        }
        self.sender
            .try_send(Observation::Browser(input))
            .map_err(|error| {
                quartz_protocol::ProtocolError::new(match error {
                    TrySendError::Full(_) => quartz_protocol::ErrorKind::Busy,
                    TrySendError::Disconnected(_) => quartz_protocol::ErrorKind::Internal,
                })
            })
    }
    pub fn browser_port(
        &self,
        clock: Arc<dyn crate::core::sources::ClockReader>,
    ) -> BrowserCapturePort {
        let state_sender = self.clone();
        let state_clock = Arc::clone(&clock);
        let close_sender = self.clone();
        BrowserCapturePort::new(
            move |stream_id, key, state| {
                let at = state_clock.read().map_err(|error| {
                    tracing::warn!(%error, "could not sample browser state clock");
                    quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::Internal)
                })?;
                state_sender.admit_browser(BrowserInput::State {
                    stream_id,
                    key,
                    at,
                    state,
                })
            },
            move |stream_id, key| {
                let at = match clock.read() {
                    Ok(at) => at,
                    Err(error) => {
                        tracing::warn!(%error, "could not sample browser close clock");
                        return;
                    }
                };
                if let Err(error) = close_sender.send(Observation::Browser(
                    BrowserInput::StreamClosed(BrowserStreamClosed { stream_id, key, at }),
                )) {
                    tracing::debug!(%error, "could not enqueue browser stream close");
                }
            },
        )
    }
    pub fn mark_overloaded(&self) {
        self.overloaded.store(true, Ordering::Release);
    }
    pub fn foreground(
        &self,
        snapshot: crate::core::foreground::Snapshot,
    ) -> Result<(), ObserveCaptureError> {
        self.send(Observation::Foreground(snapshot))
    }
    fn send(&self, observation: Observation) -> Result<(), ObserveCaptureError> {
        if self.is_stopped() {
            return Ok(());
        }
        match self.sender.try_send(observation) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.overloaded.store(true, Ordering::Release);
                Ok(())
            }
            Err(TrySendError::Disconnected(_)) => Err(ObserveCaptureError::Disconnected),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShutdownPort {
    life: CaptureLife,
    sender: Sender<Shutdown>,
    finished: Receiver<()>,
}
impl ShutdownPort {
    /// WM_ENDSESSION must wait for final persistence before its callback returns.
    pub fn close(&self, at: Timestamp) -> Result<(), CloseCaptureError> {
        self.life.stop();
        let stop = Shutdown::new(at, RunEndReason::Shutdown);
        let deadline = stop.deadline;
        self.sender
            .send_deadline(stop, deadline)
            .map_err(|error| match error {
                crossbeam_channel::SendTimeoutError::Timeout(_) => CloseCaptureError::Deadline,
                crossbeam_channel::SendTimeoutError::Disconnected(_) => {
                    CloseCaptureError::Disconnected
                }
            })?;
        for _ in 0..WORKER_COUNT {
            self.finished
                .recv_deadline(deadline)
                .map_err(|error| match error {
                    crossbeam_channel::RecvTimeoutError::Timeout => CloseCaptureError::Deadline,
                    crossbeam_channel::RecvTimeoutError::Disconnected => {
                        CloseCaptureError::Receive {
                            source: crossbeam_channel::RecvError,
                        }
                    }
                })?;
        }
        Ok(())
    }
}

/// Completion and reply receivers may be dropped while shutdown joins the workers.
trait SendDuringShutdown<T> {
    fn send_during_shutdown(&self, value: T);
}
impl<T> SendDuringShutdown<T> for Sender<T> {
    fn send_during_shutdown(&self, value: T) {
        if self.send(value).is_err() {
            tracing::debug!("receiver disconnected during worker shutdown");
        }
    }
}
impl SendDuringShutdown<MainCommand> for MainPort {
    fn send_during_shutdown(&self, command: MainCommand) {
        if let Err(error) = self.send(command) {
            tracing::debug!(%error, "could not deliver main notification during worker shutdown");
        }
    }
}

/// Controls whether duplicate core launches forward an open-UI request.
#[derive(Debug, Clone, Copy)]
pub enum Autostart {
    Enabled,
    Disabled,
}
impl From<bool> for Autostart {
    fn from(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    pub const CONTROL_CAPACITY: usize = super::CONTROL_CAPACITY;
}
