//! Startup ownership transfer and bounded worker completion.

use super::{
    CONTROL_CAPACITY, CaptureSender, DatabaseCommand, Feedback, MainCommand, MainPort, Observation,
    RunWorkerError, SHUTDOWN_TIMEOUT, SendDuringShutdown, Shutdown, ShutdownPort, WORKER_COUNT,
    Worker,
};
use super::{
    capture_loop::CaptureLoop,
    database::{
        DatabaseLoop,
        capture_commit::CaptureCommitCoordinator,
        maintenance::{MaintenanceScheduler, StartupPurge},
        selfreg_runtime::SelfregRuntime,
    },
};
use crate::persistence::{OpenedPersistence, dispatch::SettingsPorts};
use crate::{
    core::{
        foreground::CreateForeground,
        sources::{ClockReader, ReadClockError},
    },
    persistence::Persistence,
};
use crossbeam_channel::{Receiver, Sender, bounded};
use quartz_data::store::capture::CaptureStartup;
use quartz_data::{
    rules::registry::{OpenRegistryShellError, RegistryShell},
    store::{
        Store,
        capture::{RecoverCaptureError, RunMetadata},
    },
};
use quartz_domain::capture::{
    CaptureCore, CaptureStep, RunEndReason, StartCaptureError, StartedCapture, Timestamp, limits,
};
use std::{
    sync::{Arc, atomic::AtomicBool},
    thread::{self, JoinHandle},
    time::Instant,
};

#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub enum StartWorkersError {
    #[snafu(display("could not recover capture"))]
    Recover { source: RecoverCaptureError },
    #[snafu(display("could not seed builtin categories"))]
    SeedCategories {
        source: quartz_data::store::SeedCategoriesError,
    },
    #[snafu(display("could not open registry"))]
    Registry { source: OpenRegistryShellError },
    #[snafu(display("could not initialize query versions"))]
    Query {
        source: quartz_data::query::RunQueryError,
    },
    #[snafu(display("could not read capture startup clock"))]
    Clock { source: ReadClockError },
    #[snafu(display("could not start capture core"))]
    Capture { source: StartCaptureError },
    #[snafu(display("could not spawn worker thread"))]
    Spawn { source: std::io::Error },
}
#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub enum RequestShutdownError {
    #[snafu(display("could not queue capture shutdown"))]
    Full,
    #[snafu(display("capture shutdown channel disconnected"))]
    Disconnected,
}
#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub enum JoinWorkersError {
    #[snafu(display("worker completion channel disconnected"))]
    Receive {
        source: crossbeam_channel::RecvError,
    },
    #[snafu(display("worker shutdown exceeded its deadline"))]
    Deadline,
    #[snafu(display("worker panicked"))]
    Panicked,
    #[snafu(display("{source}"))]
    Failed { source: Box<RunWorkerError> },
}

#[derive(Debug)]
pub struct Workers {
    pub sender: CaptureSender,
    pub commands: super::MainReceiver,
    pub(super) main: MainPort,
    pub writes: crate::persistence::dispatch::WritePort,
    pub queries: crate::persistence::query_dispatch::QueryPort,
    pub versions: crate::persistence::version_dispatch::VersionPort,
    pub selfreg: super::SelfregPort,
    shutdown: Sender<Shutdown>,
    finished: Receiver<()>,
    completed: Receiver<Result<(), RunWorkerError>>,
    handles: Vec<JoinHandle<()>>,
}
struct Channel<T> {
    sender: Sender<T>,
    receiver: Receiver<T>,
}
impl<T> Channel<T> {
    fn bounded(capacity: usize) -> Self {
        let (sender, receiver) = bounded(capacity);
        Self { sender, receiver }
    }
}
struct WorkerChannels {
    observations: Channel<Observation>,
    database: Channel<DatabaseCommand>,
    feedback: Channel<Feedback>,
    selfreg: Channel<super::SelfregRequest>,
    main: super::MainChannel,
    shutdown: Channel<Shutdown>,
    completed: Channel<Result<(), RunWorkerError>>,
    finished: Channel<()>,
    overloaded: Arc<AtomicBool>,
}
impl WorkerChannels {
    fn new() -> Self {
        Self {
            observations: Channel::bounded(limits::MAIN_QUEUE_CAPACITY),
            database: Channel::bounded(CONTROL_CAPACITY),
            feedback: Channel::bounded(limits::WRITE_QUEUE_CAPACITY),
            selfreg: Channel::bounded(super::SELFREG_REQUEST_CAPACITY),
            main: super::MainChannel::new(super::MAIN_NOTIFICATION_CAPACITY),
            shutdown: Channel::bounded(CONTROL_CAPACITY),
            completed: Channel::bounded(WORKER_COUNT),
            finished: Channel::bounded(WORKER_COUNT),
            overloaded: Arc::new(AtomicBool::new(false)),
        }
    }
    fn spawn_database(
        &self,
        mut database: DatabaseLoop,
        main: MainPort,
    ) -> Result<JoinHandle<()>, StartWorkersError> {
        self.spawn(Worker::Database, main, move || {
            database.run().map_err(|source| RunWorkerError::Database {
                source: Box::new(source),
            })
        })
    }
    fn spawn_capture(
        &self,
        mut capture: CaptureLoop,
        step: CaptureStep,
        startup: CaptureStartup,
        main: MainPort,
        create_foreground: CreateForeground,
    ) -> Result<JoinHandle<()>, StartWorkersError> {
        self.spawn(Worker::Capture, main, move || {
            capture
                .initialize(step, startup)
                .and_then(|()| capture.run(create_foreground))
                .map_err(|source| RunWorkerError::Capture {
                    source: Box::new(source),
                })
        })
    }
    fn spawn(
        &self,
        worker: Worker,
        main: MainPort,
        run: impl FnOnce() -> Result<(), RunWorkerError> + Send + 'static,
    ) -> Result<JoinHandle<()>, StartWorkersError> {
        let completed = self.completed.sender.clone();
        let finished = self.finished.sender.clone();
        let name = match worker {
            Worker::Capture => "quartz-capture",
            Worker::Database => "quartz-db",
        };
        thread::Builder::new()
            .name(name.into())
            .spawn(move || WorkerGuard::run(worker, main, completed, finished, run))
            .map_err(|source| StartWorkersError::Spawn { source })
    }
}
struct Startup {
    store: Store,
    persistence: Persistence,
    startup: CaptureStartup,
    registry: RegistryShell,
    started: StartedCapture,
    at: Timestamp,
    clock: Arc<dyn ClockReader>,
}
impl Startup {
    fn open(
        mut store: Store,
        metadata: RunMetadata,
        clock: Arc<dyn ClockReader>,
    ) -> Result<Self, StartWorkersError> {
        let OpenedPersistence {
            persistence,
            startup,
        } = Persistence::open(&mut store, metadata)
            .map_err(|source| StartWorkersError::Recover { source })?;
        tracing::debug!(previous_segment = ?startup.last_segment, "capture recovery completed");
        let rule_time = clock
            .read()
            .map_err(|source| StartWorkersError::Clock { source })?;
        store
            .seed_categories()
            .map_err(|source| StartWorkersError::SeedCategories { source })?;
        let registry = RegistryShell::open(&mut store, rule_time.utc)
            .map_err(|source| StartWorkersError::Registry { source })?;
        let at = clock
            .read()
            .map_err(|source| StartWorkersError::Clock { source })?;
        let started = CaptureCore::start(startup.next_run, at)
            .map_err(|source| StartWorkersError::Capture { source })?;
        Ok(Self {
            store,
            persistence,
            startup,
            registry,
            started,
            at,
            clock,
        })
    }
}
impl Workers {
    pub fn start(
        store: Store,
        metadata: RunMetadata,
        clock: Arc<dyn ClockReader>,
        wake: Arc<dyn Fn() + Send + Sync>,
        create_foreground: CreateForeground,
        platform: super::ports::DatabasePlatformPorts,
        settings: SettingsPorts,
    ) -> Result<Self, StartWorkersError> {
        let startup = Startup::open(store, metadata, clock)?;
        Self::launch(startup, wake, create_foreground, platform, settings)
    }
    fn launch(
        startup: Startup,
        wake: Arc<dyn Fn() + Send + Sync>,
        create_foreground: CreateForeground,
        platform: super::ports::DatabasePlatformPorts,
        settings: SettingsPorts,
    ) -> Result<Self, StartWorkersError> {
        let channels = WorkerChannels::new();
        let main = MainPort {
            sender: channels.main.sender.clone(),
            wake: Arc::clone(&wake),
        };
        let Startup {
            mut store,
            persistence,
            startup,
            registry,
            started,
            at,
            clock,
        } = startup;
        let queries = crate::persistence::query_dispatch::QueryChannel::new();
        let (monitor, monitor_plans) = super::MonitorPublisher::channel();
        let (deadline_publisher, deadline_requests) =
            super::deadlines::DeadlinePublisher::channel();
        let user_writes = crate::persistence::dispatch::WriteChannel::new();
        let query_port = crate::persistence::settings::query_port(
            queries.port,
            settings.system,
            Arc::clone(&settings.autostart),
        );
        let write_port = user_writes
            .port
            .with_settings(
                settings.system,
                settings.notify,
                settings.autostart,
                settings.mcp,
            )
            .with_completion_wake(Arc::new(move |_| wake()));
        let crate::persistence::version_dispatch::VersionChannel {
            publisher: versions,
            port: version_updates,
        } = crate::persistence::version_dispatch::VersionPublisher::open(
            &mut store,
            registry.snapshots(),
        )
        .map_err(|source| StartWorkersError::Query { source })?;
        let capture = CaptureLoop {
            schedule: super::capture_loop::CaptureSchedule::new(deadline_publisher),
            committed_sequence: 0,
            monitor: monitor_plans,
            pending_control: None,
            discard_remaining: 0,
            core: started.core,
            run: startup.next_run,
            at,
            snapshots: registry.snapshots(),
            observed: channels.observations.receiver.clone(),
            replies: channels.feedback.receiver.clone(),
            stop: channels.shutdown.receiver.clone(),
            database: channels.database.sender.clone(),
            writer: persistence.writer(),
            main: main.clone(),
            overloaded: Arc::clone(&channels.overloaded),
            clock: Arc::clone(&clock),
        };
        let selfreg_updates = tokio::sync::watch::channel(()).0;
        let hotkey_status: super::HotkeyStatus = Default::default();
        let database = DatabaseLoop {
            selfreg: SelfregRuntime::new(
                super::selfreg::CaptureBarrier {
                    run: startup.next_run,
                    sequence: 0,
                },
                selfreg_updates.clone(),
                hotkey_status.clone(),
                monitor,
                platform.secrets,
            ),
            locale: platform.locale,
            deadline_requests,
            selfreg_requests: channels.selfreg.receiver.clone(),
            store,
            runner: Default::default(),
            capture: CaptureCommitCoordinator::new(
                persistence,
                channels.database.receiver.clone(),
                channels.feedback.sender.clone(),
            ),
            registry,
            queries: queries.receiver,
            user_writes: user_writes.receiver,
            versions,
            main: main.clone(),
            clock,
            maintenance: MaintenanceScheduler::new(
                StartupPurge::Pending,
                user_writes.title_purge_queued,
            ),
        };
        let db = channels.spawn_database(database, main.clone())?;
        let mut workers = Self {
            sender: CaptureSender {
                life: channels.main.receiver.capture_life(),
                sender: channels.observations.sender.clone(),
                overloaded: Arc::clone(&channels.overloaded),
            },
            commands: channels.main.receiver.clone(),
            main: main.clone(),
            queries: query_port.clone(),
            writes: write_port,
            versions: version_updates,
            selfreg: super::SelfregPort {
                queries: query_port,
                updates: selfreg_updates,
                hotkey_status,
                sender: channels.selfreg.sender.clone(),
                life: channels.main.receiver.capture_life(),
            },
            shutdown: channels.shutdown.sender.clone(),
            finished: channels.finished.receiver.clone(),
            completed: channels.completed.receiver.clone(),
            handles: vec![db],
        };
        let launched =
            channels.spawn_capture(capture, started.step, startup, main, create_foreground);
        // If capture could not spawn, dropping its write senders releases the database loop.
        drop(channels);
        match launched {
            Ok(capture) => workers.handles.insert(0, capture),
            Err(error) => {
                if let Err(cleanup) = workers.join() {
                    tracing::error!(%cleanup, "could not join database after capture spawn failure");
                }
                return Err(error);
            }
        }
        Ok(workers)
    }
    pub fn shutdown_port(&self) -> ShutdownPort {
        ShutdownPort {
            life: self.sender.life.clone(),
            sender: self.shutdown.clone(),
            finished: self.finished.clone(),
        }
    }
    pub fn request_shutdown(
        &self,
        at: Timestamp,
        reason: RunEndReason,
    ) -> Result<(), RequestShutdownError> {
        self.request_stop(Shutdown::new(at, reason))
    }
    pub(super) fn request_shutdown_after_clock_failure(
        &self,
        reason: RunEndReason,
    ) -> Result<(), RequestShutdownError> {
        self.request_stop(Shutdown {
            at: super::ShutdownTime::LastObservation,
            reason,
            deadline: Instant::now() + SHUTDOWN_TIMEOUT,
        })
    }
    fn request_stop(&self, stop: Shutdown) -> Result<(), RequestShutdownError> {
        self.sender.stop();
        self.shutdown.try_send(stop).map_err(|error| match error {
            crossbeam_channel::TrySendError::Full(_) => RequestShutdownError::Full,
            crossbeam_channel::TrySendError::Disconnected(_) => RequestShutdownError::Disconnected,
        })
    }
    pub fn join(mut self) -> Result<(), JoinWorkersError> {
        let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
        let mut outcome = Ok(());
        for _ in &self.handles {
            if let Err(error) = self.wait_completion(deadline)? {
                outcome = Err(JoinWorkersError::Failed {
                    source: Box::new(error),
                });
            }
        }
        for handle in self.handles.drain(..) {
            handle.join().map_err(|_| JoinWorkersError::Panicked)?;
        }
        outcome
    }
    fn wait_completion(
        &self,
        deadline: Instant,
    ) -> Result<Result<(), RunWorkerError>, JoinWorkersError> {
        self.completed
            .recv_deadline(deadline)
            .map_err(|error| match error {
                crossbeam_channel::RecvTimeoutError::Timeout => JoinWorkersError::Deadline,
                crossbeam_channel::RecvTimeoutError::Disconnected => JoinWorkersError::Receive {
                    source: crossbeam_channel::RecvError,
                },
            })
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

#[cfg(any(test, feature = "test-support"))]
impl SettingsPorts {
    pub fn for_test() -> Self {
        Self {
            mcp: tokio::sync::watch::channel(Default::default()).0,
            system: quartz_schema::settings::EffectiveUiSettings {
                resident: Default::default(),
                prewarm: Default::default(),
                ui_language: quartz_schema::state::UiLanguage::English,
                locale: None,
            },
            notify: std::sync::Arc::new(|_| Ok(())),
            autostart: crate::core::autostart::test_support::in_memory_autostart(
                r"C:\Quartz\quartz.exe",
            )
            .0,
        }
    }
}
