//! Composition root and one teardown path for partial startup and normal exit.

use super::{
    CaptureSender, JoinWorkersError, RequestShutdownError, SHUTDOWN_TIMEOUT, ShutdownPort,
    StartWorkersError, Workers,
    ports::{
        ConnectionId, LogicalDay, QueueUiError, Services, UiCommand, UiCommandChannel, UiCommands,
        UiPort,
        status::StatusPublisher,
        summary::{SummaryPort, SummaryTask},
        timed::TimedPolicyPort,
    },
};
#[cfg(any(windows, test, feature = "test-support"))]
use crate::logging::DataDirectoryLogExt;
use crate::{
    core::{
        foreground::CreateForeground,
        sources::{ClockReader, ReadClockError},
    },
    data_directory::DataDirectory,
    store::{
        self, Store,
        capture::{RunMetadata, WindowsSessionId},
    },
};
use quartz_domain::capture::RunEndReason;
use quartz_protocol::{
    InstanceId,
    startup_error::{CoreError, CoreErrorCode},
    state::{LocaleSettings, UiLanguage},
};
use std::{error::Error, sync::Arc, time::Duration};

pub type CallPlatformPortError = Box<dyn Error + Send + Sync>;

/// Transport startup receives the shutdown budget and application services.
#[derive(Debug)]
pub struct PipePorts {
    pub shutdown_timeout: Duration,
    pub services: Services,
}

pub trait CorePipe: Send {
    fn control(&self, op: quartz_protocol::ControlOp);
    fn target_control(&self, connection: ConnectionId, op: quartz_protocol::ControlOp);
    fn target_control_body(&self, connection: ConnectionId, body: quartz_protocol::ControlBody);
    /// Flushes pending control messages within the transport's shutdown budget and joins I/O.
    fn shutdown(self: Box<Self>) -> Result<(), CallPlatformPortError>;
}

type StartPipePort =
    Box<dyn FnOnce(PipePorts) -> Result<Box<dyn CorePipe>, CallPlatformPortError> + Send>;

pub struct PlatformPorts {
    pub wake: Arc<dyn Fn() + Send + Sync>,
    pub ui_wake: Arc<dyn Fn(UiCommand) -> Result<(), QueueUiError> + Send + Sync>,
    pub clock: Arc<dyn ClockReader>,
    pub session_id: WindowsSessionId,
    pub proposed_device_id: String,
    pub instance_id: InstanceId,
    pub foreground: CreateForeground,
    pub pipe: StartPipePort,
    pub language: quartz_i18n::Language,
    pub locale: Option<LocaleSettings>,
    pub database: super::ports::DatabasePlatformPorts,
    pub icon_extractor: crate::app_icons::IconExtractor,
    pub autostart: Arc<dyn crate::core::autostart::AutostartPort>,
    pub browser_hosts: Arc<dyn crate::core::browser_hosts::BrowserHostsPort>,
}

#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub enum StartCoreError {
    #[snafu(display("could not read logical-day startup clock"))]
    ReadClock { source: ReadClockError },
    #[snafu(display("could not resolve logical day"))]
    ResolveLogicalDay { source: crate::query::RunQueryError },
    #[snafu(display("could not open core database"))]
    OpenStore {
        source: Box<store::OpenStoreError>,
        directory: DataDirectory,
    },
    #[snafu(display("could not load installation identity"))]
    LoadDeviceId { source: store::LoadDeviceIdError },
    #[snafu(display("could not load UI settings"))]
    LoadSettings {
        source: store::settings::AccessSettingError,
    },
    #[snafu(display("could not start capture workers"))]
    StartWorkers { source: StartWorkersError },
    #[snafu(display("could not start core pipe server"))]
    StartPipe { source: CallPlatformPortError },
}
impl StartCoreError {
    pub fn report(&self) -> CoreError {
        if let Self::OpenStore { source, directory } = self {
            match source.startup_failure() {
                store::StartupStoreFailure::NewerDatabase {
                    version,
                    supported,
                    user_version,
                } => {
                    let mut error =
                        CoreError::new(CoreErrorCode::NewerDatabase, directory.available_backups());
                    error.diagnostics.database_version = Some(version.to_owned());
                    error.diagnostics.supported_version = Some(supported.to_owned());
                    error.diagnostics.user_version = Some(user_version);
                    return error;
                }
                store::StartupStoreFailure::MigrationFailed {
                    backup,
                    from_version,
                    to_version,
                } => {
                    let mut error =
                        CoreError::new(CoreErrorCode::MigrationFailed, vec![backup.to_path_buf()]);
                    error.diagnostics.migration_from = Some(from_version.to_owned());
                    error.diagnostics.migration_to = Some(to_version.to_owned());
                    return error;
                }
                store::StartupStoreFailure::Other => {}
            }
        }
        CoreError::new(CoreErrorCode::CoreStartFailed, vec![])
    }
}

#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub enum StopCoreError {
    #[snafu(display("could not stop core pipe server"))]
    StopPipe { source: CallPlatformPortError },
    #[snafu(display("could not read shutdown clock"))]
    ReadClock { source: ReadClockError },
    #[snafu(display("could not request capture shutdown"))]
    RequestShutdown { source: RequestShutdownError },
    #[snafu(display("could not stop capture workers"))]
    StopWorkers { source: JoinWorkersError },
    #[snafu(display("could not stop icon worker"))]
    StopIcons {
        source: crate::app_icons::JoinIconWorkerError,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeExit {
    UserExit,
    Shutdown,
    /// WM_ENDSESSION has already settled both workers through ShutdownPort.
    SessionEnded,
}
impl RuntimeExit {
    fn reason(self) -> RunEndReason {
        match self {
            Self::UserExit => RunEndReason::UserExit,
            Self::Shutdown | Self::SessionEnded => RunEndReason::Shutdown,
        }
    }
}

pub struct CoreRuntime {
    workers: Option<Workers>,
    pipe: Option<Box<dyn CorePipe>>,
    browser_host_registration: Option<std::thread::JoinHandle<()>>,
    browser_hosts_stop: Option<crossbeam_channel::Sender<()>>,
    icons: crate::app_icons::IconPort,
    clock: Arc<dyn ClockReader>,
    pub status: StatusPublisher,
    _ui_port: UiPort,
    pub summary: SummaryPort,
    pub timed: TimedPolicyPort,
    pub ui_commands: UiCommands,
}
impl DataDirectoryCoreLogExt for DataDirectory {
    /// Installs core logging before platform instance acquisition and tray creation.
    fn initialize_core_logging(
        &self,
    ) -> Result<crate::logging::FileLogGuard, crate::logging::InitFileLogError> {
        let guard = self.init_file_log(crate::logging::LogTarget::Core)?;
        crate::logging::install_core_panic_log(guard.panic_log());
        Ok(guard)
    }
}
impl std::fmt::Debug for CoreRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreRuntime")
            .field("workers", &self.workers)
            .field("status", &self.status)
            .field("summary", &self.summary)
            .field("ui_commands", &self.ui_commands)
            .finish_non_exhaustive()
    }
}
impl CoreRuntime {
    pub fn target_ui(&self, connection: ConnectionId, op: quartz_protocol::ControlOp) {
        if let Some(pipe) = &self.pipe {
            pipe.target_control(connection, op);
        } else {
            tracing::warn!("UI control requested after pipe shutdown");
        }
    }

    pub fn target_ui_review(
        &self,
        connection: ConnectionId,
        op: quartz_protocol::ControlOp,
        review: quartz_protocol::selfreg::SelfregOpenReview,
    ) {
        if let Some(pipe) = &self.pipe
            && let Ok(body) = quartz_protocol::ControlBody::with_selfreg_review(op, review)
        {
            pipe.target_control_body(connection, body);
        }
    }
    pub fn start(directory: &DataDirectory, ports: PlatformPorts) -> Result<Self, StartCoreError> {
        let mut store = Store::open(directory).map_err(|source| StartCoreError::OpenStore {
            source: Box::new(source),
            directory: directory.clone(),
        })?;
        let day_offset = store
            .day_start_offset()
            .map_err(|source| StartCoreError::LoadSettings { source })?;
        let device_id = store
            .installation_id(&ports.proposed_device_id)
            .map_err(|source| StartCoreError::LoadDeviceId { source })?;
        let metadata = RunMetadata {
            device_id,
            win_session_id: ports.session_id,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
        };
        let language = match ports.language {
            quartz_i18n::Language::SimplifiedChinese => UiLanguage::SimplifiedChinese,
            quartz_i18n::Language::English => UiLanguage::English,
            #[cfg(debug_assertions)]
            quartz_i18n::Language::PseudoEnglish => {
                tracing::debug!("publishing English catalog identity for debug pseudo language");
                UiLanguage::English
            }
        };
        let system = quartz_protocol::settings::EffectiveUiSettings {
            resident: Default::default(),
            prewarm: Default::default(),
            ui_language: language,
            locale: ports.locale,
        };
        let ui = store
            .recover_ui_settings()
            .map_err(|source| StartCoreError::LoadSettings { source })?;
        let _ = store
            .recover_title_retention()
            .map_err(|source| StartCoreError::LoadSettings { source })?;
        let effective = ui.resolve(system);
        let now = ports
            .clock
            .read()
            .map_err(|source| StartCoreError::ReadClock { source })?;
        let logical_day = LogicalDay::new(now.utc.get(), day_offset)
            .map_err(|source| StartCoreError::ResolveLogicalDay { source })?;
        let status = StatusPublisher::with_locale(ports.instance_id, effective, logical_day);
        let UiCommandChannel {
            port: ui_port,
            commands: ui_commands,
        } = UiCommands::channel(ports.ui_wake);
        let mut workers = Workers::start(
            store,
            metadata,
            Arc::clone(&ports.clock),
            Arc::clone(&ports.wake),
            ports.foreground,
            ports.database,
        )
        .map_err(|source| StartCoreError::StartWorkers { source })?;
        let completion_wake = Arc::clone(&ports.wake);
        workers.queries = crate::persistence::settings::query_port(
            workers.queries.clone(),
            system,
            Arc::clone(&ports.autostart),
        );
        workers.writes = workers
            .writes
            .clone()
            .with_settings(system, Arc::clone(&ui_port), ports.autostart)
            .with_completion_wake(Arc::new(move |_| completion_wake()));
        let timed = workers
            .sender
            .timed_port(Arc::clone(&ports.clock), day_offset);
        let browser = workers.sender.browser_port(Arc::clone(&ports.clock));
        let browser_streams = status.browser_streams().with_wake(Arc::clone(&ports.wake));
        let summary = SummaryTask::channel(ports.wake);
        let browser_hosts = Arc::clone(&ports.browser_hosts);
        let icons = crate::app_icons::IconPort::new(directory.clone(), ports.icon_extractor);
        let pipe_ports = PipePorts {
            shutdown_timeout: SHUTDOWN_TIMEOUT,
            services: Services {
                icons: icons.clone(),
                summary: Some(summary.task),
                queries: workers.queries.clone(),
                writes: workers.writes.clone(),
                selfreg: Some(workers.selfreg.clone()),
                versions: workers.versions.clone(),
                status: status.subscribe(),
                browser_streams,
                browser,
                browser_hosts: ports.browser_hosts,
                ui: Arc::clone(&ui_port),
                timed: timed.clone(),
            },
        };
        let mut runtime = Self {
            workers: Some(workers),
            pipe: None,
            browser_host_registration: None,
            browser_hosts_stop: None,
            icons,
            clock: ports.clock,
            status,
            summary: summary.port,
            ui_commands,
            _ui_port: ui_port,
            timed,
        };
        // The runtime owns workers before the next fallible step; Drop uses the same shutdown path.
        runtime.pipe =
            Some((ports.pipe)(pipe_ports).map_err(|source| StartCoreError::StartPipe { source })?);
        let (stop, stopped) = crossbeam_channel::bounded(0);
        runtime.browser_hosts_stop = Some(stop);
        runtime.browser_host_registration = match std::thread::Builder::new()
            .name("quartz-browser-hosts".into())
            .spawn(move || browser_hosts.run_background(stopped))
        {
            Ok(handle) => Some(handle),
            Err(error) => {
                tracing::warn!(%error, "could not spawn browser host registration thread");
                None
            }
        };
        Ok(runtime)
    }
    pub fn writes(&self) -> crate::persistence::dispatch::WritePort {
        self.workers().writes.clone()
    }
    /// Submits a platform write whose result returns through the main command queue.
    pub fn submit_write(
        &self,
        kind: super::coordinator::WriteKind,
        request: crate::persistence::dispatch::WriteRequest,
    ) -> Result<(), quartz_protocol::ProtocolError> {
        let main = self.workers().main.clone();
        self.writes()
            .with_completion_wake(Arc::new(move |succeeded| {
                if let Err(error) =
                    main.send(super::MainCommand::WriteCompleted { kind, succeeded })
                {
                    tracing::warn!(%error, ?kind, "could not deliver platform write completion");
                }
            }))
            .submit(request)
            .map(drop)
    }
    pub fn selfreg(&self) -> super::SelfregPort {
        self.workers().selfreg.clone()
    }
    pub fn versions(&self) -> crate::persistence::version_dispatch::VersionPort {
        self.workers().versions.clone()
    }
    pub fn sender(&self) -> CaptureSender {
        self.workers().sender.clone()
    }
    pub fn shutdown_port(&self) -> ShutdownPort {
        self.workers().shutdown_port()
    }
    pub fn commands(&self) -> &super::MainReceiver {
        &self.workers().commands
    }
    fn workers(&self) -> &Workers {
        self.workers
            .as_ref()
            .expect("runtime owns workers until shutdown")
    }
    pub fn shutdown(mut self, exit: RuntimeExit) -> Result<(), StopCoreError> {
        self.stop(exit)
    }
    fn stop(&mut self, exit: RuntimeExit) -> Result<(), StopCoreError> {
        let Some(workers) = self.workers.take() else {
            return Ok(());
        };
        self.browser_hosts_stop.take();
        if let Some(registration) = self.browser_host_registration.take()
            && registration.join().is_err()
        {
            tracing::warn!("browser host registration thread panicked");
        }
        let pipe_stopped = if let Some(pipe) = self.pipe.take() {
            if matches!(exit, RuntimeExit::UserExit) {
                pipe.control(quartz_protocol::ControlOp::UiShutdown);
            }
            pipe.shutdown()
                .map_err(|source| StopCoreError::StopPipe { source })
        } else {
            Ok(())
        };
        let icons_stopped = self
            .icons
            .shutdown()
            .map_err(|source| StopCoreError::StopIcons { source });
        let mut clock_result = Ok(());
        let request = if matches!(exit, RuntimeExit::SessionEnded) {
            Ok(())
        } else {
            match self.clock.read() {
                Ok(at) => workers.request_shutdown(at, exit.reason()),
                Err(source) => {
                    tracing::error!(%source, "shutdown clock failed; settling at the last capture observation");
                    clock_result = Err(StopCoreError::ReadClock { source });
                    workers.request_shutdown_after_clock_failure(exit.reason())
                }
            }
        }.map_err(|source| StopCoreError::RequestShutdown { source });
        let joined = workers
            .join()
            .map_err(|source| StopCoreError::StopWorkers { source });
        // Evaluate every cleanup stage before propagating the first failure.
        let mut outcome = Ok(());
        for result in [pipe_stopped, icons_stopped, clock_result, request, joined] {
            if let Err(error) = result {
                tracing::error!(%error, "core shutdown stage failed");
                if outcome.is_ok() {
                    outcome = Err(error);
                }
            }
        }
        outcome
    }
}
impl Drop for CoreRuntime {
    fn drop(&mut self) {
        if let Err(error) = self.stop(RuntimeExit::Shutdown) {
            tracing::error!(%error, "could not shut down core runtime");
        }
    }
}

pub trait DataDirectoryCoreLogExt {
    fn initialize_core_logging(
        &self,
    ) -> Result<crate::logging::FileLogGuard, crate::logging::InitFileLogError>;
}

impl std::fmt::Debug for PlatformPorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformPorts")
            .field("session_id", &self.session_id)
            .field("instance_id", &self.instance_id)
            .field("language", &self.language)
            .field("locale", &self.locale)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_protocol::{ControlBody, ControlOp};
    use std::sync::Mutex;

    type RecordedControls = Arc<Mutex<Vec<(ConnectionId, ControlBody)>>>;

    struct RecordingPipe(RecordedControls);
    impl CorePipe for RecordingPipe {
        fn control(&self, _: ControlOp) {
            panic!("unexpected broadcast control");
        }
        fn target_control(&self, _: ConnectionId, _: ControlOp) {
            panic!("unexpected control without review body");
        }
        fn target_control_body(&self, connection: ConnectionId, body: ControlBody) {
            self.0
                .lock()
                .expect("recorded controls")
                .push((connection, body));
        }
        fn shutdown(self: Box<Self>) -> Result<(), CallPlatformPortError> {
            Ok(())
        }
    }

    struct UnusedClock;
    impl ClockReader for UnusedClock {
        fn read(&self) -> Result<quartz_domain::capture::Timestamp, ReadClockError> {
            panic!("review controls do not read the clock");
        }
    }

    #[test]
    fn selfreg_wire_snapshots_pin_runtime_review_control_body() {
        let controls: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../../quartz-protocol/tests/fixtures/selfreg-control.json"
        ))
        .expect("review controls");
        let recorded: RecordedControls = Default::default();
        let ui: UiPort = Arc::new(|_| Ok(()));
        let runtime = CoreRuntime {
            workers: None,
            pipe: Some(Box::new(RecordingPipe(recorded.clone()))),
            browser_host_registration: None,
            browser_hosts_stop: None,
            icons: crate::app_icons::IconPort::unavailable(),
            clock: Arc::new(UnusedClock),
            status: StatusPublisher::new(InstanceId("control-test".into())),
            _ui_port: ui.clone(),
            summary: SummaryTask::channel(Arc::new(|| {})).port,
            timed: TimedPolicyPort::unavailable(),
            ui_commands: UiCommands::channel(ui).commands,
        };
        let connection = ConnectionId::for_test(7);
        for expected in &controls {
            let body: ControlBody = serde_json::from_value(expected.clone()).expect("control body");
            let review = body
                .selfreg_review()
                .expect("review target")
                .expect("review");
            runtime.target_ui_review(connection, body.op, review);
        }
        let recorded = recorded.lock().expect("recorded controls");
        assert_eq!(recorded.len(), controls.len());
        for ((actual_connection, body), mut expected) in recorded.iter().zip(controls) {
            assert_eq!(*actual_connection, connection);
            let mut actual = serde_json::to_value(body).expect("control body");
            actual.sort_all_objects();
            expected.sort_all_objects();
            assert_eq!(actual, expected);
            assert_eq!(
                actual
                    .as_object()
                    .expect("control object")
                    .keys()
                    .collect::<std::collections::BTreeSet<_>>(),
                expected
                    .as_object()
                    .expect("fixture object")
                    .keys()
                    .collect::<std::collections::BTreeSet<_>>()
            );
            assert_eq!(
                serde_json::to_vec(&actual).expect("canonical control"),
                serde_json::to_vec(&expected).expect("canonical fixture")
            );
        }
    }
}
