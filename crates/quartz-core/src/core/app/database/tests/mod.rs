use super::{
    capture_commit::CaptureCommitCoordinator, error::RunDatabaseLoopError,
    maintenance::MaintenanceScheduler, scheduler::DatabaseLoop, selfreg_runtime::SelfregRuntime,
};
use crate::{
    core::{
        app::{CONTROL_CAPACITY, Feedback, MainPort},
        sources::{ClockReader, ReadClockError},
    },
    persistence::{
        FlushProgress, Persistence, PersistenceOutcome, PersistenceResult, QueueShutdown,
    },
};
use crossbeam_channel::{Receiver, Sender, bounded};
use quartz_data::{
    DataDirectory,
    rules::registry::{RegistryResult, RegistryShell, RunRegistryCommandError},
    store::{
        Store,
        capture::{RunMetadata, WindowsSessionId},
    },
};
use quartz_domain::{
    capture::{MonoInstant, Timestamp, UtcInstant},
    rules::registry::RegistryCommand,
};
use std::{sync::Arc, time::Instant};

mod categories;
mod data_ops;
mod rules;
mod scheduling;
mod shutdown;

pub(in crate::core::app) struct TestClock(pub(in crate::core::app) Timestamp);
impl ClockReader for TestClock {
    fn read(&self) -> Result<Timestamp, ReadClockError> {
        Ok(self.0)
    }
}
pub(in crate::core::app) struct Fixture {
    _versions: crate::persistence::version_dispatch::VersionPort,
    pub(in crate::core::app) database: DatabaseLoop,
    _directory: tempfile::TempDir,
    pub(in crate::core::app) _commands: crate::core::app::MainReceiver,
    _feedback: Receiver<Feedback>,
}
const CATEGORY_UUID: &str = "00000000-0000-4000-8000-000000000123";

impl Fixture {
    fn category_body(&self) -> serde_json::Value {
        serde_json::json!({"entity":{"uuid":CATEGORY_UUID,"parent_uuid":null,"name":"研究","color":"cat.8","tendency":"focus"}})
    }
    pub(in crate::core::app) fn ipc(
        &mut self,
        op: quartz_protocol::Op,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, quartz_protocol::ProtocolError> {
        use crate::{
            core::app::ports::status::StatusPublisher,
            ipc::{Action, AllowedRoles, ConnectionSession},
        };
        use quartz_protocol::{Envelope, Request, RequestId, ResponseOutcome};
        let status = StatusPublisher::new(quartz_protocol::InstanceId("category-test".into()));
        let status = status.subscribe();
        let mut session = ConnectionSession::new(AllowedRoles::Quartz);
        let hello = quartz_protocol::Hello {
            proto: quartz_protocol::ProtoRange::new(
                quartz_protocol::PROTOCOL_VERSION,
                quartz_protocol::PROTOCOL_VERSION,
            )
            .expect("protocol"),
            client_version: quartz_protocol::ClientVersion("test".into()),
            role: quartz_protocol::HelloRole::Ui {
                ui: quartz_protocol::UiHello {
                    state: quartz_protocol::UiState::Visible,
                },
            },
        };
        assert!(matches!(
            session.receive(
                Envelope::Request(Request {
                    id: RequestId(1),
                    op: quartz_protocol::Op::Hello,
                    body: serde_json::to_value(hello).expect("hello")
                }),
                &status.borrow().status
            ),
            Action::Reply(quartz_protocol::Response {
                outcome: ResponseOutcome::Ok { .. },
                ..
            })
        ));
        let envelope = Envelope::Request(Request {
            id: RequestId(2),
            op,
            body,
        });
        let bytes = quartz_protocol::encode_json(&envelope).expect("encode request");
        let request = quartz_protocol::decode_json(&bytes).expect("decode request");
        let action = session.receive(request, &status.borrow().status);
        let result = match action {
            Action::Read { id, request } => {
                assert_eq!(id, RequestId(2));
                let channel = crate::persistence::query_dispatch::QueryChannel::new();
                let mut reply = channel
                    .port
                    .submit_read(request)
                    .expect("admit read request");
                self.database
                    .runner
                    .start(
                        &mut self.database.store,
                        channel.receiver.try_recv().expect("read command"),
                        &self.database.registry,
                        || Ok(quartz_protocol::state::Weekday::Monday),
                    )
                    .expect("query runner");
                reply
                    .try_recv()
                    .expect("read response")
                    .map(|response| serde_json::to_value(response).expect("wire read response"))
            }

            Action::Write { id, request } => {
                assert_eq!(id, RequestId(2));
                let channel = crate::persistence::dispatch::WriteChannel::new();
                let mut reply = channel
                    .port
                    .submit(request)
                    .expect("admit category request");
                self.database
                    .write_command(channel.receiver.try_recv().expect("database request"))
                    .expect("database loop");
                reply
                    .try_recv()
                    .expect("database reply")
                    .map(|response| serde_json::to_value(response).expect("wire response"))
            }
            Action::Reply(response) => match response.outcome {
                ResponseOutcome::Err { error } => Err(error),
                ResponseOutcome::Ok { body } => Ok(body),
            },
            _ => panic!("expected category or annotation dispatch"),
        };
        let response = quartz_protocol::Response {
            id: Some(RequestId(2)),
            outcome: match result {
                Ok(body) => ResponseOutcome::Ok { body },
                Err(error) => ResponseOutcome::Err { error },
            },
        };
        let bytes = quartz_protocol::encode_json(&response).expect("encode response");
        let response: quartz_protocol::Response =
            quartz_protocol::decode_json(&bytes).expect("decode response");
        match response.outcome {
            ResponseOutcome::Ok { body } => Ok(body),
            ResponseOutcome::Err { error } => Err(error),
        }
    }
    fn import_category(
        &mut self,
        key: &str,
        reference: &str,
    ) -> Result<RegistryResult, RunRegistryCommandError> {
        let text = format!(
            "format='quartz-rules/1'\n[set]\nkey='{key}'\nkind='classification'\nname='Test rules'\nparent='builtin.classification'\n[[rule]]\nid='test'\nlabel='Test rule'\ncategory='{reference}'\nwhen=[{{field='app.exe_name',op='equals',value='test.exe'}}]\n"
        );
        let (reply, received) = bounded(1);
        self.database
            .registry_command(
                RegistryCommand::Import {
                    key: key.parse().expect("key"),
                    file: "test.toml".into(),
                    text,
                    base_version: 0,
                },
                reply,
            )
            .expect("registry dispatch");
        let result = received.recv().expect("registry response");
        if result.as_ref().is_ok_and(|result| result.event.is_some()) {
            assert!(matches!(
                self._feedback.try_recv(),
                Ok(Feedback::RulesChanged)
            ));
        }
        result
    }
    fn subscribe_category_day(&mut self) {
        use std::future::Future;
        let port = self._versions.clone();
        let date = "1970-01-01".parse().expect("date");
        {
            let subscription = port.set_days(std::collections::BTreeSet::from([date]));
            let mut subscription = std::pin::pin!(subscription);
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(subscription.as_mut().poll(&mut context).is_pending());
            self.database
                .version_command(
                    self.database
                        .versions
                        .requests
                        .try_recv()
                        .expect("subscription request"),
                )
                .expect("service day subscription");
            assert!(matches!(
                subscription.poll(&mut context),
                std::task::Poll::Ready(Ok(_))
            ));
        }
        let mut subscription = std::pin::pin!(port.set_summary_day(date));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(subscription.as_mut().poll(&mut context).is_pending());
        self.database
            .version_command(
                self.database
                    .versions
                    .requests
                    .try_recv()
                    .expect("tray subscription request"),
            )
            .expect("service tray subscription");
        assert!(matches!(
            subscription.poll(&mut context),
            std::task::Poll::Ready(Ok(_))
        ));
        self._versions.updates.borrow_and_update();
    }
    fn assert_category_publication(&mut self) {
        assert!(
            self._versions
                .updates
                .has_changed()
                .expect("publisher open"),
            "committed change reaches day and tray input"
        );
        self._versions.updates.borrow_and_update();
        self.database
            .publish_versions()
            .expect("repeat publication");
        assert!(
            !self
                ._versions
                .updates
                .has_changed()
                .expect("publisher open"),
            "committed change is consumed once"
        );
    }
}

impl Fixture {
    fn take_rule_publication(&mut self) {
        assert!(matches!(
            self._feedback.try_recv(),
            Ok(Feedback::RulesChanged)
        ));
        assert!(
            self._feedback.is_empty(),
            "exactly one capture notification"
        );
    }
    fn rule_text(key: &str, kind: &str, parent: &str) -> String {
        format!(
            "format='quartz-rules/1'\n[set]\nkey='{key}'\nkind='{kind}'\nname='Rules'\nparent='{parent}'\n"
        )
    }
}
impl Fixture {
    pub(in crate::core::app) fn new() -> Self {
        let directory = tempfile::tempdir().expect("data directory");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
        let opened = Persistence::open(
            &mut store,
            RunMetadata {
                device_id: "test-device".into(),
                win_session_id: WindowsSessionId::new(7),
                app_version: "test".into(),
            },
        )
        .expect("persistence");
        let (_, writes) = bounded(CONTROL_CAPACITY);
        let (feedback, received_feedback) = bounded(CONTROL_CAPACITY);
        let channel = crate::core::app::MainChannel::new(CONTROL_CAPACITY);
        let sender = channel.sender;
        let commands = channel.receiver;
        store.seed_categories().expect("builtin categories");
        let registry = RegistryShell::open(&mut store, UtcInstant::try_from(0).expect("UTC"))
            .expect("registry");
        let crate::persistence::version_dispatch::VersionChannel {
            publisher: versions,
            port,
        } = crate::persistence::version_dispatch::VersionPublisher::open(
            &mut store,
            registry.snapshots(),
        )
        .expect("versions");
        Self {
            _versions: port,
            database: DatabaseLoop {
                locale: crate::core::app::ports::DatabasePlatformPorts::for_test().locale,
                deadline_requests: crossbeam_channel::never(),
                selfreg: SelfregRuntime::new(
                    crate::core::app::selfreg::CaptureBarrier {
                        run: quartz_domain::capture::RunId::new(1),
                        sequence: 0,
                    },
                    tokio::sync::watch::channel(()).0,
                    Default::default(),
                    crate::core::app::MonitorPublisher::channel().0,
                    crate::core::app::ports::DatabasePlatformPorts::for_test().secrets,
                ),
                selfreg_requests: crossbeam_channel::never(),
                registry,
                queries: crossbeam_channel::never(),
                user_writes: crossbeam_channel::never(),
                versions,
                store,
                runner: Default::default(),
                capture: CaptureCommitCoordinator::new(opened.persistence, writes, feedback),
                main: MainPort {
                    sender,
                    wake: Arc::new(|| {}),
                },
                clock: Arc::new(TestClock(Timestamp {
                    utc: UtcInstant::try_from(0).expect("UTC"),
                    mono: MonoInstant::from_millis(0),
                })),
                maintenance: MaintenanceScheduler::new(
                    crate::core::app::database::maintenance::StartupPurge::Done,
                    Arc::new(std::sync::atomic::AtomicBool::new(false)),
                ),
            },
            _directory: directory,
            _commands: commands,
            _feedback: received_feedback,
        }
    }
    fn shutdown_request(&self, deadline: Instant) -> QueueShutdown {
        QueueShutdown {
            at: self.database.now().expect("clock"),
            deadline,
        }
    }
}
fn stalled_result() -> PersistenceResult {
    PersistenceResult {
        feedback: Vec::new(),
        effects: Vec::new(),
        outcome: PersistenceOutcome::Buffered { commands: 1 },
        progress: FlushProgress::None,
        checkpoints: Vec::new(),
    }
}

impl DatabaseLoop {
    fn registry_command(
        &mut self,
        command: RegistryCommand,
        reply: Sender<Result<RegistryResult, RunRegistryCommandError>>,
    ) -> Result<(), RunDatabaseLoopError> {
        self.user_write_executor().registry_command(command, reply)
    }
    fn publish_versions(&mut self) -> Result<(), RunDatabaseLoopError> {
        let (selfreg, mut database) = self.selfreg_parts();
        database.publish_versions(selfreg)
    }
}
