//! Subscription admission, day-version reconciliation, and self-regulation push retries.

use super::super::outbox::QueueFrameError;
use super::{Connection, ConnectionId, REGISTRY_MAILBOX_CAPACITY, StateSubscription};
use crate::{
    core::app::{SelfregPort, ports::PublishedStatus},
    persistence::version_dispatch::VersionPort,
};
use futures_util::{StreamExt, stream::FuturesUnordered};
use quartz_protocol::{Response, Role};
use quartz_schema::topic::{Subscribe, Topic};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};
use tokio::sync::{oneshot, watch};

/// Reconciliation failures retry without blocking registry controls.
pub(super) const RECONCILE_RETRY: std::time::Duration = std::time::Duration::from_secs(1);

pub(super) struct SubscriptionReconciler {
    selfreg: Option<crate::core::app::SelfregPort>,
    selfreg_updates: watch::Receiver<()>,
    selfreg_in_flight: FuturesUnordered<SelfregFlight>,
    selfreg_dirty: bool,
    selfreg_retry: ReconcileVersions,
    selfreg_date: quartz_schema::topic::LocalDate,
    versions: crate::persistence::version_dispatch::VersionPort,
    pending: VecDeque<SubscriptionChange>,
    versions_in_flight: FuturesUnordered<VersionFlight>,
    reconciliation: ReconcileVersions,
    publisher: VersionPublisher,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum VersionPublisher {
    Active,
    Stopped,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReconcileVersions {
    Current,
    Required,
    RetryAt(tokio::time::Instant),
}
struct PendingSubscription {
    selfreg_snapshot: Option<Arc<quartz_schema::selfreg::SelfregSnapshot>>,
    id: ConnectionId,
    subscription: Subscribe,
    response: Response,
    reply: oneshot::Sender<Result<(), QueueFrameError>>,
}
enum SubscriptionChange {
    Subscribe(PendingSubscription),
    Unsubscribe {
        id: ConnectionId,
        subscription: quartz_schema::topic::Unsubscribe,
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
                        Arc<quartz_schema::selfreg::SelfregSnapshot>,
                        quartz_protocol::ProtocolError,
                    >,
                ),
            > + Send,
    >,
>;

pub(super) struct ReconciliationEvent(Event);
enum Event {
    SelfregChanged(bool),
    SelfregCompleted(
        Option<PendingSubscription>,
        Result<Arc<quartz_schema::selfreg::SelfregSnapshot>, quartz_protocol::ProtocolError>,
    ),
    SelfregRetry,
    VersionsRetry,
    VersionsCompleted(VersionCompletion),
    VersionsChanged,
}

impl SubscriptionReconciler {
    pub(super) fn new(
        selfreg: Option<SelfregPort>,
        versions: VersionPort,
        logical_date: quartz_schema::topic::LocalDate,
    ) -> Self {
        let updates = selfreg
            .as_ref()
            .map(|port| port.changes())
            .unwrap_or_else(|| watch::channel(()).1);
        Self {
            selfreg,
            selfreg_updates: updates,
            selfreg_in_flight: FuturesUnordered::new(),
            selfreg_dirty: false,
            selfreg_retry: ReconcileVersions::Current,
            selfreg_date: logical_date,
            versions,
            pending: VecDeque::new(),
            versions_in_flight: FuturesUnordered::new(),
            reconciliation: ReconcileVersions::Current,
            publisher: VersionPublisher::Active,
        }
    }
    pub(super) async fn next_event(&mut self) -> ReconciliationEvent {
        let reconciliation = self.reconciliation;
        let selfreg_retry = self.selfreg_retry;
        ReconciliationEvent(tokio::select! {
            changed = self.selfreg_updates.changed(), if self.selfreg.is_some() => {
                Event::SelfregChanged(changed.is_ok())
            }
            completed = self.selfreg_in_flight.next(), if !self.selfreg_in_flight.is_empty() => {
                let (pending, result) = completed.expect("selfreg read exists");
                Event::SelfregCompleted(pending, result)
            }
            () = Self::wait_reconciliation(selfreg_retry) => Event::SelfregRetry,
            () = Self::wait_reconciliation(reconciliation) => Event::VersionsRetry,
            completed = self.versions_in_flight.next(), if !self.versions_in_flight.is_empty() => {
                Event::VersionsCompleted(completed.expect("version request exists"))
            }
            changed = self.versions.updates.changed(), if self.publisher == VersionPublisher::Active => {
                if let Err(error) = changed {
                    tracing::debug!(%error, "day version publisher stopped");
                    self.publisher = VersionPublisher::Stopped;
                }
                Event::VersionsChanged
            }
        })
    }
    pub(super) fn complete(
        &mut self,
        event: ReconciliationEvent,
        connections: &mut BTreeMap<ConnectionId, Connection>,
        status: &watch::Receiver<PublishedStatus>,
    ) {
        match event.0 {
            Event::SelfregChanged(changed) => {
                if changed {
                    self.selfreg_dirty = true;
                }
            }
            Event::SelfregCompleted(pending, result) => {
                self.complete_selfreg(pending, result, connections)
            }
            Event::SelfregRetry => self.selfreg_retry = ReconcileVersions::Current,
            Event::VersionsRetry => self.reconciliation = ReconcileVersions::Required,
            Event::VersionsCompleted(completed) => {
                self.complete_versions(completed, connections, status)
            }
            Event::VersionsChanged => {
                if self.publisher == VersionPublisher::Active {
                    self.update_days(connections);
                }
            }
        }
    }
    pub(super) fn logical_date_changed(&mut self, date: quartz_schema::topic::LocalDate) {
        if date != self.selfreg_date {
            self.selfreg_date = date;
            self.selfreg_dirty = true;
        }
    }
    pub(super) fn subscribe(
        &mut self,
        id: ConnectionId,
        subscription: Subscribe,
        response: Response,
        reply: oneshot::Sender<Result<(), QueueFrameError>>,
        connections: &BTreeMap<ConnectionId, Connection>,
    ) {
        self.queue_change(
            SubscriptionChange::Subscribe(PendingSubscription {
                selfreg_snapshot: None,
                id,
                subscription,
                response,
                reply,
            }),
            connections,
        );
    }
    pub(super) fn unsubscribe(
        &mut self,
        id: ConnectionId,
        subscription: quartz_schema::topic::Unsubscribe,
        reply: oneshot::Sender<()>,
        connections: &BTreeMap<ConnectionId, Connection>,
    ) {
        self.queue_change(
            SubscriptionChange::Unsubscribe {
                id,
                subscription,
                reply,
            },
            connections,
        );
    }
    fn request_selfreg(
        &mut self,
        pending: Option<PendingSubscription>,
        status: &watch::Receiver<PublishedStatus>,
    ) {
        let request = super::super::selfreg::ReadRequest::Snapshot(
            status.borrow().status.instance_id.clone(),
        );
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
    pub(super) fn refresh_selfreg(
        &mut self,
        connections: &mut BTreeMap<ConnectionId, Connection>,
        status: &watch::Receiver<PublishedStatus>,
    ) {
        if self.selfreg_retry == ReconcileVersions::Current
            && self.selfreg_dirty
            && self.selfreg_in_flight.is_empty()
            && self.pending.is_empty()
            && connections
                .values()
                .any(|connection| connection.selfreg.is_some())
        {
            self.selfreg_dirty = false;
            self.request_selfreg(None, status);
        }
    }
    fn complete_selfreg(
        &mut self,
        pending: Option<PendingSubscription>,
        result: Result<
            Arc<quartz_schema::selfreg::SelfregSnapshot>,
            quartz_protocol::ProtocolError,
        >,
        connections: &mut BTreeMap<ConnectionId, Connection>,
    ) {
        match (pending, result) {
            (Some(mut pending), Ok(snapshot)) => {
                pending.selfreg_snapshot = Some(snapshot);
                self.pending
                    .push_front(SubscriptionChange::Subscribe(pending));
            }
            (Some(pending), Err(error)) => {
                let result = connections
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
                for connection in connections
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
                    tokio::time::Instant::now() + super::super::outbox::STATE_PUSH_INTERVAL,
                );
            }
            (None, Err(_)) => {
                for connection in connections
                    .values()
                    .filter(|connection| connection.selfreg.is_some())
                {
                    connection.outbox.close();
                }
            }
        }
    }
    fn update_days(&mut self, connections: &mut BTreeMap<ConnectionId, Connection>) {
        // Copy only the subscribed-date digests before delivering to connection outboxes.
        let state = self.versions.updates.borrow().clone();
        for connection in connections.values_mut() {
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
    fn queue_change(
        &mut self,
        change: SubscriptionChange,
        connections: &BTreeMap<ConnectionId, Connection>,
    ) {
        // Waiting for a digest must not turn the bounded mailbox into an unbounded backlog.
        if self.pending.len() < REGISTRY_MAILBOX_CAPACITY {
            self.pending.push_back(change);
            return;
        }
        match change {
            SubscriptionChange::Subscribe(pending) => {
                let result = connections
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
                if let Some(connection) = connections.get(&id) {
                    connection.outbox.close();
                }
            }
        }
    }
    fn desired_dates(
        &self,
        connections: &BTreeMap<ConnectionId, Connection>,
    ) -> BTreeSet<quartz_schema::topic::LocalDate> {
        connections
            .values()
            .flat_map(|connection| connection.days.keys().copied())
            .collect()
    }
    fn request_versions(
        &mut self,
        dates: BTreeSet<quartz_schema::topic::LocalDate>,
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
    pub(super) fn advance_subscriptions(
        &mut self,
        connections: &mut BTreeMap<ConnectionId, Connection>,
        status: &watch::Receiver<PublishedStatus>,
    ) {
        while self.versions_in_flight.is_empty() && self.selfreg_in_flight.is_empty() {
            if self.reconciliation == ReconcileVersions::Required {
                self.reconciliation = ReconcileVersions::Current;
                self.request_versions(self.desired_dates(connections), VersionAction::Reconcile);
                return;
            }
            let Some(change) = self.pending.pop_front() else {
                return;
            };
            match change {
                SubscriptionChange::Subscribe(subscription) => {
                    let Some(connection) = connections.get(&subscription.id) else {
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
                            self.request_selfreg(Some(subscription), status);
                            return;
                        }
                    }
                    let mut dates = self.desired_dates(connections);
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
                    self.complete_subscription(subscription, Ok(prepared), connections, status);
                }
                SubscriptionChange::Unsubscribe {
                    id,
                    subscription,
                    reply,
                } => {
                    if let Some(connection) = connections.get_mut(&id) {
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
                        if self
                            .desired_dates(connections)
                            .iter()
                            .eq(published.days.keys())
                        {
                            self.reconciliation = ReconcileVersions::Current;
                        }
                    }
                    let _ = reply.send(());
                }
            }
        }
    }
    fn complete_versions(
        &mut self,
        completed: VersionCompletion,
        connections: &mut BTreeMap<ConnectionId, Connection>,
        status: &watch::Receiver<PublishedStatus>,
    ) {
        match completed.action {
            VersionAction::Subscribe(subscription) => {
                self.complete_subscription(subscription, completed.result, connections, status)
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
        connections: &mut BTreeMap<ConnectionId, Connection>,
        status: &watch::Receiver<PublishedStatus>,
    ) {
        let result = self.install_subscription(&pending, prepared, connections, status);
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
        connections: &mut BTreeMap<ConnectionId, Connection>,
        status: &watch::Receiver<PublishedStatus>,
    ) -> Result<(), QueueFrameError> {
        let connection = connections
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
            connection.outbox.state(status.borrow().snapshot());
        }
        Ok(())
    }
    pub(super) fn prune_days(
        &mut self,
        removed_days: BTreeSet<quartz_schema::topic::LocalDate>,
        connections: &BTreeMap<ConnectionId, Connection>,
    ) {
        if !removed_days.is_subset(&self.desired_dates(connections)) {
            self.reconciliation = ReconcileVersions::Required;
        }
    }
}
