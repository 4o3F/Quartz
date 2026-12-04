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
pub const SELFREG_REQUEST_CAPACITY: usize = 32;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfregIntent {
    Snapshot,
    Notify,
    OpenReview,
    TaskReady,
    HotkeyChainMissing,
    ToastExpired,
}

#[derive(Debug, Clone)]
pub struct SelfregPublication {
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
pub enum SelfregAction {
    Tray(Box<selfreg::tray::TrayRequest>),
    Toast(Box<selfreg::toast::Call>),
    Focus(Box<selfreg::calls::focus::WriteCall>),
    FocusPreview(Box<selfreg::calls::focus::PreviewCall>),
    Policy(Box<selfreg::calls::policy::WriteCall>),
    PolicyEvaluate(Box<selfreg::calls::policy::EvaluateCall>),
    External(Box<selfreg::calls::signal::Call>),
    Hotkey(Box<selfreg::hotkeys::HotkeyRequest>),
    HotkeyHint,
    Execute(Box<selfreg::Request>),
    SetEnabled(crate::store::selfreg::Enablement),
    OpenReview,
    Monitor(Box<selfreg::MonitorCandidate>),
}
#[derive(Debug)]
enum AdmittedSelfregAction {
    Tray(Box<selfreg::tray::TrayRequest>),
    Toast(Box<selfreg::toast::Call>),
    FocusPreview(Box<selfreg::calls::focus::PreviewCall>),
    PolicyEvaluate(Box<selfreg::calls::policy::EvaluateCall>),
    Hotkey(Box<selfreg::hotkeys::HotkeyRequest>),
    HotkeyHint,
    Execute(Box<selfreg::Request>),
    SetEnabled(crate::store::selfreg::Enablement),
    OpenReview,
    Monitor(Box<selfreg::MonitorCandidate>),
}
#[derive(Debug)]
pub enum SelfregResponse {
    Handled,
    Receipt(selfreg::Receipt),
    State {
        mode: crate::store::selfreg::Enablement,
        version: i64,
    },
}
struct SelfregRequest {
    action: SelfregAction,
    reply: SelfregCompletion,
}
#[derive(Default)]
struct SelfregCompletion(Option<Sender<Result<SelfregResponse, selfreg::Error>>>);
impl SelfregCompletion {
    fn try_send(
        &self,
        result: Result<SelfregResponse, selfreg::Error>,
    ) -> Result<(), crossbeam_channel::TrySendError<Result<SelfregResponse, selfreg::Error>>> {
        match &self.0 {
            Some(reply) => reply.try_send(result),
            None => Ok(()),
        }
    }
}
impl From<Sender<Result<SelfregResponse, selfreg::Error>>> for SelfregCompletion {
    fn from(reply: Sender<Result<SelfregResponse, selfreg::Error>>) -> Self {
        Self(Some(reply))
    }
}
#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub enum SelfregAdmissionError {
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
pub struct SelfregPort {
    queries: crate::query::dispatch::QueryPort,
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
    pub fn record_hotkeys(&self, status: Vec<quartz_protocol::settings::HotkeyRegistration>) {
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
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_focus(
        mut read: impl FnMut(
            selfreg::calls::ReadRequest,
        )
            -> Result<selfreg::calls::ReadResponse, quartz_protocol::ProtocolError>
        + Send
        + 'static,
        mut write: impl FnMut(
            selfreg::calls::focus::WriteRequest,
        )
            -> Result<selfreg::calls::focus::Response, quartz_protocol::ProtocolError>
        + Send
        + 'static,
        mut preview: impl FnMut(
            quartz_protocol::selfreg::FocusPreviewAllowRequest,
        ) -> Result<
            quartz_protocol::selfreg::FocusPreviewAllowResponse,
            quartz_protocol::ProtocolError,
        > + Send
        + 'static,
    ) -> Self {
        let (sender, receiver) =
            crossbeam_channel::bounded::<SelfregRequest>(SELFREG_REQUEST_CAPACITY);
        let queries = crate::query::dispatch::QueryChannel::new();
        std::thread::spawn(move || {
            loop {
                let request = crossbeam_channel::select! {
                    recv(queries.receiver) -> command => match command {
                        Ok(crate::query::dispatch::QueryCommand::Selfreg { request, reply }) => { let _ = reply.send(read(request)); continue; }
                        _ => break,
                    },
                    recv(receiver) -> request => match request { Ok(request) => request, Err(_) => break },
                };
                match request.action {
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
            queries: queries.port,
            sender,
            life: CaptureLife::default(),
            updates: tokio::sync::watch::channel(()).0,
            hotkey_status: Default::default(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_policy(
        mut read: impl FnMut(
            selfreg::calls::ReadRequest,
        )
            -> Result<selfreg::calls::ReadResponse, quartz_protocol::ProtocolError>
        + Send
        + 'static,
        mut write: impl FnMut(
            selfreg::calls::policy::WriteRequest,
        ) -> Result<
            quartz_protocol::selfreg::SelfregReceipt,
            quartz_protocol::ProtocolError,
        > + Send
        + 'static,
        mut preview: impl FnMut(
            quartz_protocol::selfreg::PolicyEvaluateRequest,
        ) -> Result<
            quartz_protocol::selfreg::PolicyEvaluateResponse,
            quartz_protocol::ProtocolError,
        > + Send
        + 'static,
    ) -> Self {
        let (sender, receiver) =
            crossbeam_channel::bounded::<SelfregRequest>(SELFREG_REQUEST_CAPACITY);
        let queries = crate::query::dispatch::QueryChannel::new();
        std::thread::spawn(move || {
            loop {
                let request = crossbeam_channel::select! {
                    recv(queries.receiver) -> command => match command {
                        Ok(crate::query::dispatch::QueryCommand::Selfreg { request, reply }) => { let _ = reply.send(read(request)); continue; }
                        _ => break,
                    },
                    recv(receiver) -> request => match request { Ok(request) => request, Err(_) => break },
                };
                match request.action {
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
            queries: queries.port,
            sender,
            life: CaptureLife::default(),
            updates: tokio::sync::watch::channel(()).0,
            hotkey_status: Default::default(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_external(
        mut read: impl FnMut(
            selfreg::calls::ReadRequest,
        )
            -> Result<selfreg::calls::ReadResponse, quartz_protocol::ProtocolError>
        + Send
        + 'static,
        mut signal: impl FnMut(
            selfreg::calls::signal::Request,
        ) -> Result<
            selfreg::calls::signal::Response,
            quartz_protocol::ProtocolError,
        > + Send
        + 'static,
        mut focus: impl FnMut(
            selfreg::calls::focus::WriteRequest,
        )
            -> Result<selfreg::calls::focus::Response, quartz_protocol::ProtocolError>
        + Send
        + 'static,
    ) -> Self {
        let (sender, receiver) =
            crossbeam_channel::bounded::<SelfregRequest>(SELFREG_REQUEST_CAPACITY);
        let queries = crate::query::dispatch::QueryChannel::new();
        std::thread::spawn(move || {
            loop {
                let request = crossbeam_channel::select! {
                    recv(queries.receiver) -> command => match command {
                        Ok(crate::query::dispatch::QueryCommand::Selfreg { request, reply }) => { let _ = reply.send(read(request)); continue; }
                        _ => break,
                    },
                    recv(receiver) -> request => match request { Ok(request) => request, Err(_) => break },
                };
                match request.action {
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
            queries: queries.port,
            sender,
            life: CaptureLife::default(),
            updates: tokio::sync::watch::channel(()).0,
            hotkey_status: Default::default(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_reader(
        mut read: impl FnMut(
            selfreg::calls::ReadRequest,
        )
            -> Result<selfreg::calls::ReadResponse, quartz_protocol::ProtocolError>
        + Send
        + 'static,
    ) -> Self {
        let (sender, receiver) =
            crossbeam_channel::bounded::<SelfregRequest>(SELFREG_REQUEST_CAPACITY);
        let queries = crate::query::dispatch::QueryChannel::new();
        std::thread::spawn(move || {
            let _receiver = receiver;
            while let Ok(crate::query::dispatch::QueryCommand::Selfreg { request, reply }) =
                queries.receiver.recv()
            {
                let _ = reply.send(read(request));
            }
        });
        Self {
            queries: queries.port,
            sender,
            life: CaptureLife::default(),
            updates: tokio::sync::watch::channel(()).0,
            hotkey_status: Default::default(),
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn notify_test_readers(&self) {
        self.updates.send_replace(());
    }
    pub fn changes(&self) -> tokio::sync::watch::Receiver<()> {
        self.updates.subscribe()
    }
    pub fn submit(
        &self,
        action: SelfregAction,
    ) -> Result<Receiver<Result<SelfregResponse, selfreg::Error>>, SelfregAdmissionError> {
        let (reply, receiver) = crossbeam_channel::bounded(CONTROL_CAPACITY);
        self.admit(action, reply.into())?;
        Ok(receiver)
    }
    fn submit_call(&self, action: SelfregAction) -> Result<(), SelfregAdmissionError> {
        self.admit(action, SelfregCompletion::default())
    }
    fn admit(
        &self,
        action: SelfregAction,
        reply: SelfregCompletion,
    ) -> Result<(), SelfregAdmissionError> {
        if self.life.is_stopped() {
            return Err(SelfregAdmissionError::Busy);
        }
        self.sender
            .try_send(SelfregRequest { action, reply })
            .map_err(SelfregAdmissionError::from_send)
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
    #[cfg(feature = "test-support")]
    pub life: CaptureLife,
    #[cfg(not(feature = "test-support"))]
    life: CaptureLife,
    #[cfg(feature = "test-support")]
    pub sender: Sender<Observation>,
    #[cfg(not(feature = "test-support"))]
    sender: Sender<Observation>,
    #[cfg(feature = "test-support")]
    pub overloaded: Arc<AtomicBool>,
    #[cfg(not(feature = "test-support"))]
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

#[cfg(feature = "test-support")]
pub mod test_support {
    pub const CONTROL_CAPACITY: usize = super::CONTROL_CAPACITY;
}
