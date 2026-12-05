use std::collections::{BTreeMap, VecDeque};

use crate::link::{BRIDGE_CAPACITY, ProgressObserver, Reply, TopicChange};
use crate::request::RequestCoreError;
use quartz_protocol::{JsonValue, MAX_IN_FLIGHT_REQUESTS, Op, RequestId};
use quartz_schema::topic::Topic;
use tokio::{sync::oneshot, time::Instant};

pub(super) struct Pending {
    pub(super) deadline: Instant,
    pub(super) completion: Completion,
}
pub(super) struct Submission {
    pub(super) op: Op,
    pub(super) body: JsonValue,
    pub(super) completion: Completion,
}
pub(super) enum Completion {
    Request {
        invalidates_day: bool,
        reply: Option<Reply>,
        progress: Option<ProgressObserver>,
    },
    Topics {
        change: TopicChange,
        topics: Vec<Topic>,
        reply: Reply,
    },
    DaySubscribed {
        generation: crate::request::DayGeneration,
    },
    ReconcileDays,
    SelfregRefresh {
        change: TopicChange,
    },
    FirstFrame,
    Hidden,
}
impl Completion {
    pub(super) fn fail(self, error: RequestCoreError) {
        match self {
            Self::Request {
                reply: Some(reply), ..
            }
            | Self::Topics { reply, .. } => {
                if reply.send(Err(error)).is_err() {
                    tracing::debug!("UI request cancelled before failure delivery");
                }
            }
            Self::Request { reply: None, .. } => {}
            Self::DaySubscribed { .. } | Self::ReconcileDays => {
                tracing::warn!(%error, "could not reconcile day subscriptions")
            }
            Self::SelfregRefresh { .. } => {
                tracing::warn!(%error, "could not refresh self-regulation subscription")
            }
            Self::Hidden => tracing::warn!(%error, "could not notify core that UI is hidden"),
            Self::FirstFrame => tracing::warn!(%error, "could not acknowledge the UI frame"),
        }
    }
}

#[derive(Default)]
pub(super) struct Requests {
    pub(super) pending: BTreeMap<RequestId, Pending>,
    pub(super) waiting: VecDeque<Submission>,
}

impl Requests {
    pub(super) fn has_wire_capacity(&self) -> bool {
        self.pending.len() < MAX_IN_FLIGHT_REQUESTS
    }
    pub(super) fn can_admit(&self) -> bool {
        self.waiting.is_empty()
            && self.has_wire_capacity()
            && self.occupied_slots() < BRIDGE_CAPACITY
    }
    pub(super) fn occupied_slots(&self) -> usize {
        self.pending
            .values()
            .filter(|pending| {
                !matches!(pending.completion, Completion::Request { reply: None, .. })
            })
            .count()
    }
    pub(super) async fn wait_cancellation(pending: &mut BTreeMap<RequestId, Pending>) {
        std::future::poll_fn(|cx| {
            for pending in pending.values_mut() {
                if let Completion::Request {
                    reply: Some(reply), ..
                } = &mut pending.completion
                    && reply.poll_closed(cx).is_ready()
                {
                    return std::task::Poll::Ready(());
                }
            }
            std::task::Poll::Pending
        })
        .await
    }
    pub(super) fn release_cancelled(&mut self) {
        for pending in self.pending.values_mut() {
            if let Completion::Request {
                reply, progress, ..
            } = &mut pending.completion
                && reply.as_ref().is_some_and(oneshot::Sender::is_closed)
            {
                *reply = None;
                *progress = None;
            }
        }
    }
    pub(super) fn fail_pending(&mut self) {
        for submission in self.waiting.drain(..) {
            submission.completion.fail(RequestCoreError::Disconnected);
        }
        for pending in std::mem::take(&mut self.pending).into_values() {
            pending.completion.fail(RequestCoreError::Disconnected);
        }
    }
}
