//! Connection registry actor; fan-out never awaits a client writer.

use super::{
    BrowserStreamsHandle, ProcessId, PublishedStatus, UiCommand, UiPort,
    browser::{BrowserCapturePort, BrowserStreamKey},
    outbox::{OutboxHandle, QueueFrameError},
};
mod subscriptions;
use quartz_data::store::BrowserStreamRowId;
use quartz_protocol::{ControlBody, ControlOp, Response, Role};
use quartz_schema::topic::Subscribe;
#[cfg(test)]
use quartz_schema::topic::Topic;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
#[cfg(test)]
use subscriptions::RECONCILE_RETRY;
use subscriptions::SubscriptionReconciler;
use tokio::sync::{mpsc, oneshot, watch};

/// Bounded registry commands on the existing I/O runtime (01 §6, 04 §7).
const REGISTRY_MAILBOX_CAPACITY: usize = 64;

pub use crate::core::app::ports::ConnectionId;

/// Kernel-authenticated identity and the UI phase declared in hello.
#[derive(Debug, Clone, Copy)]
pub struct UiPeer {
    pub pid: ProcessId,
    pub state: quartz_schema::UiState,
}

/// Authenticated role metadata; a UI registration always includes its PID and hello phase.
#[derive(Debug, Clone, Copy)]
pub enum ConnectionPeer {
    Ui(UiPeer),
    Cli,
}
impl ConnectionPeer {
    pub fn role(self) -> Role {
        match self {
            Self::Ui(_) => Role::Ui,
            Self::Cli => Role::Cli,
        }
    }
}

/// Registered browser stream metadata paired with its persisted `browser_streams.id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BrowserPeer {
    pub stream_id: BrowserStreamRowId,
    pub key: BrowserStreamKey,
}

enum RegistryMessage {
    Register {
        id: ConnectionId,
        peer: ConnectionPeer,
        outbox: OutboxHandle,
        registered_at: std::time::Instant,
    },
    RegisterBrowser {
        id: ConnectionId,
        peer: BrowserPeer,
        outbox: OutboxHandle,
        reply: oneshot::Sender<()>,
    },
    Unregister {
        id: ConnectionId,
    },
    Subscribe {
        id: ConnectionId,
        subscription: Subscribe,
        response: Response,
        reply: oneshot::Sender<Result<(), QueueFrameError>>,
    },
    Unsubscribe {
        id: ConnectionId,
        subscription: quartz_schema::topic::Unsubscribe,
        reply: oneshot::Sender<()>,
    },
    Control(ControlOp),
    TargetControl {
        connection: ConnectionId,
        body: ControlBody,
    },
    Outboxes {
        reply: oneshot::Sender<Vec<OutboxHandle>>,
    },
}

#[derive(Debug, Clone)]
pub struct RegistryHandle {
    mailbox: mpsc::Sender<RegistryMessage>,
    next_id: Arc<AtomicU64>,
}
#[derive(Debug, snafu::Snafu)]
#[snafu(display("connection registry is unavailable"))]
pub struct QueueRegistryError;

impl RegistryHandle {
    #[cfg(any(test, feature = "test-support"))]
    pub fn start(
        status: watch::Receiver<PublishedStatus>,
        versions: crate::persistence::version_dispatch::VersionPort,
        ui: UiPort,
        browser_streams: BrowserStreamsHandle,
        browser: BrowserCapturePort,
    ) -> Self {
        Self::start_with_selfreg(
            status,
            versions,
            ui,
            browser_streams,
            browser,
            crate::core::app::SelfregPort::unavailable(),
        )
    }
    pub(crate) fn start_with_selfreg(
        status: watch::Receiver<PublishedStatus>,
        versions: crate::persistence::version_dispatch::VersionPort,
        ui: UiPort,
        browser_streams: BrowserStreamsHandle,
        browser: BrowserCapturePort,
        selfreg: crate::core::app::SelfregPort,
    ) -> Self {
        let (mailbox, receiver) = mpsc::channel(REGISTRY_MAILBOX_CAPACITY);
        let handle = Self {
            mailbox,
            next_id: Arc::new(AtomicU64::new(0)),
        };
        let logical_date = status.borrow().logical_date();
        tokio::spawn(
            ConnectionRegistry {
                subscriptions: SubscriptionReconciler::new(selfreg, versions, logical_date),
                receiver,
                ui,
                status,
                browser_streams,
                browser,
                connections: BTreeMap::new(),
            }
            .run(),
        );
        handle
    }
    fn allocate_id(&self) -> ConnectionId {
        ConnectionId::new(
            self.next_id
                .update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                    value
                        .checked_add(1)
                        .expect("u64 counter cannot overflow in practice")
                }),
        )
    }
    fn send(&self, message: RegistryMessage) -> Result<(), QueueRegistryError> {
        self.mailbox.try_send(message).map_err(|error| {
            tracing::warn!(%error, "connection registry mailbox unavailable");
            QueueRegistryError
        })
    }
    pub(crate) fn register(
        &self,
        peer: ConnectionPeer,
        outbox: OutboxHandle,
    ) -> Result<Registration, QueueRegistryError> {
        let id = self.allocate_id();
        self.send(RegistryMessage::Register {
            id,
            peer,
            outbox,
            registered_at: std::time::Instant::now(),
        })?;
        Ok(Registration {
            id,
            registry: self.clone(),
        })
    }
    pub(crate) async fn register_browser(
        &self,
        peer: BrowserPeer,
        outbox: OutboxHandle,
    ) -> Result<Registration, QueueRegistryError> {
        let id = self.allocate_id();
        let (reply, received) = oneshot::channel();
        self.send(RegistryMessage::RegisterBrowser {
            id,
            peer,
            outbox,
            reply,
        })?;
        let registration = Registration {
            id,
            registry: self.clone(),
        };
        received.await.map_err(|_| QueueRegistryError)?;
        Ok(registration)
    }
    pub(crate) fn submit_unsubscribe(
        &self,
        id: ConnectionId,
        subscription: quartz_schema::topic::Unsubscribe,
    ) -> Result<oneshot::Receiver<()>, QueueRegistryError> {
        let (reply, received) = oneshot::channel();
        self.send(RegistryMessage::Unsubscribe {
            id,
            subscription,
            reply,
        })?;
        Ok(received)
    }
    pub(crate) fn submit_subscribe(
        &self,
        id: ConnectionId,
        subscription: Subscribe,
        response: Response,
    ) -> Result<oneshot::Receiver<Result<(), QueueFrameError>>, QueueFrameError> {
        let (reply, received) = oneshot::channel();
        self.send(RegistryMessage::Subscribe {
            id,
            subscription,
            response,
            reply,
        })
        .map_err(|_| QueueFrameError::Closed)?;
        Ok(received)
    }
    #[cfg(test)]
    pub(crate) async fn subscribe(
        &self,
        id: ConnectionId,
        subscription: Subscribe,
        response: Response,
    ) -> Result<(), QueueFrameError> {
        self.submit_subscribe(id, subscription, response)?
            .await
            .map_err(|_| QueueFrameError::Closed)?
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn target_control(
        &self,
        connection: ConnectionId,
        op: ControlOp,
    ) -> Result<(), QueueRegistryError> {
        self.target_control_body(
            connection,
            ControlBody {
                op,
                fields: Default::default(),
            },
        )
    }
    pub fn target_control_body(
        &self,
        connection: ConnectionId,
        body: ControlBody,
    ) -> Result<(), QueueRegistryError> {
        self.send(RegistryMessage::TargetControl { connection, body })
    }
    pub fn control(&self, op: ControlOp) -> Result<(), QueueRegistryError> {
        self.send(RegistryMessage::Control(op))
    }
    pub async fn outboxes(&self) -> Result<Vec<OutboxHandle>, QueueRegistryError> {
        let (reply, received) = oneshot::channel();
        self.send(RegistryMessage::Outboxes { reply })?;
        received.await.map_err(|_| QueueRegistryError)
    }
}

#[derive(Debug)]
pub struct Registration {
    pub(crate) id: ConnectionId,
    registry: RegistryHandle,
}
impl Drop for Registration {
    fn drop(&mut self) {
        if let Err(error) = self
            .registry
            .send(RegistryMessage::Unregister { id: self.id })
        {
            // Closed outboxes are also removed on every registry turn.
            tracing::debug!(%error, "connection unregister deferred until registry cleanup");
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateSubscription {
    Absent,
    Subscribed,
}
struct Connection {
    selfreg: Option<Arc<quartz_schema::selfreg::SelfregSnapshot>>,
    role: Role,
    state: StateSubscription,
    days: BTreeMap<quartz_schema::topic::LocalDate, quartz_schema::query::DayChanged>,
    browser: Option<BrowserPeer>,
    outbox: OutboxHandle,
}
impl Connection {
    fn deliver_control(&self, op: ControlOp) {
        let body = ControlBody {
            op,
            fields: serde_json::Map::new(),
        };
        self.deliver_control_body(body);
    }
    fn deliver_control_body(&self, body: ControlBody) {
        if let Err(error) = self.outbox.control(body) {
            tracing::debug!(%error,"control delivery closed slow connection");
            self.outbox.close();
        }
    }
}
struct ConnectionRegistry {
    subscriptions: SubscriptionReconciler,
    ui: UiPort,
    receiver: mpsc::Receiver<RegistryMessage>,
    status: watch::Receiver<PublishedStatus>,
    browser_streams: BrowserStreamsHandle,
    browser: BrowserCapturePort,
    connections: BTreeMap<ConnectionId, Connection>,
}
impl ConnectionRegistry {
    async fn run(mut self) {
        loop {
            let mut removed_days = std::collections::BTreeSet::new();
            let mut removed_browsers = Vec::new();
            self.connections.retain(|id, connection| {
                if connection.outbox.is_closed() {
                    if connection.role == Role::Ui
                        && let Err(error) = (self.ui)(UiCommand::Unregistered { connection: *id })
                    {
                        tracing::warn!(%error, "could not report UI disconnection");
                    }
                    if let Some(peer) = connection.browser.take() {
                        removed_browsers.push(peer);
                    }
                    removed_days.extend(connection.days.keys().copied());
                    false
                } else {
                    true
                }
            });
            if !removed_browsers.is_empty() {
                for peer in removed_browsers {
                    self.browser.send_closed(peer.stream_id, peer.key);
                }
                self.publish_browser_streams();
            }
            self.subscriptions
                .prune_days(removed_days, &self.connections);
            self.subscriptions
                .advance_subscriptions(&mut self.connections, &self.status);
            self.subscriptions
                .refresh_selfreg(&mut self.connections, &self.status);
            tokio::select! {
                event = self.subscriptions.next_event() => {
                    self.subscriptions.complete(event, &mut self.connections, &self.status);
                }
                message = self.receiver.recv() => match message { Some(message) => self.receive(message), None => return },
                changed = self.status.changed() => {
                    if let Err(error) = changed { tracing::debug!(%error, "main status publisher stopped"); return; }
                    self.publish_state();
                    let date = self.status.borrow().logical_date();
                    self.subscriptions.logical_date_changed(date);
                }
            }
        }
    }
    fn receive(&mut self, message: RegistryMessage) {
        match message {
            RegistryMessage::Register {
                id,
                peer,
                outbox,
                registered_at,
            } => {
                if let ConnectionPeer::Ui(ui) = peer
                    && let Err(error) = (self.ui)(UiCommand::Registered {
                        connection: id,
                        pid: ui.pid,
                        state: ui.state,
                        registered_at,
                    })
                {
                    tracing::warn!(%error, "could not report UI registration");
                    outbox.close();
                    return;
                }
                self.connections.insert(
                    id,
                    Connection {
                        selfreg: None,
                        role: peer.role(),
                        state: StateSubscription::Absent,
                        days: BTreeMap::new(),
                        browser: None,
                        outbox,
                    },
                );
            }
            RegistryMessage::RegisterBrowser {
                id,
                peer,
                outbox,
                reply,
            } => {
                let replaced: Vec<ConnectionId> = self
                    .connections
                    .iter()
                    .filter_map(|(&existing_id, connection)| {
                        connection
                            .browser
                            .as_ref()
                            .filter(|existing| existing.key == peer.key)
                            .map(|_| existing_id)
                    })
                    .collect();
                for existing_id in replaced {
                    if let Some(old) = self.connections.remove(&existing_id) {
                        old.outbox.close();
                        if let Some(old_peer) = old.browser {
                            self.browser.send_closed(old_peer.stream_id, old_peer.key);
                        }
                    }
                }
                self.connections.insert(
                    id,
                    Connection {
                        selfreg: None,
                        role: Role::Browser,
                        state: StateSubscription::Absent,
                        days: BTreeMap::new(),
                        browser: Some(peer),
                        outbox,
                    },
                );
                self.publish_browser_streams();
                let _ = reply.send(());
            }
            RegistryMessage::Unregister { id } => {
                if let Some(connection) = self.connections.remove(&id) {
                    if connection.role == Role::Ui
                        && let Err(error) = (self.ui)(UiCommand::Unregistered { connection: id })
                    {
                        tracing::warn!(%error, "could not report UI disconnection");
                    }
                    if let Some(peer) = connection.browser {
                        self.browser.send_closed(peer.stream_id, peer.key);
                        self.publish_browser_streams();
                    }
                    self.subscriptions
                        .prune_days(connection.days.into_keys().collect(), &self.connections);
                }
            }
            RegistryMessage::Subscribe {
                id,
                subscription,
                response,
                reply,
            } => {
                self.subscriptions
                    .subscribe(id, subscription, response, reply, &self.connections);
            }
            RegistryMessage::Unsubscribe {
                id,
                subscription,
                reply,
            } => {
                self.subscriptions
                    .unsubscribe(id, subscription, reply, &self.connections);
            }
            RegistryMessage::TargetControl { connection, body } => {
                match self
                    .connections
                    .get(&connection)
                    .filter(|peer| peer.role == Role::Ui)
                {
                    Some(peer) => peer.deliver_control_body(body),
                    None => tracing::warn!(
                        ?connection,
                        "UI control destination is no longer registered"
                    ),
                }
            }
            RegistryMessage::Control(op) => {
                if op != ControlOp::UiShutdown {
                    tracing::warn!(?op, "rejected unsupported broadcast control");
                    return;
                }
                for connection in self
                    .connections
                    .values()
                    .filter(|peer| peer.role == Role::Ui)
                {
                    connection.deliver_control(op);
                }
            }
            RegistryMessage::Outboxes { reply } => {
                if reply
                    .send(
                        self.connections
                            .values()
                            .map(|connection| connection.outbox.clone())
                            .collect(),
                    )
                    .is_err()
                {
                    tracing::debug!("registry barrier caller left");
                }
            }
        }
        self.subscriptions
            .advance_subscriptions(&mut self.connections, &self.status);
    }
    fn publish_browser_streams(&self) {
        let mut streams: Vec<_> = self
            .connections
            .values()
            .filter_map(|connection| {
                connection
                    .browser
                    .as_ref()
                    .map(|peer| peer.key.to_protocol_stream())
            })
            .collect();
        streams.sort();
        self.browser_streams.update(streams);
    }
    fn publish_state(&self) {
        let mut snapshot = None;
        for connection in self
            .connections
            .values()
            .filter(|connection| connection.state == StateSubscription::Subscribed)
        {
            let state = snapshot.get_or_insert_with(|| self.status.borrow().snapshot());
            connection.outbox.state(state.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;
    /// Bounds the barrier when a regression waits for an unserviced database command.
    const TEST_BARRIER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);

    #[tokio::test]
    async fn registry_controls_remain_available_while_subscription_digest_waits() {
        let status =
            crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("waiting-digest".into()));
        let mut fixture = quartz_data::store::test_support::query::QueryFixture::new(0);
        let snapshots =
            quartz_domain::rules::registry::RuleRegistry::from_state(Default::default())
                .expect("rules")
                .snapshots();
        let channel = crate::persistence::version_dispatch::VersionPublisher::open(
            &mut fixture.store,
            snapshots,
        )
        .expect("versions");
        let registry = RegistryHandle::start(
            status.subscribe(),
            channel.port,
            Arc::new(|_| Ok(())),
            status.browser_streams(),
            BrowserCapturePort::noop(),
        );
        let writer = super::super::outbox::OutboxTask::spawn(tokio::io::sink());
        let registration = registry
            .register(ConnectionPeer::Cli, writer.handle.clone())
            .expect("register");
        let _reply = registry
            .submit_subscribe(
                registration.id,
                Subscribe {
                    topics: vec![Topic::Day("2025-01-02".parse().expect("date"))],
                },
                Response {
                    id: Some(quartz_protocol::RequestId(1)),
                    outcome: quartz_protocol::ResponseOutcome::Ok {
                        body: serde_json::json!({}),
                    },
                },
            )
            .expect("submit");
        tokio::task::yield_now().await;
        assert!(
            !channel.publisher.requests.is_empty(),
            "database request is waiting"
        );
        assert_eq!(
            tokio::time::timeout(TEST_BARRIER_TIMEOUT, registry.outboxes())
                .await
                .expect("registry barrier must not wait for database")
                .expect("barrier")
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn rejected_ui_registration_does_not_emit_disconnection() {
        let status =
            crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("rejected-ui".into()));
        let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
        let disconnected = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = disconnected.clone();
        let registry = RegistryHandle::start(
            status.subscribe(),
            database.versions.clone(),
            Arc::new(move |command| match command {
                UiCommand::Registered { .. } => Err(super::super::QueueUiError),
                UiCommand::Unregistered { .. } => {
                    observed.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                }
                _ => Ok(()),
            }),
            status.browser_streams(),
            BrowserCapturePort::noop(),
        );
        let writer = super::super::outbox::OutboxTask::spawn(tokio::io::sink());
        let registration = registry
            .register(
                ConnectionPeer::Ui(UiPeer {
                    pid: ProcessId::new(std::process::id()),
                    state: quartz_schema::UiState::Starting,
                }),
                writer.handle.clone(),
            )
            .expect("register");
        registry.outboxes().await.expect("barrier");
        drop(registration);
        registry.outboxes().await.expect("cleanup barrier");
        assert_eq!(disconnected.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn cli_unregister_and_closed_outbox_cleanup_do_not_request_day_versions() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("test runtime");
        runtime.block_on(async {
            let status =
                crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("cli-prune".into()));
            let mut fixture = quartz_data::store::test_support::query::QueryFixture::new(1);
            let snapshots =
                quartz_domain::rules::registry::RuleRegistry::from_state(Default::default())
                    .expect("rules")
                    .snapshots();
            let channel = crate::persistence::version_dispatch::VersionPublisher::open(
                &mut fixture.store,
                snapshots,
            )
            .expect("versions");
            let registry = RegistryHandle::start(
                status.subscribe(),
                channel.port,
                Arc::new(|_| Ok(())),
                status.browser_streams(),
                BrowserCapturePort::noop(),
            );
            let writer = super::super::outbox::OutboxTask::spawn(tokio::io::sink());
            let cli = registry
                .register(ConnectionPeer::Cli, writer.handle.clone())
                .expect("register cli");
            assert_eq!(
                registry.outboxes().await.expect("register barrier").len(),
                1
            );
            drop(cli);
            let outboxes = tokio::time::timeout(TEST_BARRIER_TIMEOUT, registry.outboxes())
                .await
                .expect("unregister must not wait for the database")
                .expect("unregister barrier");
            assert!(outboxes.is_empty());
            assert!(
                channel.publisher.requests.is_empty(),
                "CLI unregister must not call set_days"
            );

            let _cli = registry
                .register(ConnectionPeer::Cli, writer.handle.clone())
                .expect("register closed cli");
            registry.outboxes().await.expect("register barrier");
            writer.handle.close();
            registry.outboxes().await.expect("wake cleanup");
            let outboxes = tokio::time::timeout(TEST_BARRIER_TIMEOUT, registry.outboxes())
                .await
                .expect("cleanup must not wait for the database")
                .expect("cleanup barrier");
            assert!(outboxes.is_empty());
            assert!(
                channel.publisher.requests.is_empty(),
                "closed CLI cleanup must not call set_days"
            );
        });
    }

    #[test]
    fn removing_a_shared_day_only_prunes_after_its_last_subscriber_leaves() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("test runtime");
        runtime.block_on(async {
            let status =
                crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("shared-prune".into()));
            let mut fixture = quartz_data::store::test_support::query::QueryFixture::new(1);
            let snapshots =
                quartz_domain::rules::registry::RuleRegistry::from_state(Default::default())
                    .expect("rules")
                    .snapshots();
            let mut channel = crate::persistence::version_dispatch::VersionPublisher::open(
                &mut fixture.store,
                snapshots,
            )
            .expect("versions");
            let writer = super::super::outbox::OutboxTask::spawn(tokio::io::sink());
            let date = "2026-11-20".parse().expect("date");
            let day = quartz_schema::query::DayChanged {
                date,
                versions: quartz_schema::query::QueryVersions("test".into()),
            };
            let (_sender, receiver) = mpsc::channel(REGISTRY_MAILBOX_CAPACITY);
            let mut registry = ConnectionRegistry {
                subscriptions: SubscriptionReconciler::new(
                    crate::core::app::SelfregPort::unavailable(),
                    channel.port,
                    status.subscribe().borrow().logical_date(),
                ),
                receiver,
                ui: Arc::new(|_| Ok(())),
                status: status.subscribe(),
                browser_streams: status.browser_streams(),
                browser: BrowserCapturePort::noop(),
                connections: BTreeMap::new(),
            };
            for id in [ConnectionId::for_test(1), ConnectionId::for_test(2)] {
                registry.connections.insert(
                    id,
                    Connection {
                        selfreg: None,
                        role: Role::Ui,
                        state: StateSubscription::Absent,
                        days: BTreeMap::from([(date, day.clone())]),
                        browser: None,
                        outbox: writer.handle.clone(),
                    },
                );
            }
            registry.receive(RegistryMessage::Unregister {
                id: ConnectionId::for_test(1),
            });
            assert!(channel.publisher.requests.is_empty());
            registry.receive(RegistryMessage::Unregister {
                id: ConnectionId::for_test(2),
            });
            let command = channel
                .publisher
                .requests
                .try_recv()
                .expect("last subscriber prunes its date");
            channel
                .publisher
                .receive(&mut fixture.store, command)
                .expect("prune date");
            assert!(channel.publisher.requests.is_empty());
        });
    }

    #[tokio::test]
    async fn subscribing_to_trays_today_survives_the_tray_advancing_to_tomorrow() {
        let status =
            crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("tray-rollover".into()));
        let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
        let today: quartz_schema::topic::LocalDate = "2025-01-02".parse().expect("today");
        let tomorrow = today.tomorrow().expect("tomorrow");
        database
            .versions
            .set_summary_day(today)
            .await
            .expect("tray day");
        let registry = RegistryHandle::start(
            status.subscribe(),
            database.versions.clone(),
            Arc::new(|_| Ok(())),
            status.browser_streams(),
            BrowserCapturePort::noop(),
        );
        let writer = super::super::outbox::OutboxTask::spawn(tokio::io::sink());
        let registration = registry
            .register(
                ConnectionPeer::Ui(UiPeer {
                    pid: ProcessId::new(std::process::id()),
                    state: quartz_schema::UiState::Starting,
                }),
                writer.handle.clone(),
            )
            .expect("register");
        registry
            .subscribe(
                registration.id,
                Subscribe {
                    topics: vec![Topic::Day(today)],
                },
                Response {
                    id: Some(quartz_protocol::RequestId(1)),
                    outcome: quartz_protocol::ResponseOutcome::Ok {
                        body: serde_json::json!({}),
                    },
                },
            )
            .await
            .expect("subscribe UI day already cached by tray");
        let published = database
            .versions
            .set_summary_day(tomorrow)
            .await
            .expect("advance tray day");
        assert!(
            published.days.contains_key(&today),
            "UI retains yesterday after tray rollover"
        );
        assert!(published.days.contains_key(&tomorrow));
        assert!(!writer.handle.is_closed());
    }

    #[test]
    fn registry_registers_and_unregisters_connections() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("test runtime");
        runtime.block_on(async {
            let publisher =
                crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("registry".into()));
            let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
            let versions = database.versions.clone();
            let registry = RegistryHandle::start(
                publisher.subscribe(),
                versions,
                Arc::new(|_| Ok(())),
                publisher.browser_streams(),
                BrowserCapturePort::noop(),
            );
            let writer = super::super::outbox::OutboxTask::spawn(tokio::io::sink());
            let registration = registry
                .register(
                    ConnectionPeer::Ui(UiPeer {
                        pid: ProcessId::new(std::process::id()),
                        state: quartz_schema::UiState::Starting,
                    }),
                    writer.handle.clone(),
                )
                .expect("register");
            assert_eq!(registry.outboxes().await.expect("barrier").len(), 1);
            drop(registration);
            assert!(registry.outboxes().await.expect("barrier").is_empty());
        });
    }
    #[tokio::test]
    async fn failed_subscription_response_reconciles_publisher_dates() {
        let status =
            crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("orphan-day".into()));
        let mut fixture = quartz_data::store::test_support::query::QueryFixture::new(0);
        let snapshots =
            quartz_domain::rules::registry::RuleRegistry::from_state(Default::default())
                .expect("rules")
                .snapshots();
        let mut channel = crate::persistence::version_dispatch::VersionPublisher::open(
            &mut fixture.store,
            snapshots,
        )
        .expect("versions");
        let updates = channel.port.updates.clone();
        let registry = RegistryHandle::start(
            status.subscribe(),
            channel.port,
            Arc::new(|_| Ok(())),
            status.browser_streams(),
            BrowserCapturePort::noop(),
        );
        let writer = super::super::outbox::OutboxTask::spawn(tokio::io::sink());
        let registration = registry
            .register(ConnectionPeer::Cli, writer.handle.clone())
            .expect("register");
        let reply = registry
            .submit_subscribe(
                registration.id,
                Subscribe {
                    topics: vec![Topic::Day("2025-01-02".parse().expect("date"))],
                },
                Response {
                    id: Some(quartz_protocol::RequestId(1)),
                    outcome: quartz_protocol::ResponseOutcome::Ok {
                        body: serde_json::json!({}),
                    },
                },
            )
            .expect("subscribe");
        let request = SelfContainedVersions::next(&channel.publisher.requests).await;
        writer.handle.close();
        channel
            .publisher
            .receive(&mut fixture.store, request)
            .expect("subscribe");
        assert!(reply.await.expect("subscription reply").is_err());
        let reconciliation = SelfContainedVersions::next(&channel.publisher.requests).await;
        drop(reconciliation); // Simulate a failed reconciliation round trip.
        assert!(!updates.borrow().days.is_empty());
        let retry = SelfContainedVersions::next(&channel.publisher.requests).await;
        channel
            .publisher
            .receive(&mut fixture.store, retry)
            .expect("reconcile");
        assert!(
            updates.borrow().days.is_empty(),
            "no subscriber owns the abandoned date"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn date_scoped_commit_republishes_only_affected_subscribed_days() {
        let status =
            crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("date-scoped".into()));
        let mut fixture = quartz_data::store::test_support::query::QueryFixture::new(1);
        let snapshots =
            quartz_domain::rules::registry::RuleRegistry::from_state(Default::default())
                .expect("rules")
                .snapshots();
        let mut channel = crate::persistence::version_dispatch::VersionPublisher::open(
            &mut fixture.store,
            snapshots,
        )
        .expect("versions");
        let registry = RegistryHandle::start(
            status.subscribe(),
            channel.port,
            Arc::new(|_| Ok(())),
            status.browser_streams(),
            BrowserCapturePort::noop(),
        );
        let (write, read) = tokio::io::duplex(8192);
        let writer = super::super::outbox::OutboxTask::spawn(write);
        let mut reader = tokio_util::codec::FramedRead::new(read, quartz_protocol::frame_codec());
        let registration = registry
            .register(ConnectionPeer::Cli, writer.handle.clone())
            .expect("register");
        let affected: quartz_schema::topic::LocalDate = "2025-01-02".parse().expect("affected");
        let unaffected: quartz_schema::topic::LocalDate = "2025-01-20".parse().expect("unaffected");
        let reply = registry
            .submit_subscribe(
                registration.id,
                Subscribe {
                    topics: vec![Topic::Day(affected), Topic::Day(unaffected)],
                },
                Response {
                    id: Some(quartz_protocol::RequestId(1)),
                    outcome: quartz_protocol::ResponseOutcome::Ok {
                        body: serde_json::json!({}),
                    },
                },
            )
            .expect("subscribe");
        let request = SelfContainedVersions::next(&channel.publisher.requests).await;
        channel
            .publisher
            .receive(&mut fixture.store, request)
            .expect("subscribe");
        reply
            .await
            .expect("subscription reply")
            .expect("subscribed");
        for _ in 0..3 {
            reader.next().await.expect("initial frame").expect("frame");
        }
        fixture.bump_fact_version();
        channel
            .publisher
            .publish(&mut fixture.store)
            .expect("publish");
        tokio::time::advance(super::super::outbox::DAY_PUSH_INTERVAL).await;
        let payload = reader.next().await.expect("affected event").expect("frame");
        let quartz_protocol::Envelope::Event(event) =
            quartz_protocol::decode_json(&payload).expect("event JSON")
        else {
            panic!("day event");
        };
        assert_eq!(event.topic, Topic::Day(affected));
        assert!(
            tokio::time::timeout(super::super::outbox::DAY_PUSH_INTERVAL, reader.next())
                .await
                .is_err(),
            "unaffected subscribed date must not republish"
        );
    }
    struct SelfContainedVersions;
    impl SelfContainedVersions {
        async fn next(
            requests: &crossbeam_channel::Receiver<
                crate::persistence::version_dispatch::VersionCommand,
            >,
        ) -> crate::persistence::version_dispatch::VersionCommand {
            tokio::time::timeout(RECONCILE_RETRY + TEST_BARRIER_TIMEOUT, async {
                loop {
                    match requests.try_recv() {
                        Ok(command) => return command,
                        Err(crossbeam_channel::TryRecvError::Empty) => {
                            tokio::task::yield_now().await
                        }
                        Err(crossbeam_channel::TryRecvError::Disconnected) => {
                            panic!("version publisher disconnected")
                        }
                    }
                }
            })
            .await
            .expect("registry submits version request without another subscriber")
        }
    }
    #[tokio::test]
    async fn review_control_preserves_target_fields_in_memory() {
        use tokio::io::AsyncReadExt as _;
        let (write, mut read) = tokio::io::duplex(4096);
        let writer = super::super::outbox::OutboxTask::spawn(write);
        let connection = Connection {
            selfreg: None,
            role: Role::Ui,
            state: StateSubscription::Absent,
            days: Default::default(),
            browser: None,
            outbox: writer.handle.clone(),
        };
        let review = quartz_schema::selfreg::SelfregOpenReview::Pending {
            preselect_allow: false,
            object: "00000000-0000-4000-8000-000000000001".parse().expect("id"),
            generation: quartz_schema::selfreg::ChainGeneration(2),
            event_uuid: "00000000-0000-4000-8000-000000000002".parse().expect("id"),
            version: quartz_schema::selfreg::SelfregVersion(4),
        };
        connection.deliver_control_body(
            ControlBody::with_selfreg_review(ControlOp::UiShow, review.clone())
                .expect("review control"),
        );
        let length = tokio::time::timeout(TEST_BARRIER_TIMEOUT, read.read_u32_le())
            .await
            .expect("frame deadline")
            .expect("length");
        let mut bytes = vec![0; usize::try_from(length).expect("length")];
        read.read_exact(&mut bytes).await.expect("body");
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("event");
        let body: ControlBody =
            serde_json::from_value(value["body"].clone()).expect("control body");
        assert_eq!(body.selfreg_review().expect("review target"), Some(review));
        writer.handle.close();
    }
}
