//! Core assembly, worker loops, and ordered shutdown through injected platform ports.

pub(crate) mod annotation;
mod capture_loop;
mod database;
mod database_loop;
mod deadlines;
mod main_queue;
pub(crate) use main_queue::MainReceiver;
use main_queue::{MainChannel, MainSender};
mod runtime;
pub(crate) mod selfreg;
#[cfg(test)]
mod tests;
mod timed;
mod workers;
use crate::persistence::PersistenceState;
use crate::rules::registry::{RegistryResult, RunRegistryCommandError};
use crossbeam_channel::{Receiver, Sender, TrySendError};
use quartz_domain::{
    capture::{CaptureEffect, CaptureEvent, CaptureState, RunEndReason, Timestamp},
    rules::registry::RegistryCommand,
};
pub(crate) use runtime::{
    CallPlatformPortError, CorePipe, CoreRuntime, PipePorts, PlatformPorts, RuntimeExit,
    StartCoreError, StopCoreError,
};
use snafu::Snafu;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
pub(crate) use workers::Workers;
pub(crate) use workers::{JoinWorkersError, RequestShutdownError, StartWorkersError};

/// Bounds final database settlement and worker joining, including SQLite's busy timeout.
const WORKER_COUNT: usize = 2;
const CONTROL_CAPACITY: usize = 1;
pub(crate) const SELFREG_REQUEST_CAPACITY: usize = 32;
/// Bounds database and capture notifications waiting for the main thread.
const MAIN_NOTIFICATION_CAPACITY: usize = 1024;
pub(crate) const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(8);
/// Begin a pending transaction before the one-second commit limit (03 §4.2).
pub(super) const COMMIT_HEADROOM: Duration = Duration::from_millis(100);

#[derive(Debug)]
pub(crate) struct ObservedEvent {
    pub at: Timestamp,
    pub event: CaptureEvent,
}

#[derive(Debug)]
pub(crate) enum Observation {
    Event(ObservedEvent),
    Foreground(crate::core::foreground::Snapshot),
    Browser(crate::ipc::browser::BrowserInput),
}
impl From<ObservedEvent> for Observation {
    fn from(event: ObservedEvent) -> Self {
        Self::Event(event)
    }
}

#[derive(Debug)]
pub(crate) enum MainCommand {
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
    Fatal(Worker),
}
#[derive(Debug, Clone, Copy)]
pub(crate) enum Worker {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelfregIntent {
    Snapshot,
    Notify,
    OpenReview,
    TaskReady,
    HotkeyChainMissing,
    ToastExpired,
}

#[derive(Debug, Clone)]
pub(crate) struct SelfregPublication {
    pub reset_notices: Vec<selfreg::toast::ResetNotice>,
    pub toast_observations: std::collections::BTreeMap<
        quartz_domain::selfreg::signal::RequestId,
        crate::store::selfreg::notice::Observation,
    >,
    pub review: Option<selfreg::toast::Activation>,
    pub settings: quartz_protocol::settings::SelfregSettings,
    pub version: i64,
    pub snapshot: Option<Arc<selfreg::Snapshot>>,
    pub pending_count: usize,
    pub intent: SelfregIntent,
}
impl SelfregPublication {
    fn enabled(
        snapshot: Arc<selfreg::Snapshot>,
        intent: SelfregIntent,
    ) -> Result<Self, selfreg::Error> {
        let pending_count = snapshot
            .ctdp
            .chains()
            .keys()
            .chain(snapshot.ctdp.reservations().keys())
            .try_fold(0, |count, id| {
                snapshot
                    .ctdp
                    .pending(id)
                    .map(|pending| count + pending.len())
            })
            .map_err(|source| selfreg::Error::Ctdp { source })?;
        Ok(Self {
            reset_notices: Vec::new(),
            toast_observations: Default::default(),
            review: None,
            settings: quartz_protocol::settings::SelfregSettings {
                enabled: quartz_protocol::settings::SelfregEnabled::Enabled,
                ..Default::default()
            },
            version: snapshot.last_event_id,
            snapshot: Some(snapshot),
            pending_count,
            intent,
        })
    }
    fn disabled(version: i64) -> Self {
        Self {
            reset_notices: Vec::new(),
            toast_observations: Default::default(),
            review: None,
            settings: quartz_protocol::settings::SelfregSettings {
                enabled: quartz_protocol::settings::SelfregEnabled::Disabled,
                ..Default::default()
            },
            version,
            snapshot: None,
            pending_count: 0,
            intent: SelfregIntent::Snapshot,
        }
    }
    fn merge_intent(&mut self, previous: &Self) {
        if self.snapshot.is_some() {
            let mut notices = previous.reset_notices.clone();
            for notice in &self.reset_notices {
                if !notices.contains(notice) {
                    notices.push(notice.clone());
                }
            }
            self.reset_notices = notices;
        }
        if self.review.is_none() && self.snapshot.is_some() {
            self.review = previous.review.clone();
        }
        if self.intent == SelfregIntent::Snapshot
            && matches!(
                previous.intent,
                SelfregIntent::TaskReady
                    | SelfregIntent::HotkeyChainMissing
                    | SelfregIntent::ToastExpired
            )
            && self.snapshot.is_some()
        {
            self.intent = previous.intent;
        }
        if self.pending_count > 0 {
            self.intent = match (previous.intent, self.intent) {
                (SelfregIntent::HotkeyChainMissing, _) | (_, SelfregIntent::HotkeyChainMissing) => {
                    SelfregIntent::HotkeyChainMissing
                }
                (SelfregIntent::OpenReview, _) | (_, SelfregIntent::OpenReview) => {
                    SelfregIntent::OpenReview
                }
                (SelfregIntent::Notify, _) | (_, SelfregIntent::Notify) => SelfregIntent::Notify,
                (SelfregIntent::ToastExpired, _) | (_, SelfregIntent::ToastExpired) => {
                    SelfregIntent::ToastExpired
                }

                _ => SelfregIntent::Snapshot,
            };
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct MonitorPlan {
    pub(super) monitoring: Option<selfreg::monitor::Plan>,
    pub version: i64,
    pub snapshot: Option<Arc<selfreg::Snapshot>>,
    pub(super) deadlines: Vec<deadlines::ProtocolDeadline>,
}
struct MonitorPublisher {
    sender: Sender<MonitorPlan>,
    replace: Receiver<MonitorPlan>,
}
impl MonitorPublisher {
    fn channel() -> (Self, Receiver<MonitorPlan>) {
        let (sender, receiver) = crossbeam_channel::bounded(CONTROL_CAPACITY);
        (
            Self {
                sender,
                replace: receiver.clone(),
            },
            receiver,
        )
    }
    fn publish(&self, plan: MonitorPlan) -> Result<(), SelfregAdmissionError> {
        match self.sender.try_send(plan) {
            Ok(()) => Ok(()),
            Err(TrySendError::Disconnected(_)) => Err(SelfregAdmissionError::Disconnected),
            Err(TrySendError::Full(plan)) => {
                let _ = self.replace.try_recv();
                self.sender
                    .try_send(plan)
                    .map_err(SelfregAdmissionError::from_send)
            }
        }
    }
}

#[derive(Debug)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "reserved for selfreg IPC and tray requests")
)]
pub(crate) enum SelfregAction {
    Tray(Box<selfreg::tray::TrayRequest>),
    Toast(Box<selfreg::toast::Call>),
    Focus(Box<crate::ipc::selfreg::focus::WriteCall>),
    FocusPreview(Box<crate::ipc::selfreg::focus::PreviewCall>),
    Policy(Box<crate::ipc::selfreg::policy::WriteCall>),
    PolicyEvaluate(Box<crate::ipc::selfreg::policy::EvaluateCall>),
    External(Box<crate::ipc::selfreg::signal::Call>),
    Hotkey(Box<selfreg::hotkeys::HotkeyRequest>),
    HotkeyHint,
    Read(Box<crate::ipc::selfreg::ReadCall>),
    Execute(Box<selfreg::Request>),
    SetEnabled(crate::store::selfreg::Enablement),
    OpenReview,
    Monitor(Box<selfreg::MonitorCandidate>),
}
#[derive(Debug)]
enum AdmittedSelfregAction {
    Tray(Box<selfreg::tray::TrayRequest>),
    Toast(Box<selfreg::toast::Call>),
    FocusPreview(Box<crate::ipc::selfreg::focus::PreviewCall>),
    PolicyEvaluate(Box<crate::ipc::selfreg::policy::EvaluateCall>),
    Hotkey(Box<selfreg::hotkeys::HotkeyRequest>),
    HotkeyHint,
    Read(Box<crate::ipc::selfreg::ReadCall>),
    Execute(Box<selfreg::Request>),
    SetEnabled(crate::store::selfreg::Enablement),
    OpenReview,
    Monitor(Box<selfreg::MonitorCandidate>),
}
#[derive(Debug)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "reserved for selfreg IPC and tray replies")
)]
pub(crate) enum SelfregResponse {
    Receipt(selfreg::Receipt),
    State {
        mode: crate::store::selfreg::Enablement,
        version: i64,
    },
}
struct SelfregRequest {
    action: SelfregAction,
    reply: Sender<Result<SelfregResponse, selfreg::Error>>,
}
#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub(crate) enum SelfregAdmissionError {
    #[snafu(display("busy"))]
    Busy,
    #[snafu(display("selfreg worker disconnected"))]
    Disconnected,
}
impl SelfregAdmissionError {
    fn from_send<T>(error: TrySendError<T>) -> Self {
        match error {
            TrySendError::Full(_) => Self::Busy,
            TrySendError::Disconnected(_) => Self::Disconnected,
        }
    }
}
pub(super) type HotkeyStatus =
    Arc<std::sync::Mutex<Vec<quartz_protocol::settings::HotkeyRegistration>>>;

#[derive(Clone)]
pub(crate) struct SelfregPort {
    sender: Sender<SelfregRequest>,
    life: CaptureLife,
    updates: tokio::sync::watch::Sender<()>,
    hotkey_status: HotkeyStatus,
}
impl std::fmt::Debug for SelfregPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelfregPort").finish_non_exhaustive()
    }
}
impl SelfregPort {
    pub(crate) fn record_hotkeys(
        &self,
        status: Vec<quartz_protocol::settings::HotkeyRegistration>,
    ) {
        let mut previous = self
            .hotkey_status
            .lock()
            .expect("bounded hotkey status lock");
        if *previous != status {
            *previous = status;
            drop(previous);
            self.updates.send_replace(());
        }
    }
    #[cfg(test)]
    pub(crate) fn test_focus(
        mut read: impl FnMut(
            crate::ipc::selfreg::ReadRequest,
        ) -> Result<serde_json::Value, quartz_protocol::ProtocolError>
        + Send
        + 'static,
        mut write: impl FnMut(
            crate::ipc::selfreg::focus::WriteRequest,
        ) -> Result<serde_json::Value, quartz_protocol::ProtocolError>
        + Send
        + 'static,
        mut preview: impl FnMut(
            quartz_protocol::selfreg::FocusPreviewAllowRequest,
        ) -> Result<serde_json::Value, quartz_protocol::ProtocolError>
        + Send
        + 'static,
    ) -> Self {
        let (sender, receiver) =
            crossbeam_channel::bounded::<SelfregRequest>(SELFREG_REQUEST_CAPACITY);
        std::thread::spawn(move || {
            while let Ok(request) = receiver.recv() {
                match request.action {
                    SelfregAction::Read(call) => {
                        let _ = call.reply.send(read(call.request));
                    }
                    SelfregAction::Focus(call) => {
                        let _ = call.reply.send(write(call.request));
                    }
                    SelfregAction::FocusPreview(call) => {
                        let _ = call.reply.send(preview(call.request));
                    }
                    _ => {}
                }
            }
        });
        Self {
            sender,
            life: CaptureLife::default(),
            updates: tokio::sync::watch::channel(()).0,
            hotkey_status: Default::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn test_policy(
        mut read: impl FnMut(
            crate::ipc::selfreg::ReadRequest,
        ) -> Result<serde_json::Value, quartz_protocol::ProtocolError>
        + Send
        + 'static,
        mut write: impl FnMut(
            crate::ipc::selfreg::policy::WriteRequest,
        ) -> Result<serde_json::Value, quartz_protocol::ProtocolError>
        + Send
        + 'static,
        mut preview: impl FnMut(
            quartz_protocol::selfreg::PolicyEvaluateRequest,
        ) -> Result<serde_json::Value, quartz_protocol::ProtocolError>
        + Send
        + 'static,
    ) -> Self {
        let (sender, receiver) =
            crossbeam_channel::bounded::<SelfregRequest>(SELFREG_REQUEST_CAPACITY);
        std::thread::spawn(move || {
            while let Ok(request) = receiver.recv() {
                match request.action {
                    SelfregAction::Read(call) => {
                        let _ = call.reply.send(read(call.request));
                    }
                    SelfregAction::Policy(call) => {
                        let _ = call.reply.send(write(call.request));
                    }
                    SelfregAction::PolicyEvaluate(call) => {
                        let _ = call.reply.send(preview(call.request));
                    }
                    _ => {}
                }
            }
        });
        Self {
            sender,
            life: CaptureLife::default(),
            updates: tokio::sync::watch::channel(()).0,
            hotkey_status: Default::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn test_external(
        mut read: impl FnMut(
            crate::ipc::selfreg::ReadRequest,
        ) -> Result<serde_json::Value, quartz_protocol::ProtocolError>
        + Send
        + 'static,
        mut signal: impl FnMut(
            crate::ipc::selfreg::signal::Request,
        ) -> Result<serde_json::Value, quartz_protocol::ProtocolError>
        + Send
        + 'static,
        mut focus: impl FnMut(
            crate::ipc::selfreg::focus::WriteRequest,
        ) -> Result<serde_json::Value, quartz_protocol::ProtocolError>
        + Send
        + 'static,
    ) -> Self {
        let (sender, receiver) =
            crossbeam_channel::bounded::<SelfregRequest>(SELFREG_REQUEST_CAPACITY);
        std::thread::spawn(move || {
            while let Ok(request) = receiver.recv() {
                match request.action {
                    SelfregAction::Read(call) => {
                        let _ = call.reply.send(read(call.request));
                    }
                    SelfregAction::External(call) => {
                        let _ = call.reply.send(signal(call.request));
                    }
                    SelfregAction::Focus(call) => {
                        let _ = call.reply.send(focus(call.request));
                    }
                    _ => {}
                }
            }
        });
        Self {
            sender,
            life: CaptureLife::default(),
            updates: tokio::sync::watch::channel(()).0,
            hotkey_status: Default::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn test_reader(
        mut read: impl FnMut(
            crate::ipc::selfreg::ReadRequest,
        ) -> Result<serde_json::Value, quartz_protocol::ProtocolError>
        + Send
        + 'static,
    ) -> Self {
        let (sender, receiver) =
            crossbeam_channel::bounded::<SelfregRequest>(SELFREG_REQUEST_CAPACITY);
        std::thread::spawn(move || {
            while let Ok(request) = receiver.recv() {
                if let SelfregAction::Read(call) = request.action {
                    let _ = call.reply.send(read(call.request));
                }
            }
        });
        Self {
            sender,
            life: CaptureLife::default(),
            updates: tokio::sync::watch::channel(()).0,
            hotkey_status: Default::default(),
        }
    }
    #[cfg(test)]
    pub(crate) fn notify_test_readers(&self) {
        self.updates.send_replace(());
    }
    pub(crate) fn changes(&self) -> tokio::sync::watch::Receiver<()> {
        self.updates.subscribe()
    }
    pub(crate) fn submit(
        &self,
        action: SelfregAction,
    ) -> Result<Receiver<Result<SelfregResponse, selfreg::Error>>, SelfregAdmissionError> {
        if self.life.is_stopped() {
            return Err(SelfregAdmissionError::Busy);
        }
        let (reply, receiver) = crossbeam_channel::bounded(CONTROL_CAPACITY);
        self.sender
            .try_send(SelfregRequest { action, reply })
            .map_err(SelfregAdmissionError::from_send)?;
        Ok(receiver)
    }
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
pub(crate) enum SendMainCommandError {
    #[snafu(display("main command queue is full"))]
    Full,
    #[snafu(display("main command receiver disconnected"))]
    Disconnected,
}
#[derive(Debug, Snafu)]
#[snafu(module)]
pub(crate) enum ObserveCaptureError {
    #[snafu(display("capture event receiver disconnected"))]
    Disconnected,
}
#[derive(Debug, Snafu)]
#[snafu(module)]
pub(crate) enum CloseCaptureError {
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
pub(crate) enum RunWorkerError {
    #[snafu(display("capture worker failed: {source}"))]
    Capture {
        source: Box<capture_loop::RunCaptureLoopError>,
    },
    #[snafu(display("database worker failed: {source}"))]
    Database {
        source: Box<database_loop::RunDatabaseLoopError>,
    },
}

#[derive(Clone)]
pub(crate) struct MainPort {
    sender: MainSender,
    wake: Arc<dyn Fn() + Send + Sync>,
}
impl MainPort {
    fn send(&self, command: MainCommand) -> Result<(), SendMainCommandError> {
        self.sender.send(command)?;
        (self.wake)();
        Ok(())
    }
}

#[derive(Clone, Default)]
pub(crate) struct CaptureLife(Arc<AtomicBool>);
impl CaptureLife {
    pub(crate) fn stop(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub(crate) fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
#[derive(Clone)]
pub(crate) struct CaptureSender {
    life: CaptureLife,
    sender: Sender<Observation>,
    overloaded: Arc<AtomicBool>,
}
impl CaptureSender {
    pub(crate) fn stop(&self) {
        self.life.stop();
    }
    pub(crate) fn is_stopped(&self) -> bool {
        self.life.is_stopped()
    }

    pub(crate) fn observe(&self, observation: ObservedEvent) -> Result<(), ObserveCaptureError> {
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
    fn admit_browser(
        &self,
        input: crate::ipc::browser::BrowserInput,
    ) -> Result<(), quartz_protocol::ProtocolError> {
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
    pub(crate) fn browser_port(
        &self,
        clock: Arc<dyn crate::core::sources::ClockReader>,
    ) -> crate::ipc::browser::BrowserCapturePort {
        let state_sender = self.clone();
        let state_clock = Arc::clone(&clock);
        let close_sender = self.clone();
        crate::ipc::browser::BrowserCapturePort::new(
            move |stream_id, key, state| {
                let at = state_clock.read().map_err(|error| {
                    tracing::warn!(%error, "could not sample browser state clock");
                    quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::Internal)
                })?;
                state_sender.admit_browser(crate::ipc::browser::BrowserInput::State {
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
                    crate::ipc::browser::BrowserInput::StreamClosed(
                        crate::ipc::browser::BrowserStreamClosed { stream_id, key, at },
                    ),
                )) {
                    tracing::debug!(%error, "could not enqueue browser stream close");
                }
            },
        )
    }
    pub(crate) fn mark_overloaded(&self) {
        self.overloaded.store(true, Ordering::Release);
    }
    pub(crate) fn foreground(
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

#[derive(Clone)]
pub(crate) struct ShutdownPort {
    life: CaptureLife,
    sender: Sender<Shutdown>,
    finished: Receiver<()>,
}
impl ShutdownPort {
    /// WM_ENDSESSION must wait for final persistence before its callback returns.
    pub(crate) fn close(&self, at: Timestamp) -> Result<(), CloseCaptureError> {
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

struct WorkerGuard {
    worker: Worker,
    main: MainPort,
}
impl WorkerGuard {
    fn run(
        worker: Worker,
        main: MainPort,
        completed: Sender<Result<(), RunWorkerError>>,
        finished: Sender<()>,
        run: impl FnOnce() -> Result<(), RunWorkerError>,
    ) {
        let guard = Self { worker, main };
        tracing::info!(?worker, "worker started");
        let result = run();
        if let Err(error) = &result {
            tracing::error!(?worker, %error, "worker failed");
            guard.main.send_during_shutdown(MainCommand::Fatal(worker));
        }
        tracing::info!(?worker, "worker stopped");
        completed.send_during_shutdown(result);
        finished.send_during_shutdown(());
    }
}
impl Drop for WorkerGuard {
    fn drop(&mut self) {
        if thread::panicking() {
            tracing::error!(worker = ?self.worker, "worker panicked; stopping core");
            self.main
                .send_during_shutdown(MainCommand::Fatal(self.worker));
        }
    }
}

/// Controls whether duplicate core launches forward an open-UI request.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Autostart {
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
