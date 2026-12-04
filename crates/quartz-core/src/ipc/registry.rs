//! Connection registry actor; fan-out never awaits a client writer.

use super::{
    BrowserStreamsHandle, ProcessId, PublishedStatus, UiCommand, UiPort,
    browser::{BrowserCapturePort, BrowserStreamKey},
    outbox::{OutboxHandle, QueueFrameError},
};
use futures_util::{StreamExt, stream::FuturesUnordered};
use quartz_data::store::BrowserStreamRowId;
use quartz_protocol::{
    ControlBody, ControlOp, Response, Role,
    topic::{Subscribe, Topic},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::{mpsc, oneshot, watch};

/// Bounded registry commands on the existing I/O runtime (01 §6, 04 §7).
const REGISTRY_MAILBOX_CAPACITY: usize = 64;
/// Reconciliation failures retry after one second without blocking registry controls.
const RECONCILE_RETRY: std::time::Duration = std::time::Duration::from_secs(1);

pub use crate::core::app::ports::ConnectionId;

/// Kernel-authenticated identity and the UI phase declared in hello.
#[derive(Debug, Clone, Copy)]
pub struct UiPeer {
    pub pid: ProcessId,
    pub state: quartz_protocol::UiState,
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
        subscription: quartz_protocol::topic::Unsubscribe,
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
        Self::start_with_selfreg(status, versions, ui, browser_streams, browser, None)
    }
    pub(crate) fn start_with_selfreg(
        status: watch::Receiver<PublishedStatus>,
        versions: crate::persistence::version_dispatch::VersionPort,
        ui: UiPort,
        browser_streams: BrowserStreamsHandle,
        browser: BrowserCapturePort,
        selfreg: Option<crate::core::app::SelfregPort>,
    ) -> Self {
        let (mailbox, receiver) = mpsc::channel(REGISTRY_MAILBOX_CAPACITY);
        let handle = Self {
            mailbox,
            next_id: Arc::new(AtomicU64::new(0)),
        };
        let updates = selfreg
            .as_ref()
            .map(|port| port.changes())
            .unwrap_or_else(|| watch::channel(()).1);
        let logical_date = status.borrow().logical_date();
        tokio::spawn(
            ConnectionRegistry {
                selfreg,
                selfreg_updates: updates,
                selfreg_in_flight: FuturesUnordered::new(),
                selfreg_dirty: false,
                selfreg_retry: ReconcileVersions::Current,
                selfreg_date: logical_date,
                receiver,
                ui,
                status,
                versions,
                browser_streams,
                browser,
                connections: BTreeMap::new(),
                pending: VecDeque::new(),
                versions_in_flight: FuturesUnordered::new(),
                reconciliation: ReconcileVersions::Current,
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
        subscription: quartz_protocol::topic::Unsubscribe,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VersionPublisher {
    Active,
    Stopped,
}
struct Connection {
    selfreg: Option<Arc<quartz_protocol::selfreg::SelfregSnapshot>>,
    role: Role,
    state: StateSubscription,
    days: BTreeMap<quartz_protocol::topic::LocalDate, quartz_protocol::query::DayChanged>,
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
    selfreg: Option<crate::core::app::SelfregPort>,
    selfreg_updates: watch::Receiver<()>,
    selfreg_in_flight: FuturesUnordered<SelfregFlight>,
    selfreg_dirty: bool,
    selfreg_retry: ReconcileVersions,
    selfreg_date: quartz_protocol::topic::LocalDate,
    ui: UiPort,
    receiver: mpsc::Receiver<RegistryMessage>,
    status: watch::Receiver<PublishedStatus>,
    versions: crate::persistence::version_dispatch::VersionPort,
    browser_streams: BrowserStreamsHandle,
    browser: BrowserCapturePort,
    connections: BTreeMap<ConnectionId, Connection>,
    pending: VecDeque<SubscriptionChange>,
    versions_in_flight: FuturesUnordered<VersionFlight>,
    reconciliation: ReconcileVersions,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ReconcileVersions {
    Current,
    Required,
    RetryAt(tokio::time::Instant),
}
struct PendingSubscription {
    selfreg_snapshot: Option<Arc<quartz_protocol::selfreg::SelfregSnapshot>>,
    id: ConnectionId,
    subscription: Subscribe,
    response: Response,
    reply: oneshot::Sender<Result<(), QueueFrameError>>,
}
enum SubscriptionChange {
    Subscribe(PendingSubscription),
    Unsubscribe {
        id: ConnectionId,
        subscription: quartz_protocol::topic::Unsubscribe,
        reply: oneshot::Sender<()>,
    },
}
enum VersionAction {
    Subscribe(PendingSubscription),
    Reconcile,
}
struct VersionCompletion {
    action: VersionAction,
    result: Result<
        crate::persistence::version_dispatch::PublishedVersions,
        quartz_protocol::ProtocolError,
    >,
}
type VersionFlight = std::pin::Pin<Box<dyn std::future::Future<Output = VersionCompletion> + Send>>;

type SelfregFlight = std::pin::Pin<
    Box<
        dyn std::future::Future<
                Output = (
                    Option<PendingSubscription>,
                    Result<
                        Arc<quartz_protocol::selfreg::SelfregSnapshot>,
                        quartz_protocol::ProtocolError,
                    >,
                ),
            > + Send,
    >,
>;

impl ConnectionRegistry {
    async fn run(mut self) {
        let mut publisher = VersionPublisher::Active;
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
            self.prune_days(removed_days);
            self.advance_subscriptions();
            self.refresh_selfreg();
            let reconciliation = self.reconciliation;
            let selfreg_retry = self.selfreg_retry;
            tokio::select! {
                changed = self.selfreg_updates.changed(), if self.selfreg.is_some() => {
                    if changed.is_ok() { self.selfreg_dirty = true; }
                }
                completed = self.selfreg_in_flight.next(), if !self.selfreg_in_flight.is_empty() => {
                    let (pending, result) = completed.expect("selfreg read exists");
                    self.complete_selfreg(pending, result);
                }
                () = Self::wait_reconciliation(selfreg_retry) => { self.selfreg_retry = ReconcileVersions::Current; }
                () = Self::wait_reconciliation(reconciliation) => { self.reconciliation = ReconcileVersions::Required; }
                completed = self.versions_in_flight.next(), if !self.versions_in_flight.is_empty() => {
                    let completed = completed.expect("version request exists");
                    self.complete_versions(completed);
                }
                message = self.receiver.recv() => match message { Some(message) => self.receive(message), None => return },
                changed = self.status.changed() => {
                    if let Err(error) = changed { tracing::debug!(%error, "main status publisher stopped"); return; }
                    self.publish_state();
                    let date = self.status.borrow().logical_date();
                    if date != self.selfreg_date { self.selfreg_date = date; self.selfreg_dirty = true; }
                }
                changed = self.versions.updates.changed(), if publisher == VersionPublisher::Active => {
                    match changed {
                        Ok(()) => self.update_days(),
                        Err(error) => {
                            tracing::debug!(%error, "day version publisher stopped");
                            publisher = VersionPublisher::Stopped;
                        }
                    }
                }
            }
        }
    }
    fn request_selfreg(&mut self, pending: Option<PendingSubscription>) {
        let request =
            super::selfreg::ReadRequest::Snapshot(self.status.borrow().status.instance_id.clone());
        let submitted = self
            .selfreg
            .as_ref()
            .ok_or_else(|| quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::Busy))
            .and_then(|port| port.read(request));
        self.selfreg_in_flight.push(Box::pin(async move {
            let result = match submitted {
                Ok(reply) => reply
                    .await
                    .unwrap_or_else(|_| {
                        Err(quartz_protocol::ProtocolError::new(
                            quartz_protocol::ErrorKind::Internal,
                        ))
                    })
                    .and_then(|body| match body {
                        crate::core::app::selfreg::calls::ReadResponse::Snapshot(snapshot) => {
                            Ok(snapshot)
                        }
                        _ => Err(quartz_protocol::ProtocolError::new(
                            quartz_protocol::ErrorKind::Internal,
                        )),
                    }),
                Err(error) => Err(error),
            };
            (pending, result)
        }));
    }
    fn refresh_selfreg(&mut self) {
        if self.selfreg_retry == ReconcileVersions::Current
            && self.selfreg_dirty
            && self.selfreg_in_flight.is_empty()
            && self.pending.is_empty()
            && self
                .connections
                .values()
                .any(|connection| connection.selfreg.is_some())
        {
            self.selfreg_dirty = false;
            self.request_selfreg(None);
        }
    }
    fn complete_selfreg(
        &mut self,
        pending: Option<PendingSubscription>,
        result: Result<
            Arc<quartz_protocol::selfreg::SelfregSnapshot>,
            quartz_protocol::ProtocolError,
        >,
    ) {
        match (pending, result) {
            (Some(mut pending), Ok(snapshot)) => {
                pending.selfreg_snapshot = Some(snapshot);
                self.pending
                    .push_front(SubscriptionChange::Subscribe(pending));
            }
            (Some(pending), Err(error)) => {
                let result = self
                    .connections
                    .get(&pending.id)
                    .ok_or(QueueFrameError::Closed)
                    .and_then(|connection| {
                        connection.outbox.response(Response {
                            id: pending.response.id,
                            outcome: quartz_protocol::ResponseOutcome::Err { error },
                        })
                    });
                let _ = pending.reply.send(result);
            }
            (None, Ok(snapshot)) => {
                for connection in self
                    .connections
                    .values_mut()
                    .filter(|connection| connection.selfreg.is_some())
                {
                    if connection.selfreg.as_ref() != Some(&snapshot) {
                        connection.outbox.selfreg(Arc::clone(&snapshot));
                        connection.selfreg = Some(Arc::clone(&snapshot));
                    }
                }
            }
            (None, Err(error)) if error.kind == quartz_protocol::ErrorKind::Busy => {
                self.selfreg_dirty = true;
                self.selfreg_retry = ReconcileVersions::RetryAt(
                    tokio::time::Instant::now() + super::outbox::STATE_PUSH_INTERVAL,
                );
            }
            (None, Err(_)) => {
                for connection in self
                    .connections
                    .values()
                    .filter(|connection| connection.selfreg.is_some())
                {
                    connection.outbox.close();
                }
            }
        }
    }
    fn update_days(&mut self) {
        // Copy only the subscribed-date digests before delivering to connection outboxes.
        let state = self.versions.updates.borrow().clone();
        for connection in self.connections.values_mut() {
            for (date, latest) in &mut connection.days {
                match state.days.get(date) {
                    Some(changed) => {
                        if changed.versions != latest.versions {
                            connection.outbox.day(changed.clone());
                            *latest = changed.clone();
                        }
                    }
                    None => {
                        tracing::error!(%date, "subscribed day missing from version publication");
                        connection.outbox.close();
                    }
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
                    self.prune_days(connection.days.into_keys().collect());
                }
            }
            RegistryMessage::Subscribe {
                id,
                subscription,
                response,
                reply,
            } => {
                self.queue_change(SubscriptionChange::Subscribe(PendingSubscription {
                    selfreg_snapshot: None,
                    id,
                    subscription,
                    response,
                    reply,
                }));
            }
            RegistryMessage::Unsubscribe {
                id,
                subscription,
                reply,
            } => {
                self.queue_change(SubscriptionChange::Unsubscribe {
                    id,
                    subscription,
                    reply,
                });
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
        self.advance_subscriptions();
    }
    fn queue_change(&mut self, change: SubscriptionChange) {
        // Waiting for a digest must not turn the bounded mailbox into an unbounded backlog.
        if self.pending.len() < REGISTRY_MAILBOX_CAPACITY {
            self.pending.push_back(change);
            return;
        }
        match change {
            SubscriptionChange::Subscribe(pending) => {
                let result = self
                    .connections
                    .get(&pending.id)
                    .ok_or(QueueFrameError::Closed)
                    .and_then(|connection| {
                        connection.outbox.response(Response {
                            id: pending.response.id,
                            outcome: quartz_protocol::ResponseOutcome::Err {
                                error: quartz_protocol::ProtocolError::new(
                                    quartz_protocol::ErrorKind::Busy,
                                ),
                            },
                        })
                    });
                let _ = pending.reply.send(result);
            }
            SubscriptionChange::Unsubscribe { id, .. } => {
                if let Some(connection) = self.connections.get(&id) {
                    connection.outbox.close();
                }
            }
        }
    }
    fn desired_dates(&self) -> BTreeSet<quartz_protocol::topic::LocalDate> {
        self.connections
            .values()
            .flat_map(|connection| connection.days.keys().copied())
            .collect()
    }
    fn request_versions(
        &mut self,
        dates: BTreeSet<quartz_protocol::topic::LocalDate>,
        action: VersionAction,
    ) {
        let submitted = self.versions.submit_days(dates);
        self.versions_in_flight.push(Box::pin(async move {
            let result = match submitted {
                Ok(received) => received.await.unwrap_or_else(|_| {
                    Err(quartz_protocol::ProtocolError::new(
                        quartz_protocol::ErrorKind::Internal,
                    ))
                }),
                Err(error) => Err(error),
            };
            VersionCompletion { result, action }
        }));
    }

    async fn wait_reconciliation(state: ReconcileVersions) {
        match state {
            ReconcileVersions::RetryAt(at) => tokio::time::sleep_until(at).await,
            ReconcileVersions::Current | ReconcileVersions::Required => {
                std::future::pending().await
            }
        }
    }
    fn advance_subscriptions(&mut self) {
        while self.versions_in_flight.is_empty() && self.selfreg_in_flight.is_empty() {
            if self.reconciliation == ReconcileVersions::Required {
                self.reconciliation = ReconcileVersions::Current;
                self.request_versions(self.desired_dates(), VersionAction::Reconcile);
                return;
            }
            let Some(change) = self.pending.pop_front() else {
                return;
            };
            match change {
                SubscriptionChange::Subscribe(subscription) => {
                    let Some(connection) = self.connections.get(&subscription.id) else {
                        let _ = subscription.reply.send(Err(QueueFrameError::Closed));
                        continue;
                    };
                    if connection.outbox.is_closed() {
                        let _ = subscription.reply.send(Err(QueueFrameError::Closed));
                        continue;
                    }
                    if subscription.subscription.topics.contains(&Topic::Selfreg) {
                        if connection.role != Role::Ui {
                            let result = connection.outbox.response(Response {
                                id: subscription.response.id,
                                outcome: quartz_protocol::ResponseOutcome::Err {
                                    error: quartz_protocol::ProtocolError::new(
                                        quartz_protocol::ErrorKind::Forbidden,
                                    ),
                                },
                            });
                            let _ = subscription.reply.send(result);
                            continue;
                        }
                        if subscription.selfreg_snapshot.is_none() {
                            self.request_selfreg(Some(subscription));
                            return;
                        }
                    }
                    let mut dates = self.desired_dates();
                    let needs_days =
                        subscription
                            .subscription
                            .topics
                            .iter()
                            .any(|topic| match topic {
                                Topic::Day(date) => !dates.contains(date),
                                _ => false,
                            });
                    if needs_days {
                        dates.extend(subscription.subscription.topics.iter().filter_map(|topic| {
                            match topic {
                                Topic::Day(date) => Some(*date),
                                _ => None,
                            }
                        }));
                        self.request_versions(dates, VersionAction::Subscribe(subscription));
                        return;
                    }
                    let prepared = self.versions.updates.borrow().clone();
                    self.complete_subscription(subscription, Ok(prepared));
                }
                SubscriptionChange::Unsubscribe {
                    id,
                    subscription,
                    reply,
                } => {
                    if let Some(connection) = self.connections.get_mut(&id) {
                        for topic in subscription.topics {
                            match topic {
                                Topic::State => connection.state = StateSubscription::Absent,
                                Topic::Day(date) => {
                                    if connection.days.remove(&date).is_some() {
                                        self.reconciliation = ReconcileVersions::Required;
                                    }
                                }
                                Topic::Selfreg => connection.selfreg = None,
                                Topic::Control => {}
                            }
                            connection.outbox.unsubscribe(topic);
                        }
                    }
                    // Shared dates do not need another database turn.
                    if self.reconciliation == ReconcileVersions::Required {
                        let published = self.versions.updates.borrow();
                        if self.desired_dates().iter().eq(published.days.keys()) {
                            self.reconciliation = ReconcileVersions::Current;
                        }
                    }
                    let _ = reply.send(());
                }
            }
        }
    }
    fn complete_versions(&mut self, completed: VersionCompletion) {
        match completed.action {
            VersionAction::Subscribe(subscription) => {
                self.complete_subscription(subscription, completed.result)
            }
            VersionAction::Reconcile => {
                if let Err(error) = completed.result {
                    tracing::warn!(?error, "could not reconcile day version subscriptions");
                    self.reconciliation =
                        ReconcileVersions::RetryAt(tokio::time::Instant::now() + RECONCILE_RETRY);
                }
            }
        }
    }
    fn complete_subscription(
        &mut self,
        pending: PendingSubscription,
        prepared: Result<
            crate::persistence::version_dispatch::PublishedVersions,
            quartz_protocol::ProtocolError,
        >,
    ) {
        let result = self.install_subscription(&pending, prepared);
        if result.is_err() {
            // The publisher may have installed candidate dates before response admission failed.
            self.reconciliation = ReconcileVersions::Required;
        }
        if pending.reply.send(result).is_err() {
            tracing::debug!("subscriber left before registry acknowledgement");
        }
    }
    fn install_subscription(
        &mut self,
        pending: &PendingSubscription,
        prepared: Result<
            crate::persistence::version_dispatch::PublishedVersions,
            quartz_protocol::ProtocolError,
        >,
    ) -> Result<(), QueueFrameError> {
        let connection = self
            .connections
            .get_mut(&pending.id)
            .ok_or(QueueFrameError::Closed)?;
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                return connection.outbox.response(Response {
                    id: pending.response.id,
                    outcome: quartz_protocol::ResponseOutcome::Err { error },
                });
            }
        };
        let days = pending
            .subscription
            .topics
            .iter()
            .filter_map(|topic| match topic {
                Topic::Day(date) => Some(*date),
                _ => None,
            })
            .map(|date| {
                prepared
                    .days
                    .get(&date)
                    .cloned()
                    .ok_or(QueueFrameError::Closed)
            })
            .collect::<Result<Vec<_>, _>>()?;
        connection.outbox.response(pending.response.clone())?;
        if let Some(snapshot) = &pending.selfreg_snapshot {
            if connection.selfreg.is_none() {
                connection.outbox.selfreg(Arc::clone(snapshot));
            }
            connection.selfreg = Some(Arc::clone(snapshot));
            self.selfreg_dirty = true;
        }
        for changed in days {
            if let std::collections::btree_map::Entry::Vacant(entry) =
                connection.days.entry(changed.date)
            {
                connection.outbox.day(changed.clone());
                entry.insert(changed);
            }
        }
        if pending.subscription.topics.contains(&Topic::State)
            && connection.state == StateSubscription::Absent
        {
            connection.state = StateSubscription::Subscribed;
            connection.outbox.state(self.status.borrow().snapshot());
        }
        Ok(())
    }
    fn prune_days(&mut self, removed_days: BTreeSet<quartz_protocol::topic::LocalDate>) {
        if !removed_days.is_subset(&self.desired_dates()) {
            self.reconciliation = ReconcileVersions::Required;
        }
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
    /// Bounds the barrier when a regression waits for an unserviced database command.
    const TEST_BARRIER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);

    #[tokio::test]
    async fn registry_controls_remain_available_while_subscription_digest_waits() {
        let status =
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("waiting-digest".into()));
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
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("rejected-ui".into()));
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
                    state: quartz_protocol::UiState::Starting,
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
                crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("cli-prune".into()));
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
            let status = crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId(
                "shared-prune".into(),
            ));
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
            let day = quartz_protocol::query::DayChanged {
                date,
                versions: quartz_protocol::query::QueryVersions("test".into()),
            };
            let (_sender, receiver) = mpsc::channel(REGISTRY_MAILBOX_CAPACITY);
            let mut registry = ConnectionRegistry {
                selfreg: None,
                selfreg_updates: watch::channel(()).1,
                selfreg_in_flight: FuturesUnordered::new(),
                selfreg_dirty: false,
                selfreg_retry: ReconcileVersions::Current,
                selfreg_date: status.subscribe().borrow().logical_date(),
                receiver,
                ui: Arc::new(|_| Ok(())),
                status: status.subscribe(),
                versions: channel.port,
                browser_streams: status.browser_streams(),
                browser: BrowserCapturePort::noop(),
                connections: BTreeMap::new(),
                pending: VecDeque::new(),
                versions_in_flight: FuturesUnordered::new(),
                reconciliation: ReconcileVersions::Current,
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
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("tray-rollover".into()));
        let database = crate::persistence::query_dispatch::test_support::TestDatabase::start();
        let today: quartz_protocol::topic::LocalDate = "2025-01-02".parse().expect("today");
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
                    state: quartz_protocol::UiState::Starting,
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
                crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("registry".into()));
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
                        state: quartz_protocol::UiState::Starting,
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
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("orphan-day".into()));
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
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("date-scoped".into()));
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
        let affected: quartz_protocol::topic::LocalDate = "2025-01-02".parse().expect("affected");
        let unaffected: quartz_protocol::topic::LocalDate =
            "2025-01-20".parse().expect("unaffected");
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
        let review = quartz_protocol::selfreg::SelfregOpenReview::Pending {
            preselect_allow: false,
            object: "00000000-0000-4000-8000-000000000001".parse().expect("id"),
            generation: quartz_protocol::selfreg::ChainGeneration(2),
            event_uuid: "00000000-0000-4000-8000-000000000002".parse().expect("id"),
            version: quartz_protocol::selfreg::SelfregVersion(4),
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
