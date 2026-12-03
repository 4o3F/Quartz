//! Windows core lifecycle and main-thread platform integration.

#[cfg(any(windows, test))]
use crate::core::app::DataDirectoryCoreLogExt;
#[cfg(test)]
use crate::data_tests::capture_fixture::Fixture;

mod autostart;
mod browser_hosts;

pub(crate) mod foreground;
mod handle;
mod hotkeys;
mod instance;
pub(crate) use instance::DataDirectoryInstanceExt;
pub(crate) mod ipc;
mod language;
pub(crate) use quartz_core::os::{dpapi, locale};
mod ports;
use ports::PlatformPortsWindowsExt;
mod process;
use process::PowerSourceWindowsExt;
mod sources;
mod toast;
mod tray;

use crate::{
    core::app::ports::{
        UiCommand,
        status::{LogicalDayTransition, RefreshLogicalDay, StatusPublisher},
    },
    core::app::{
        Autostart, CoreRuntime, MainCommand, PlatformPorts, RuntimeExit, StartCoreError,
        StopCoreError, Worker,
    },
    persistence::PersistenceState,
};
use quartz_domain::capture::{CaptureEffect, CaptureState};
use quartz_protocol::startup_error::{CoreError, CoreErrorCode};
use sources::{Sources, SystemIngress};
use std::process::ExitCode;

use snafu::{ResultExt, Snafu};
use windows::Win32::{
    Foundation::{WAIT_FAILED, WAIT_OBJECT_0},
    System::Threading::INFINITE,
    UI::WindowsAndMessaging::{self, MSG, PM_REMOVE, QS_ALLINPUT, WM_QUIT},
};

use crate::{
    data_directory::{self, DataDirectory},
    logging,
    ui_state::{ExitUi, LaunchIntent, PowerSource, RegisterUi, UiControl, UiState},
};
pub(crate) use instance::{AcquireInstance, AcquireInstanceError};
use tray::{CreateTrayError, Tray, TrayCommand, TrayIconState, TrayState, TrayTooltip};

pub(crate) use language::detect_ui_language;

/// Largest finite Win32 wait: INFINITE is a sentinel, and each wake re-evaluates the deadline.
const MAX_LOGICAL_DAY_WAIT: u32 = INFINITE - 1;
/// Every wait includes the wake event; the optional UI process follows it.
const MAIN_WAKE_HANDLE_COUNT: usize = 1;

#[derive(Debug, Snafu)]
enum RunCoreError {
    #[snafu(display("could not create core wake event"))]
    CreateWake { source: windows::core::Error },
    #[snafu(display("could not resolve Windows session identity"))]
    ReadSessionId { source: windows::core::Error },
    #[snafu(display("could not create installation identity"))]
    CreateDeviceId { source: windows::core::Error },
    #[snafu(display("could not create core instance identity"))]
    CreateInstanceId { source: windows::core::Error },
    #[snafu(display("could not start core runtime"))]
    StartRuntime { source: StartCoreError },
    #[snafu(display("could not stop core runtime"))]
    StopRuntime { source: StopCoreError },
    #[snafu(display("could not initialize capture system sources"))]
    ObserveSystem { source: sources::ObserveSystemError },
    #[snafu(display("could not resolve core data directory"))]
    DataDirectory {
        source: data_directory::ResolveDataDirectoryError,
    },
    #[snafu(display("{source}"))]
    InitLog { source: logging::InitFileLogError },
    #[snafu(display("could not acquire core instance"))]
    AcquireInstance { source: AcquireInstanceError },
    #[snafu(display("could not initialize shell tray"))]
    CreateTray { source: CreateTrayError },
    #[snafu(display("data directory is locked by another Windows session"))]
    OtherSession { session_id: Option<u32> },
    #[snafu(display("could not run core message loop"))]
    RunMessageLoop { source: WaitCoreEventsError },
}

#[derive(Debug, Snafu)]
#[snafu(module(wait_error))]
enum WaitCoreEventsError {
    #[snafu(display("core callback failed: {failure:?}"))]
    Callback {
        failure: tray::window::CallbackFailure,
    },
    #[snafu(display("could not wake core message loop"))]
    Wake { source: ports::WakeMainThreadError },
    #[snafu(display("could not wait for core messages (MsgWaitForMultipleObjects)"))]
    Wait { source: windows::core::Error },
    #[snafu(display("could not observe system event"))]
    Observe { source: sources::ObserveSystemError },
    #[snafu(display("{worker} worker failed"))]
    WorkerFailed { worker: Worker },
}

impl RunCoreError {
    fn report(&self) -> CoreError {
        match self {
            Self::StartRuntime { source } => source.report(),
            Self::OtherSession { session_id } => {
                let mut error = CoreError::new(CoreErrorCode::OtherSession, vec![]);
                error.diagnostics.session_id = *session_id;
                error
            }
            _ => CoreError::new(CoreErrorCode::CoreStartFailed, vec![]),
        }
    }
}

/// Encodes a compile-time Win32 structure size into its DWORD size field.
const fn structure_size<T>() -> u32 {
    let bytes = size_of::<T>().to_le_bytes();
    let mut index = size_of::<u32>();
    while index < bytes.len() {
        assert!(bytes[index] == 0, "Win32 structure size exceeds a DWORD");
        index += 1;
    }
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// Owned NUL-terminated UTF-16 text for synchronous Win32 calls.
#[derive(Debug)]
struct WideString(Vec<u16>);
impl WideString {
    fn new(text: &str) -> Self {
        Self(text.encode_utf16().chain(Some(0)).collect())
    }
    fn as_ptr(&self) -> *const u16 {
        self.0.as_ptr()
    }
}

/// Attaches the parent console when one is available.
pub(super) fn attach_parent_console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

    // SAFETY: This attaches the current process to its parent's console and takes no pointers.
    // No parent console and an already attached console are both normal launch conditions.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

#[derive(Debug, Clone, Copy)]
enum CoreExit {
    UserExit,
    Shutdown,
    SessionEnded,
    Failed,
}
impl CoreExit {
    fn from_loop(result: &Result<Self, WaitCoreEventsError>) -> Self {
        match result {
            Ok(exit) => *exit,
            Err(_) => Self::Failed,
        }
    }
    fn runtime_exit(self) -> RuntimeExit {
        match self {
            Self::UserExit => RuntimeExit::UserExit,
            Self::SessionEnded => RuntimeExit::SessionEnded,
            Self::Shutdown | Self::Failed => RuntimeExit::Shutdown,
        }
    }
}

/// Identifies the state transition and its tray-update diagnostic.
#[derive(Debug, Clone, Copy)]
enum TrayRefresh {
    Startup,
    FirstFrame,
    Capture,
    UiExited,
    UiOpening,
}

/// Owns child-process tracking while the core runs on the main thread.
#[derive(Debug)]
pub(crate) struct CoreProcess {
    log: Option<logging::FileLogGuard>,
    hooks: foreground::HookHealth,
    ui: UiState<process::UiProcess>,
    power: process::PowerChecks,
    ui_open_started: Option<std::time::Instant>,
    capture: Option<CaptureState>,
    selfreg: Option<crate::core::app::SelfregPublication>,
    hotkey_port: Option<crate::core::app::SelfregPort>,
    toasts: toast::WindowsToasts,
    pending_review: Option<quartz_protocol::selfreg::SelfregOpenReview>,
    embedding: bool,
    persistence: PersistenceState,
    untriggered_changes: u64,
    summary: Option<crate::core::app::ports::summary::SummaryPort>,
    versions: Option<crate::query::versions::VersionPort>,
    annotation: crate::core::app::annotation::QuickAnnotation,
    annotation_reply: Option<PendingAnnotation>,
    chain_reply: Option<
        tokio::sync::oneshot::Receiver<
            Result<crate::persistence::dispatch::WriteResponse, quartz_protocol::ProtocolError>,
        >,
    >,
}
#[derive(Debug)]
struct PendingAnnotation {
    period: crate::core::app::annotation::IdlePeriod,
    reply: tokio::sync::oneshot::Receiver<
        Result<crate::persistence::dispatch::WriteResponse, quartz_protocol::ProtocolError>,
    >,
}
impl CoreProcess {
    pub(crate) fn new() -> Self {
        Self {
            log: None,
            hooks: Default::default(),
            ui: UiState::default(),
            power: Default::default(),
            ui_open_started: None,
            capture: None,
            selfreg: None,
            hotkey_port: None,
            toasts: Default::default(),
            pending_review: None,
            embedding: false,
            persistence: PersistenceState::Ready,
            untriggered_changes: 0,
            summary: None,
            versions: None,
            annotation: Default::default(),
            annotation_reply: None,
            chain_reply: None,
        }
    }
    /// Runs the Windows core on the calling main thread and reports startup failures.
    pub(crate) fn run(mut self, autostart: Autostart) -> ExitCode {
        match self.start(autostart) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => self.report_startup_failure(
                &error,
                |report| process::CoreErrorUi::new(report).launch(),
                |error| logging::BootstrapDiagnostic::from_error(error).report(),
            ),
        }
    }
    pub(crate) fn run_embedding(mut self) -> ExitCode {
        self.embedding = true;
        self.run(Autostart::Enabled)
    }
    fn resident_policy(
        &self,
        desired: quartz_protocol::settings::ResidentEnabled,
    ) -> quartz_protocol::settings::ResidentEnabled {
        if self.embedding {
            quartz_protocol::settings::ResidentEnabled::Disabled
        } else {
            desired
        }
    }
    fn report_startup_failure<E: std::error::Error>(
        &self,
        error: &RunCoreError,
        launch: impl FnOnce(&quartz_protocol::startup_error::CoreError) -> Result<(), E>,
        mut bootstrap: impl FnMut(&dyn std::error::Error),
    ) -> ExitCode {
        let report = error.report();
        tracing::error!(?error, code = %report.code, "core failed");
        if self.log.is_none() {
            bootstrap(error);
        }
        if self.embedding {
            return ExitCode::FAILURE;
        }
        if let Err(error) = launch(&report) {
            tracing::error!(?error, "could not launch core error UI");
            if self.log.is_none() {
                bootstrap(&error);
            }
        }
        ExitCode::FAILURE
    }

    fn start(&mut self, autostart: Autostart) -> Result<(), RunCoreError> {
        let data_directory = DataDirectory::resolve().context(DataDirectorySnafu)?;
        self.log = Some(
            data_directory
                .initialize_core_logging()
                .context(InitLogSnafu)?,
        );
        let _instance = match data_directory
            .acquire_instance()
            .context(AcquireInstanceSnafu)?
        {
            AcquireInstance::SameSession => {
                if self.embedding {
                    if let Err(error) = toast::activation::forward_embedding() {
                        tracing::warn!(%error, "could not forward toast activation to existing core");
                    }
                    return Ok(());
                }
                if matches!(autostart, Autostart::Disabled)
                    && let Err(error) =
                        quartz_pipe::CoreClient::connect().and_then(|mut client| client.open_ui())
                {
                    tracing::warn!(%error, "could not forward open request to existing core within timeout");
                }
                tracing::info!("core already running in this Windows session");
                return Ok(());
            }
            AcquireInstance::OtherSession { session_id } => {
                return OtherSessionSnafu { session_id }.fail();
            }
            AcquireInstance::Acquired(instance) => instance,
        };
        let system_language = detect_ui_language();
        let mut tray = Tray::create(
            TrayState {
                tooltip: TrayTooltip::Upgrading,
                ..TrayState::default()
            },
            system_language,
        )
        .context(CreateTraySnafu)?;
        let wake = ports::MainWake::new(tray.raw_window())?;
        let ports = PlatformPorts::windows(system_language, &wake, &data_directory)?;
        let mut runtime = CoreRuntime::start(&data_directory, ports).context(StartRuntimeSnafu)?;
        if let Err(error) = tray.set_language(runtime.status.ui_settings().ui_language) {
            tracing::error!(%error, "could not apply initial tray language");
        }
        self.hotkey_port = Some(runtime.selfreg());
        if self.embedding
            && let Err(error) = self.toasts.enable_activation(runtime.selfreg())
        {
            tracing::warn!(%error, "could not register cold-start toast activation");
        }
        self.summary = Some(runtime.summary.clone());
        self.versions = Some(runtime.versions());
        tray.attach_summary(runtime.summary.clone());
        tray.attach_commands(runtime.commands().clone());
        let ingress = SystemIngress::new(runtime.sender(), runtime.shutdown_port());
        tray.attach_capture(ingress.clone());
        let mut sources = Sources::start(tray.raw_window(), ingress).context(ObserveSystemSnafu)?;
        self.hooks = sources.hook_health();
        self.refresh_tray(&mut tray, &runtime.status, TrayRefresh::Startup);
        let resident = self.resident_policy(runtime.status.ui_settings().resident.enabled);
        self.ui
            .configure_resident(resident, std::time::Instant::now());
        tracing::info!(?autostart, "core message loop started");
        let result = self.message_loop(&mut tray, &mut runtime, &mut sources, &wake);
        self.toasts.shutdown();
        tray.clear_hotkeys();
        self.ui.begin_shutdown();
        let exit = CoreExit::from_loop(&result).runtime_exit();
        let stopped = runtime.shutdown(exit);
        self.ui = UiState::default();
        drop(sources);
        // Preserve transport failures before message-loop failures and worker cleanup errors.
        if matches!(stopped, Err(StopCoreError::StopPipe { .. })) {
            stopped.context(StopRuntimeSnafu)?;
        } else {
            result.context(RunMessageLoopSnafu)?;
            stopped.context(StopRuntimeSnafu)?;
        }
        drop(tray);
        tracing::info!("core stopped");
        Ok(())
    }
    fn message_loop(
        &mut self,
        tray: &mut Tray,
        runtime: &mut CoreRuntime,
        sources: &mut Sources,
        wake: &ports::MainWake,
    ) -> Result<CoreExit, WaitCoreEventsError> {
        let status = &runtime.status;
        loop {
            if let Some(exit) = Self::exit_before_work(
                || Self::terminal_event(tray, sources),
                || wake.take_failure(),
            )? {
                return Ok(exit);
            }
            if let Some(worker) = runtime.commands().take_fatal() {
                return Err(WaitCoreEventsError::WorkerFailed { worker });
            }
            let mut message = MSG::default();
            // SAFETY: message is writable MSG storage. Drain the entire queue before waiting again,
            // including system events that can wake MsgWaitForMultipleObjects without queued input.
            while unsafe { WindowsAndMessaging::PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }
                .as_bool()
            {
                if message.message == WM_QUIT {
                    return Ok(CoreExit::Shutdown);
                }
                // SAFETY: The message was retrieved for this thread. The callback records actions
                // without borrowing the UI state or tray across this reentrant Windows call.
                unsafe {
                    // The return value only says whether a character message was posted.
                    let _ = WindowsAndMessaging::TranslateMessage(&message);
                    WindowsAndMessaging::DispatchMessageW(&message);
                }
                if let Some(exit) = Self::terminal_event(tray, sources)? {
                    return Ok(exit);
                }
                if let Some(worker) = runtime.commands().take_fatal() {
                    return Err(WaitCoreEventsError::WorkerFailed { worker });
                }
            }
            if let Some(effective) = runtime.ui_commands.take_settings_change() {
                self.handle_ui_command(UiCommand::SettingsChanged(effective), tray, runtime);
            }
            while let Ok(command) = runtime.ui_commands.try_recv() {
                self.handle_ui_command(command, tray, runtime);
            }
            while let Ok(command) = runtime.commands().try_recv() {
                let open_review = match &command {
                    MainCommand::Selfreg(publication) => {
                        let current = self
                            .selfreg
                            .as_ref()
                            .is_none_or(|previous| publication.version >= previous.version);
                        current
                            && match publication.intent {
                                crate::core::app::SelfregIntent::OpenReview => true,
                                crate::core::app::SelfregIntent::ToastExpired => {
                                    publication.review.is_some()
                                }
                                _ => false,
                            }
                    }
                    _ => false,
                };
                self.handle_main_command(command, tray, status, sources)?;
                if open_review {
                    self.pending_review = self.selfreg.as_ref().map(|p| {
                        if p.intent == crate::core::app::SelfregIntent::ToastExpired {
                            return quartz_protocol::selfreg::SelfregOpenReview::Handled;
                        }
                        p.review
                            .as_ref()
                            .and_then(|r| {
                                Some(quartz_protocol::selfreg::SelfregOpenReview::Pending {
                                    preselect_allow: r.action
                                        == crate::core::app::selfreg::toast::Action::OpenAllow,
                                    object: quartz_protocol::selfreg::ProtocolObjectId(
                                        r.chain.clone().into(),
                                    ),
                                    generation: quartz_protocol::selfreg::ChainGeneration(
                                        r.generation,
                                    ),
                                    event_uuid: quartz_protocol::selfreg::SelfregRequestUuid(
                                        r.event.clone().into(),
                                    ),
                                    version: quartz_protocol::selfreg::SelfregVersion(
                                        u64::try_from(r.version).ok()?,
                                    ),
                                })
                            })
                            .unwrap_or(quartz_protocol::selfreg::SelfregOpenReview::PendingList)
                    });
                    self.open_ui(tray, status, runtime);
                }
            }
            self.hooks = sources.hook_health();
            self.poll_annotation();
            if let Some(reply) = &mut self.chain_reply {
                match reply.try_recv() {
                    Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
                    result => {
                        if !matches!(result, Ok(Ok(_))) {
                            tracing::warn!(?result, "could not save tray hotkey chain");
                        }
                        self.chain_reply = None;
                    }
                }
            }
            self.refresh_tray(tray, status, TrayRefresh::Capture);
            loop {
                let events = tray.commands();
                if let Some(exit) = Self::terminal_event(tray, sources)? {
                    return Ok(exit);
                }
                if let Some(worker) = runtime.commands().take_fatal() {
                    return Err(WaitCoreEventsError::WorkerFailed { worker });
                }
                if events.is_empty() {
                    break;
                }
                for event in events {
                    if let Some(exit) =
                        self.handle_tray_command(event, tray, status, sources, runtime)?
                    {
                        return Ok(exit);
                    }
                }
                // Native dispatch can enqueue another batch of semantic commands.
            }
            let now = std::time::Instant::now();
            if !self.embedding
                && let Err(error) = self
                    .ui
                    .ensure_resident(now, || process::UiProcess::launch(LaunchIntent::Resident))
            {
                tracing::error!(%error, "could not launch resident UI; retry scheduled");
            }
            if let Some(control) = self.ui.expire_prewarm(now) {
                runtime.target_ui(control.connection, control.op);
            }
            let handles = [
                wake.raw(),
                self.ui
                    .process()
                    .map_or(wake.raw(), |process| process.raw()),
            ];
            let handles = if self.ui.process().is_some() {
                handles.as_slice()
            } else {
                &handles[..MAIN_WAKE_HANDLE_COUNT]
            };
            let logical_day = status.advance_logical_day(
                RefreshLogicalDay::CheckDeadline,
                &sources::SystemClock,
                jiff::tz::TimeZone::try_system,
            );
            if logical_day.transition == LogicalDayTransition::Changed {
                runtime.writes().request_title_purge();
            }
            let logical_wait = logical_day.wait;
            let wait = match logical_wait {
                Some(logical) => Some(
                    self.ui
                        .prewarm_wait(now)
                        .map_or(logical, |prewarm| logical.min(prewarm)),
                ),
                None => self.ui.prewarm_wait(now),
            };
            let wait = match self.ui.resident_wait(now) {
                Some(resident) => Some(wait.map_or(resident, |other| other.min(resident))),
                None => wait,
            };
            let wait_ms = Self::logical_day_wait(wait);
            // SAFETY: The optional process handle stays owned throughout the wait. Waiting for any
            // message or process exit on this thread needs neither polling nor a worker thread.
            let result = unsafe {
                WindowsAndMessaging::MsgWaitForMultipleObjects(
                    Some(handles),
                    false,
                    wait_ms,
                    QS_ALLINPUT,
                )
            };
            if result == WAIT_FAILED {
                return Err(windows::core::Error::from_thread()).context(wait_error::WaitSnafu);
            }
            if handles.len() > MAIN_WAKE_HANDLE_COUNT
                && result.0
                    == WAIT_OBJECT_0.0
                        + u32::try_from(MAIN_WAKE_HANDLE_COUNT).expect("wait index fits DWORD")
            {
                if let Some(process) = self.ui.process() {
                    process.log_exit();
                }
                let outcome = self.ui.exited(std::time::Instant::now());
                outcome.log_ui_exit();
                if outcome == ExitUi::OpenRequested {
                    self.open_ui(tray, status, runtime);
                } else {
                    self.ui_open_started = None;
                    self.refresh_tray(tray, status, TrayRefresh::UiExited);
                }
            }
        }
    }
    fn exit_before_work(
        terminal: impl FnOnce() -> Result<Option<CoreExit>, WaitCoreEventsError>,
        wake_failure: impl FnOnce() -> Option<ports::WakeMainThreadError>,
    ) -> Result<Option<CoreExit>, WaitCoreEventsError> {
        if let Some(exit) = terminal()? {
            return Ok(Some(exit));
        }
        if let Some(source) = wake_failure() {
            return Err(WaitCoreEventsError::Wake { source });
        }
        Ok(None)
    }
    fn terminal_event(
        tray: &Tray,
        sources: &Sources,
    ) -> Result<Option<CoreExit>, WaitCoreEventsError> {
        match tray.take_terminal().or_else(|| sources.take_terminal()) {
            Some(tray::window::CoreEvent::EndSession) => Ok(Some(CoreExit::SessionEnded)),
            Some(tray::window::CoreEvent::Fatal(failure)) => {
                Err(WaitCoreEventsError::Callback { failure })
            }
            Some(_) => unreachable!("only terminal events are taken"),
            None => Ok(None),
        }
    }
    fn refresh_logical_day(&self, status: &StatusPublisher, change: RefreshLogicalDay) {
        if matches!(change, RefreshLogicalDay::ResetZone) {
            jiff::tz::reset_system_time_zone_cache();
            if let Some(versions) = &self.versions {
                versions.refresh();
            }
        }
        status.request_logical_day(change);
    }
    fn logical_day_wait(wait: Option<std::time::Duration>) -> u32 {
        match wait {
            Some(wait) => {
                // Win32 waits use whole milliseconds; round up so a future deadline never polls.
                let milliseconds = wait
                    .as_nanos()
                    .div_ceil(std::time::Duration::from_millis(1).as_nanos());
                u32::try_from(milliseconds)
                    .unwrap_or(MAX_LOGICAL_DAY_WAIT)
                    .min(MAX_LOGICAL_DAY_WAIT)
            }
            None => INFINITE,
        }
    }
    fn handle_ui_command(&mut self, command: UiCommand, tray: &mut Tray, runtime: &CoreRuntime) {
        let status = &runtime.status;
        match command {
            UiCommand::Open => self.open_ui(tray, status, runtime),
            UiCommand::Registered {
                connection,
                pid,
                state,
                registered_at,
            } => {
                match self.ui.register(
                    connection,
                    crate::ipc::registry::UiPeer { pid, state },
                    registered_at,
                    process::UiProcess::adopt,
                ) {
                    Ok(RegisterUi::Accepted { replay }) => {
                        tracing::info!(%pid, ?state, "UI connection registered");
                        if let Some(control) = replay {
                            self.send_ui(control, runtime);
                        }
                    }
                    Ok(RegisterUi::Ignored) => tracing::warn!(
                        ?connection,
                        %pid,
                        "ignored UI registration while another UI process is tracked"
                    ),
                    Err(error) => tracing::warn!(%error, %pid, "could not adopt registered UI"),
                }
                self.refresh_tray(tray, status, TrayRefresh::Capture);
            }
            UiCommand::Unregistered { connection } => {
                let outcome = self.ui.unregister(connection);
                outcome.log_ui_exit();
                if matches!(outcome, ExitUi::Closed | ExitUi::PendingShowLost) {
                    self.ui_open_started = None;
                }
                self.refresh_tray(tray, status, TrayRefresh::UiExited);
            }
            UiCommand::Hidden { connection } => {
                if let Some(control) = self.ui.hidden(connection) {
                    self.send_ui(control, runtime);
                }
                self.refresh_tray(tray, status, TrayRefresh::Capture);
            }
            UiCommand::SettingsChanged(effective) => {
                let resident = self.resident_policy(effective.resident.enabled);
                if let Some(control) = self
                    .ui
                    .configure_resident(resident, std::time::Instant::now())
                {
                    self.send_ui(control, runtime);
                }
                status.apply_ui_settings(effective, |language| {
                    if let Err(error) = tray.set_language(language) {
                        tracing::error!(%error, "could not update tray language");
                    }
                });
                self.refresh_tray(tray, status, TrayRefresh::Capture);
            }
            UiCommand::FirstFrame { connection } => {
                self.ui.first_frame(connection);
                if !self.ui.opening()
                    && let Some(started) = self.ui_open_started.take()
                {
                    tracing::info!(click_to_first_frame_ms = %started.elapsed().as_millis(), "UI first frame acknowledged");
                }
                self.refresh_tray(tray, status, TrayRefresh::FirstFrame);
            }
        }
    }
    fn handle_main_command(
        &mut self,
        command: MainCommand,
        tray: &mut Tray,
        status: &StatusPublisher,
        sources: &mut Sources,
    ) -> Result<(), WaitCoreEventsError> {
        match command {
            MainCommand::Selfreg(publication) => {
                if self
                    .selfreg
                    .as_ref()
                    .is_none_or(|previous| publication.version >= previous.version)
                {
                    if let Some(port) = &self.hotkey_port {
                        port.record_hotkeys(
                            tray.sync_hotkeys(
                                &publication.settings,
                                publication.snapshot.as_deref(),
                            ),
                        );
                        self.toasts
                            .publish(&publication, status.ui_settings().ui_language, port);
                    }
                    self.selfreg = Some(publication);
                }
            }
            MainCommand::ClockChanged => {
                self.refresh_logical_day(status, RefreshLogicalDay::ResetZone)
            }
            MainCommand::DayOffsetChanged { offset } => {
                self.refresh_logical_day(status, RefreshLogicalDay::SetOffset(offset))
            }
            MainCommand::IdleAvailability(change) => self.annotation.observe(change),
            MainCommand::PolicyChanged => {
                if let Some(summary) = &self.summary {
                    summary.request();
                }
            }
            MainCommand::CaptureSnapshot {
                state,
                foreground,
                timed,
            } => {
                self.capture = Some(state);
                status.publish_capture(self.capture.as_ref(), self.persistence, foreground, timed);
            }
            MainCommand::Persistence(state) => {
                self.persistence = state;
                status.publish(self.capture.as_ref(), self.persistence);
            }
            MainCommand::Fatal(worker) => {
                tracing::error!(?worker, "stopping core after worker failure");
                return Err(WaitCoreEventsError::WorkerFailed { worker });
            }
            MainCommand::Effect(effect) => self.handle_capture_effect(effect, sources)?,
        }
        self.hooks = sources.hook_health();
        self.refresh_tray(tray, status, TrayRefresh::Capture);
        Ok(())
    }
    fn handle_capture_effect(
        &mut self,
        effect: CaptureEffect,
        sources: &mut Sources,
    ) -> Result<(), WaitCoreEventsError> {
        if sources.is_stopped() {
            return Ok(());
        }
        match effect {
            CaptureEffect::StateChanged(_) => {
                unreachable!("state arrives through CaptureSnapshot")
            }
            CaptureEffect::ScheduleTimer(timer) => {
                sources.timer(timer).context(wait_error::ObserveSnafu)?
            }
            CaptureEffect::QuerySession => {
                sources.query_session().context(wait_error::ObserveSnafu)?
            }
            CaptureEffect::CheckIdle => sources.check_idle().context(wait_error::ObserveSnafu)?,
            CaptureEffect::UntriggeredChange {
                previous_window,
                reviewed_window,
            } => {
                tracing::debug!(
                    previous_hwnd = ?previous_window.map(|window| window.get()),
                    reviewed_hwnd = ?reviewed_window.map(|window| window.get()),
                    "foreground review window comparison"
                );
                self.untriggered_changes = self.untriggered_changes.saturating_add(1);
                tracing::info!(
                    untriggered_changes = self.untriggered_changes,
                    "foreground fallback review detected an untriggered change"
                );
            }
            CaptureEffect::IdleSampleFailed(error) => {
                tracing::warn!(%error, "idle sample was rejected")
            }
            CaptureEffect::RebindHooks { target } => sources
                .foreground(foreground::ForegroundCommand::Rebind { target })
                .context(wait_error::ObserveSnafu)?,
            CaptureEffect::ReviewForeground => sources
                .foreground(foreground::ForegroundCommand::Review)
                .context(wait_error::ObserveSnafu)?,
            CaptureEffect::FallbackReviewForeground => sources
                .foreground(foreground::ForegroundCommand::FallbackReview)
                .context(wait_error::ObserveSnafu)?,
            CaptureEffect::DiscardQueuedObservations => {
                // The capture worker has already discarded the queue before publishing this effect.
                tracing::trace!("capture worker discarded queued observations");
            }
            CaptureEffect::PolicyExpired(kind) => {
                if let Some(summary) = &self.summary {
                    summary.request();
                }
                // CaptureCore has applied expiration and requested the necessary fresh observations.
                tracing::trace!(?kind, "capture policy expired");
            }
        }
        Ok(())
    }
    fn handle_tray_command(
        &mut self,
        event: TrayCommand,
        tray: &mut Tray,
        status: &StatusPublisher,
        sources: &mut Sources,
        runtime: &CoreRuntime,
    ) -> Result<Option<CoreExit>, WaitCoreEventsError> {
        match event {
            TrayCommand::Selfreg(command) => {
                use tray::selfreg_menu::Command;
                match command {
                    Command::Review(activation) => {
                        if let Err(error) = runtime.selfreg().toast(activation) {
                            tracing::warn!(kind = ?error.kind, "tray review request was not admitted");
                        }
                    }
                    Command::SwitchChain(object) => {
                        let request = crate::persistence::dispatch::WriteRequest::SettingsSet(
                            quartz_protocol::settings::SettingsSetRequest {
                                selfreg: Some(quartz_protocol::settings::SelfregUpdate {
                                    hotkey_chain: Some(Some(object)),
                                    ..Default::default()
                                }),
                                ..Default::default()
                            },
                        );
                        match runtime.writes().submit(request) {
                            Ok(reply) => self.chain_reply = Some(reply),
                            Err(error) => {
                                tracing::warn!(kind = ?error.kind, "could not admit tray hotkey chain change")
                            }
                        }
                    }
                    Command::Write(target) => {
                        if target.action == crate::core::app::selfreg::tray::Action::Abandon {
                            use windows::Win32::UI::WindowsAndMessaging::{
                                IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO, MessageBoxW,
                            };
                            let language = match status.ui_settings().ui_language {
                                quartz_protocol::state::UiLanguage::English => {
                                    quartz_i18n::Language::English
                                }
                                quartz_protocol::state::UiLanguage::SimplifiedChinese => {
                                    quartz_i18n::Language::SimplifiedChinese
                                }
                            };
                            let text = quartz_i18n::MessageKey::new("tray.selfreg.abandon_confirm")
                                .in_language(language);
                            let title = quartz_i18n::MessageKey::new("tray.selfreg.abandon")
                                .in_language(language);
                            // SAFETY: Both strings live through the modal call on the main thread.
                            if unsafe {
                                MessageBoxW(
                                    None,
                                    &windows::core::HSTRING::from(text.as_ref()),
                                    &windows::core::HSTRING::from(title.as_ref()),
                                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                                )
                            } != IDYES
                            {
                                return Ok(None);
                            }
                        }
                        match windows::core::GUID::new()
                            .map(|guid| format!("{guid:?}").to_ascii_lowercase())
                        {
                            Ok(uuid) => {
                                let request = crate::core::app::selfreg::tray::TrayRequest {
                                    target,
                                    uuid: uuid.parse().expect("canonical request uuid"),
                                };
                                if let Err(error) =
                                    runtime
                                        .selfreg()
                                        .submit(crate::core::app::SelfregAction::Tray(Box::new(
                                            request,
                                        )))
                                {
                                    tracing::warn!(%error, "tray selfreg request was not admitted");
                                }
                            }
                            Err(error) => {
                                tracing::warn!(%error, "could not create tray request identity")
                            }
                        }
                    }
                }
            }
            TrayCommand::Hotkey(message) => {
                match windows::core::GUID::new().and_then(|guid| {
                    format!("{guid:?}")
                        .to_ascii_lowercase()
                        .parse()
                        .map_err(|_| {
                            windows::core::Error::from_hresult(windows::core::HRESULT(
                                0x80070057u32 as i32,
                            ))
                        })
                }) {
                    Ok(uuid) => {
                        if let Err(error) = tray.dispatch_hotkey(message, uuid, &runtime.selfreg())
                        {
                            tracing::warn!(%error, "hotkey request was not admitted");
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "could not create hotkey request identity")
                    }
                }
            }
            TrayCommand::CalendarChanged => {
                self.refresh_logical_day(status, RefreshLogicalDay::ResetZone)
            }
            TrayCommand::Fatal(failure) => return Err(WaitCoreEventsError::Callback { failure }),
            TrayCommand::Exit => return Ok(Some(CoreExit::UserExit)),
            TrayCommand::EndSession => return Ok(Some(CoreExit::SessionEnded)),
            TrayCommand::Deadline(at) => {
                sources.fired(at).context(wait_error::ObserveSnafu)?;
                self.hooks = sources.hook_health();
                self.refresh_tray(tray, status, TrayRefresh::Capture);
            }
            TrayCommand::OpenUi => self.open_ui(tray, status, runtime),
            TrayCommand::Hover => {
                let now = std::time::Instant::now();
                let settings = status.ui_settings().prewarm;
                if self.ui.prewarm_available(now, settings.enabled)
                    && let Some(power) = self.power.read(PowerSource::read, |error| {
                        tracing::warn!(%error, "could not read power source; skipping prewarm");
                    })
                    && let Err(error) = self.ui.hover(now, settings, power, || {
                        process::UiProcess::launch(LaunchIntent::Prewarm)
                    })
                {
                    tracing::warn!(%error, "could not launch prewarm UI");
                }
            }
            TrayCommand::Annotate(choice) => self.submit_annotation(choice, runtime),
            TrayCommand::Timed(command) => {
                if let Err(error) = runtime.timed.call(command) {
                    tracing::warn!(kind = ?error.kind, "could not admit tray timed policy command");
                }
            }
        }
        Ok(None)
    }
    fn submit_annotation(
        &mut self,
        choice: crate::core::app::annotation::AnnotationChoice,
        runtime: &CoreRuntime,
    ) {
        if self.annotation_reply.is_some() {
            return;
        }
        let Some(period) = self
            .annotation
            .visible(jiff::Timestamp::now().as_millisecond())
        else {
            return;
        };
        let uuid = match windows::core::GUID::new() {
            Ok(uuid) => match format!("{uuid:?}").parse() {
                Ok(uuid) => quartz_protocol::annotations::AnnotationId(uuid),
                Err(error) => {
                    tracing::warn!(%error, "could not encode annotation identity");
                    return;
                }
            },
            Err(error) => {
                tracing::warn!(%error, "could not create annotation identity");
                return;
            }
        };
        let request = crate::persistence::dispatch::WriteRequest::Annotations(
            crate::persistence::dispatch::AnnotationWrite::Create(choice.request(period, uuid)),
        );
        match runtime.writes().submit(request) {
            Ok(reply) => self.annotation_reply = Some(PendingAnnotation { period, reply }),
            Err(error) => tracing::warn!(kind = ?error.kind, "could not admit tray annotation"),
        }
    }
    fn poll_annotation(&mut self) {
        let Some(pending) = &mut self.annotation_reply else {
            return;
        };
        match pending.reply.try_recv() {
            Ok(Ok(_)) => self.annotation.completed(pending.period),
            Ok(Err(error)) => tracing::warn!(kind = ?error.kind, "could not save tray annotation"),
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                tracing::warn!("tray annotation writer stopped before replying")
            }
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => return,
        }
        self.annotation_reply = None;
    }
    fn refresh_tray(&self, tray: &mut Tray, status: &StatusPublisher, refresh: TrayRefresh) {
        let snapshot = status.subscribe().borrow().snapshot();
        tray.set_content(tray::TrayContent {
            selfreg: self.selfreg.clone().filter(|p| {
                p.settings.enabled == quartz_protocol::settings::SelfregEnabled::Enabled
            }),
            summary: self.summary.as_ref().and_then(|summary| summary.latest()),
            foreground: snapshot.foreground,
            browser_count: snapshot.browser_streams.len(),
            idle: if self.annotation_reply.is_none() {
                self.annotation
                    .visible(jiff::Timestamp::now().as_millisecond())
            } else {
                None
            },
        });
        let tooltip = if self.ui.opening() {
            TrayTooltip::Opening
        } else {
            TrayTooltip::Ready
        };
        let mut state = TrayState::from_status(status.stop_reason(), tooltip)
            .with_timed(status.timed_policies(), status.ui_settings().locale);
        if self.hooks == foreground::HookHealth::Degraded {
            state.icon = TrayIconState::Warning;
        }
        state.badge = tray::selfreg_menu::indicator(self.selfreg.as_ref()).badge();
        if let Err(error) = tray.update(state) {
            match refresh {
                TrayRefresh::Startup => tracing::error!(?error, "could not update tray state"),
                TrayRefresh::FirstFrame => {
                    tracing::warn!(%error, "could not restore tray after UI first frame")
                }
                TrayRefresh::Capture => {
                    tracing::error!(%error, "could not update capture tray state")
                }
                TrayRefresh::UiExited => tracing::error!(?error, "could not restore tray tooltip"),
                TrayRefresh::UiOpening => tracing::error!(?error, "could not set opening tooltip"),
            }
        }
    }
    fn send_ui(&mut self, control: UiControl, runtime: &CoreRuntime) {
        if control.op == quartz_protocol::ControlOp::UiShutdown {
            runtime.target_ui(control.connection, control.op);
            return;
        }
        // SAFETY: The PID belongs to the authenticated, currently registered UI process.
        let permission =
            unsafe { WindowsAndMessaging::AllowSetForegroundWindow(control.pid.raw()) };
        if let Err(error) = permission {
            tracing::warn!(%error, pid = %control.pid, "could not grant UI foreground permission");
        }
        if let Some(review) = self.pending_review.take() {
            runtime.target_ui_review(control.connection, control.op, review);
        } else {
            runtime.target_ui(control.connection, control.op);
        }
    }
    fn open_ui(&mut self, tray: &mut Tray, status: &StatusPublisher, runtime: &CoreRuntime) {
        if self.embedding {
            self.embedding = false;
            if let Some(control) = self.ui.configure_resident(
                status.ui_settings().resident.enabled,
                std::time::Instant::now(),
            ) {
                self.send_ui(control, runtime);
            }
        }
        self.ui_open_started
            .get_or_insert_with(std::time::Instant::now);
        match self.ui.open(std::time::Instant::now(), || {
            process::UiProcess::launch(LaunchIntent::Show)
        }) {
            Ok(Some(control)) => self.send_ui(control, runtime),
            Ok(None) => {}
            Err(error) => {
                self.ui_open_started = None;
                tracing::error!(?error, "could not launch UI");
            }
        }
        self.refresh_tray(tray, status, TrayRefresh::UiOpening);
    }
}

impl TrayState {
    fn with_timed(
        mut self,
        timed: quartz_protocol::timed::TimedPolicies,
        locale: Option<quartz_protocol::state::LocaleSettings>,
    ) -> Self {
        self.timed = timed;
        if self.icon != TrayIconState::Warning {
            if let Some(until_utc_ms) = timed.pause_until_utc_ms {
                self.tooltip = TrayTooltip::Paused {
                    until_utc_ms,
                    hour_cycle: locale.map(|value| value.hour_cycle),
                };
                self.icon = TrayIconState::Grey;
            } else if self.icon != TrayIconState::Grey && timed.privacy_mode.is_some() {
                self.icon = TrayIconState::Private;
            }
        }
        self
    }

    fn from_status(
        reason: Option<quartz_protocol::status::StopReason>,
        normal: TrayTooltip,
    ) -> Self {
        use quartz_protocol::status::StopReason;
        let tooltip = match reason {
            Some(StopReason::PersistenceFailed) => TrayTooltip::PersistenceFailed,
            Some(StopReason::SessionUnavailable) => TrayTooltip::SessionUnavailable,
            Some(StopReason::CaptureGap) => TrayTooltip::CaptureGap,
            None
            | Some(
                StopReason::Starting
                | StopReason::Locked
                | StopReason::Disconnected
                | StopReason::Suspended
                | StopReason::Paused
                | StopReason::NoForeground
                | StopReason::Ended,
            ) => {
                return Self {
                    badge: Default::default(),
                    icon: if matches!(
                        reason,
                        Some(
                            StopReason::Paused
                                | StopReason::Locked
                                | StopReason::Suspended
                                | StopReason::Disconnected
                        )
                    ) {
                        TrayIconState::Grey
                    } else {
                        TrayIconState::Normal
                    },
                    tooltip: normal,
                    timed: quartz_protocol::timed::TimedPolicies::default(),
                };
            }
        };
        Self {
            badge: Default::default(),
            icon: TrayIconState::Warning,
            tooltip,
            timed: quartz_protocol::timed::TimedPolicies::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn settled_session_preempts_a_concurrent_native_wake_failure() {
        let exit = CoreProcess::exit_before_work(
            || Ok(Some(CoreExit::SessionEnded)),
            || panic!("settled session must not read a wake failure"),
        );
        assert!(matches!(exit, Ok(Some(CoreExit::SessionEnded))));
    }

    #[test]
    fn logical_day_wait_clamps_finite_values_below_the_infinite_sentinel() {
        use std::time::Duration;
        assert_eq!(CoreProcess::logical_day_wait(Some(Duration::ZERO)), 0);
        assert_eq!(
            CoreProcess::logical_day_wait(Some(Duration::from_nanos(1))),
            1
        );
        assert_eq!(
            CoreProcess::logical_day_wait(Some(Duration::from_millis(1))),
            1
        );
        assert_eq!(
            CoreProcess::logical_day_wait(Some(Duration::from_millis(u64::from(INFINITE)))),
            MAX_LOGICAL_DAY_WAIT
        );
        assert_eq!(
            CoreProcess::logical_day_wait(Some(Duration::MAX)),
            MAX_LOGICAL_DAY_WAIT
        );
        assert_eq!(CoreProcess::logical_day_wait(None), INFINITE);
    }

    #[test]
    fn offline_web_privacy_keeps_titles_out_of_database_state_logs_and_tray() {
        use crate::store::capture::test_support::{at, foreground};
        use quartz_domain::{capture::*, rules::Field};
        for field in [Field::Domain, Field::TabTitle, Field::BrowserProfile] {
            let log = tempfile::NamedTempFile::new().expect("isolated log");
            let subscriber = tracing_subscriber::fmt()
                .with_max_level(tracing::Level::TRACE)
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(log.reopen().expect("log writer")))
                .finish();
            tracing::subscriber::with_default(subscriber, || {
                let mut fixture = Fixture::new(at(0));
                fixture.hide_web_field(field);
                fixture.persist(
                    at(0),
                    CaptureEvent::Session(SessionStatus::Ready(Default::default())),
                );
                let mut event = foreground(1, "offline browser secret");
                if let CaptureEvent::Foreground {
                    foreground: Foreground::Window { privacy, .. },
                    ..
                } = &mut event
                {
                    privacy.browser = BrowserContext::Offline;
                }
                fixture.persist(at(10), event);
                let IntervalFact::Window { fields, .. } = fixture.recovered_foreground() else {
                    panic!("persisted window");
                };
                assert_eq!(fields.level, CaptureLevel::TitleHidden);
                assert_eq!(fields.title, None);
                let publisher = crate::core::app::ports::status::StatusPublisher::new(
                    quartz_protocol::InstanceId("offline-privacy".into()),
                );
                publisher.publish_snapshot(
                    Some(&fixture.core.state()),
                    PersistenceState::Ready,
                    fixture.core.foreground_view(),
                );
                let wire = serde_json::to_value(publisher.subscribe().borrow().snapshot())
                    .expect("state body");
                assert_eq!(wire["foreground"]["title"], serde_json::Value::Null);
                assert_eq!(wire["foreground"]["interval_start_utc_ms"], 10);
                assert_eq!(wire["foreground"]["app"]["value"], "c:\\app.exe");
                assert!(!wire.to_string().contains("offline browser secret"));
                let tray = TrayState::from_status(publisher.stop_reason(), TrayTooltip::Ready);
                assert_eq!(tray.icon, TrayIconState::Normal);
                assert_eq!(tray.tooltip, TrayTooltip::Ready);
                assert!(!format!("{tray:?}").contains("offline browser secret"));
            });
            let logged = std::fs::read_to_string(log.path()).expect("read trace log");
            assert!(!logged.contains("offline browser secret"));
        }
    }

    #[test]
    fn published_stop_reasons_preserve_tray_appearance() {
        use quartz_protocol::status::StopReason;
        for reason in [
            None,
            Some(StopReason::Starting),
            Some(StopReason::Locked),
            Some(StopReason::Disconnected),
            Some(StopReason::Suspended),
            Some(StopReason::Paused),
            Some(StopReason::NoForeground),
            Some(StopReason::Ended),
        ] {
            for tooltip in [TrayTooltip::Ready, TrayTooltip::Opening] {
                let state = TrayState::from_status(reason, tooltip);
                assert_eq!(
                    state.icon,
                    if matches!(
                        reason,
                        Some(
                            StopReason::Paused
                                | StopReason::Locked
                                | StopReason::Suspended
                                | StopReason::Disconnected
                        )
                    ) {
                        TrayIconState::Grey
                    } else {
                        TrayIconState::Normal
                    }
                );
                assert_eq!(state.tooltip, tooltip);
            }
        }
        for reason in [
            StopReason::PersistenceFailed,
            StopReason::SessionUnavailable,
            StopReason::CaptureGap,
        ] {
            let state = TrayState::from_status(Some(reason), TrayTooltip::Opening);
            assert_eq!(state.icon, TrayIconState::Warning);
            let expected = match reason {
                StopReason::PersistenceFailed => TrayTooltip::PersistenceFailed,
                StopReason::SessionUnavailable => TrayTooltip::SessionUnavailable,
                StopReason::CaptureGap => TrayTooltip::CaptureGap,
                _ => unreachable!("warning fixtures"),
            };
            assert_eq!(state.tooltip, expected);
        }
    }

    use windows::Win32::Foundation::ERROR_ACCESS_DENIED;

    #[test]
    fn message_loop_failure_settles_at_current_time_and_preserves_error() {
        let result = Err::<CoreExit, _>(WaitCoreEventsError::WorkerFailed {
            worker: Worker::Capture,
        });
        let exit = CoreExit::from_loop(&result);
        assert_eq!(exit.runtime_exit(), RuntimeExit::Shutdown);
        assert!(result.is_err(), "the message-loop error still propagates");
        assert_eq!(CoreExit::Shutdown.runtime_exit(), RuntimeExit::Shutdown);
        assert_eq!(CoreExit::UserExit.runtime_exit(), RuntimeExit::UserExit);
    }

    #[test]
    fn conflicting_session_reaches_the_startup_report() {
        let report = RunCoreError::OtherSession {
            session_id: Some(2),
        }
        .report();
        assert_eq!(report.code, CoreErrorCode::OtherSession);
        assert_eq!(report.diagnostics.session_id, Some(2));
    }

    #[test]
    fn toast_embedding_startup_failure_reports_without_launching_error_ui() {
        let mut process = CoreProcess::new();
        process.embedding = true;
        let mut diagnostics = 0;
        let exit = process.report_startup_failure(
            &RunCoreError::OtherSession {
                session_id: Some(2),
            },
            |_| -> Result<(), std::io::Error> {
                panic!("background activation must not launch UI")
            },
            |_| diagnostics += 1,
        );
        assert_eq!(exit, ExitCode::FAILURE);
        assert_eq!(diagnostics, 1);
    }
    #[test]
    fn toast_embedding_has_no_resident_launch_deadline_until_explicit_open() {
        let mut process = CoreProcess::new();
        process.embedding = true;
        let now = std::time::Instant::now();
        let resident = process.resident_policy(quartz_protocol::settings::ResidentEnabled::Enabled);
        process.ui.configure_resident(resident, now);
        assert!(process.ui.resident_wait(now).is_none());
        process
            .ui
            .ensure_resident(now, || -> Result<process::UiProcess, std::io::Error> {
                panic!("background activation must not launch resident UI")
            })
            .expect("no launch");
        process.embedding = false;
        assert_eq!(
            process.resident_policy(quartz_protocol::settings::ResidentEnabled::Enabled),
            quartz_protocol::settings::ResidentEnabled::Enabled
        );
    }
    #[test]
    fn failures_before_core_logging_report_startup_and_error_ui_causes() {
        let errors = [
            RunCoreError::DataDirectory {
                source: crate::data_directory::ResolveDataDirectoryError,
            },
            RunCoreError::InitLog {
                source: logging::InitFileLogError::CreateDirectory {
                    target: logging::LogTarget::Core,
                    path: "injected-log-path".into(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "injected core log failure",
                    ),
                },
            },
        ];
        for error in errors {
            let mut diagnostics = Vec::new();
            let exit = CoreProcess::new().report_startup_failure(
                &error,
                |_| Err(std::io::Error::other("injected error UI launch failure")),
                |error| diagnostics.push(snafu::Report::from_error(error).to_string()),
            );
            assert_eq!(exit, ExitCode::FAILURE);
            assert_eq!(diagnostics.len(), 2);
            assert_eq!(
                diagnostics[0],
                snafu::Report::from_error(&error).to_string()
            );
            assert!(diagnostics[1].contains("injected error UI launch failure"));
        }
    }

    #[test]
    fn startup_error_preserves_win32_cause_and_call_name() {
        let code = ERROR_ACCESS_DENIED.to_hresult();
        let instance_error = AcquireInstanceError::OpenProcessToken {
            source: windows::core::Error::from_hresult(code),
        };
        let error = Err::<(), _>(instance_error)
            .context(AcquireInstanceSnafu)
            .expect_err("instance acquisition failure must reach the startup error");
        assert!(matches!(error, RunCoreError::AcquireInstance { .. }));
        let instance_source = error.source().expect("instance acquisition source");
        assert!(
            instance_source.to_string().contains("OpenProcessToken"),
            "Win32 call context"
        );
        let source = instance_source
            .source()
            .and_then(|source| source.downcast_ref::<windows::core::Error>())
            .expect("original Windows error source");
        assert_eq!(source.code(), code, "original Windows error code");
    }

    #[test]
    fn startup_error_wraps_file_log_error_without_redefining_it() {
        let path = std::path::PathBuf::from(r"C:\Quartz\logs");
        let log_error = logging::InitFileLogError::CreateDirectory {
            target: logging::LogTarget::Core,
            path: path.clone(),
            source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        };
        let error = Err::<(), _>(log_error)
            .context(InitLogSnafu)
            .expect_err("log failure reaches core startup");
        let source = error
            .source()
            .and_then(|source| source.downcast_ref::<logging::InitFileLogError>())
            .expect("original file log error");
        assert!(
            matches!(source, logging::InitFileLogError::CreateDirectory { path: failed_path, .. } if failed_path == &path)
        );
        assert_eq!(
            source
                .source()
                .and_then(|source| source.downcast_ref::<std::io::Error>())
                .expect("original I/O cause")
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }
    #[test]
    fn annotation_reply_poll_preserves_failed_prompt_and_clears_successful_prompt() {
        use crate::core::app::annotation::{IdleAvailability, MIN_ANNOTATION_IDLE_MS};
        use crate::store::capture::test_support::at;
        use quartz_domain::capture::{AvailabilityEndReason, RowId};
        let mut process = CoreProcess::new();
        let id = RowId::from_persisted(1);
        process
            .annotation
            .observe(IdleAvailability::Opened { id, start: at(0) });
        process.annotation.observe(IdleAvailability::Closed {
            id,
            at: at(u64::try_from(MIN_ANNOTATION_IDLE_MS).expect("idle duration")),
            reason: AvailabilityEndReason::Resumed,
        });
        let period = process
            .annotation
            .visible(MIN_ANNOTATION_IDLE_MS)
            .expect("idle prompt");
        let (reply, received) = tokio::sync::oneshot::channel();
        process.annotation_reply = Some(PendingAnnotation {
            period,
            reply: received,
        });
        process.poll_annotation();
        assert!(
            process.annotation_reply.is_some(),
            "pending writer never blocks polling"
        );
        reply
            .send(Err(quartz_protocol::ProtocolError::new(
                quartz_protocol::ErrorKind::Busy,
            )))
            .expect("error reply");
        process.poll_annotation();
        assert!(process.annotation_reply.is_none());
        assert_eq!(
            process.annotation.visible(MIN_ANNOTATION_IDLE_MS),
            Some(period)
        );
        let (reply, received) = tokio::sync::oneshot::channel();
        process.annotation_reply = Some(PendingAnnotation {
            period,
            reply: received,
        });
        reply
            .send(Ok(
                crate::persistence::dispatch::WriteResponse::Annotations(
                    quartz_protocol::annotations::AnnotationsResponse {
                        entities: Vec::new(),
                    },
                ),
            ))
            .expect("committed reply");
        process.poll_annotation();
        assert!(process.annotation_reply.is_none());
        assert!(process.annotation.visible(MIN_ANNOTATION_IDLE_MS).is_none());
    }

    #[test]
    fn timed_tray_mapping_prioritizes_warning_then_grey_then_privacy() {
        use quartz_protocol::{
            state::{HourCycle, LocaleSettings, Weekday},
            status::StopReason,
            timed::{PrivacyMode, TimedPolicies, TimedPrivacyMode},
        };
        let locale = Some(LocaleSettings {
            hour_cycle: HourCycle::H12,
            first_day_of_week: Weekday::Monday,
        });
        let private = TimedPolicies {
            privacy_mode: Some(TimedPrivacyMode {
                mode: PrivacyMode::Private,
                until_utc_ms: 200,
            }),
            ..Default::default()
        };
        let paused = TimedPolicies {
            pause_until_utc_ms: Some(100),
            ..private
        };
        assert_eq!(
            TrayState::from_status(None, TrayTooltip::Ready)
                .with_timed(private, locale)
                .icon,
            TrayIconState::Private
        );
        assert_eq!(
            TrayState::from_status(Some(StopReason::Locked), TrayTooltip::Ready)
                .with_timed(private, locale)
                .icon,
            TrayIconState::Grey
        );
        let state = TrayState::from_status(Some(StopReason::Paused), TrayTooltip::Ready)
            .with_timed(paused, locale);
        assert_eq!(state.icon, TrayIconState::Grey);
        assert_eq!(
            state.tooltip,
            TrayTooltip::Paused {
                until_utc_ms: 100,
                hour_cycle: Some(HourCycle::H12)
            }
        );
        for reason in [
            StopReason::PersistenceFailed,
            StopReason::SessionUnavailable,
            StopReason::CaptureGap,
        ] {
            let state =
                TrayState::from_status(Some(reason), TrayTooltip::Ready).with_timed(paused, locale);
            assert_eq!(state.icon, TrayIconState::Warning);
            assert!(!matches!(state.tooltip, TrayTooltip::Paused { .. }));
            assert_eq!(state.timed, paused);
        }
    }

    #[test]
    fn reset_zone_queues_version_refresh() {
        let mut fixture = crate::store::query::test_support::QueryFixture::new(0);
        let snapshots =
            quartz_domain::rules::registry::RuleRegistry::from_state(Default::default())
                .expect("rules")
                .snapshots();
        let crate::query::versions::VersionChannel { publisher, port } =
            crate::query::versions::VersionPublisher::open(&mut fixture.store, snapshots)
                .expect("versions");
        let status = StatusPublisher::new(quartz_protocol::InstanceId("tz-refresh".into()));
        let mut process = CoreProcess::new();
        process.versions = Some(port);
        process.refresh_logical_day(
            &status,
            RefreshLogicalDay::SetOffset(crate::query::calendar::DayStartOffset::MIDNIGHT),
        );
        assert!(publisher.requests.try_recv().is_err());
        process.refresh_logical_day(&status, RefreshLogicalDay::ResetZone);
        assert!(matches!(
            publisher.requests.try_recv().expect("refresh command"),
            crate::query::versions::VersionCommand::Refresh
        ));
    }
}
