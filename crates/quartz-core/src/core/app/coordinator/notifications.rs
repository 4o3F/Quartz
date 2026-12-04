//! Notification ordering and delivery bookkeeping, independent of Windows toast APIs.

use super::super::{
    SelfregIntent, SelfregPublication,
    selfreg::toast::{Action, Activation, ResetNotice},
};
use quartz_domain::selfreg::{
    ctdp,
    signal::{ObjectId, RequestId},
};
use quartz_protocol::settings::SelfregEnabled;
use std::collections::{BTreeMap, BTreeSet};

/// Text and timing used to render one violation. Private observation text is redacted in Debug.
pub struct Content {
    pub chain: String,
    pub task_started: Option<i64>,
    pub occurred: i64,
    pub observation: Option<quartz_data::store::selfreg::notice::Observation>,
}
impl std::fmt::Debug for Content {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Content")
            .field("task_started", &self.task_started)
            .field("occurred", &self.occurred)
            .finish_non_exhaustive()
    }
}

/// Ordered notification work; record completion only after each successful delivery.
pub enum Notification {
    Reset(ResetNotice),
    Violation {
        target: Activation,
        content: Content,
    },
    Remember((ObjectId, RequestId)),
    Retain(BTreeSet<(ObjectId, RequestId)>),
    Clear,
}

impl std::fmt::Debug for Notification {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reset(notice) => formatter
                .debug_struct("Reset")
                .field("object", &notice.object)
                .field("generation", &notice.generation)
                .finish_non_exhaustive(),
            Self::Violation { target, content } => formatter
                .debug_struct("Violation")
                .field("target", target)
                .field("content", content)
                .finish(),
            Self::Remember(key) => formatter.debug_tuple("Remember").field(key).finish(),
            Self::Retain(pending) => formatter.debug_tuple("Retain").field(pending).finish(),
            Self::Clear => formatter.write_str("Clear"),
        }
    }
}

/// Tracks delivered reset generations and pending violations without performing I/O.
#[derive(Debug, Default)]
pub struct Notifications {
    seen: BTreeSet<(ObjectId, RequestId)>,
    reset_generations: BTreeMap<ObjectId, u64>,
}
impl Notifications {
    /// Plans reset notices before violations, preserving publication order.
    pub fn plan(&self, publication: &SelfregPublication) -> Vec<Notification> {
        if publication.settings.enabled != SelfregEnabled::Enabled || publication.snapshot.is_none()
        {
            return vec![Notification::Clear];
        }
        let mut effects = Vec::new();
        let snapshot = publication
            .snapshot
            .as_ref()
            .expect("checked enabled snapshot");
        let mut reset_generations = self.reset_generations.clone();
        for notice in &publication.reset_notices {
            if reset_generations
                .get(&notice.object)
                .is_none_or(|generation| *generation < notice.generation)
            {
                effects.push(Notification::Reset(notice.clone()));
                reset_generations.insert(notice.object.clone(), notice.generation);
            }
        }
        let mut pending = BTreeSet::new();
        for object in snapshot
            .ctdp
            .chains()
            .keys()
            .chain(snapshot.ctdp.reservations().keys())
        {
            for violation in snapshot
                .ctdp
                .pending(object)
                .expect("known protocol object")
            {
                let event: RequestId = violation
                    .id
                    .as_str()
                    .parse()
                    .expect("validated suspect uuid");
                let key = (object.clone(), event.clone());
                pending.insert(key.clone());
                if publication.intent == SelfregIntent::Notify && !self.seen.contains(&key) {
                    let chain = snapshot.ctdp.chains().get(object).or_else(|| {
                        snapshot
                            .ctdp
                            .reservations()
                            .get(object)
                            .and_then(|reservation| {
                                snapshot
                                    .ctdp
                                    .chains()
                                    .get(&reservation.definition.target_chain)
                            })
                    });
                    let task_started = chain.and_then(|chain| match &chain.phase {
                        ctdp::ChainPhase::Running(task)
                        | ctdp::ChainPhase::AwaitingJudgment(task) => Some(task.started_at.get()),
                        ctdp::ChainPhase::Ready => None,
                    });
                    let chain_name = chain.map_or("Quartz", |chain| chain.definition.name.as_str());
                    let target = Activation {
                        action: Action::OpenReview,
                        event,
                        chain: object.clone(),
                        generation: violation.generation,
                        version: snapshot.last_event_id,
                    };
                    effects.push(Notification::Violation {
                        target,
                        content: Content {
                            chain: chain_name.to_owned(),
                            task_started,
                            occurred: violation
                                .metadata
                                .signal_at
                                .unwrap_or(violation.metadata.context.at)
                                .get(),
                            observation: publication
                                .toast_observations
                                .get(&violation.metadata.request_uuid)
                                .cloned(),
                        },
                    });
                } else {
                    effects.push(Notification::Remember(key));
                }
            }
        }
        effects.push(Notification::Retain(pending));
        effects
    }
    /// Advances bookkeeping after the executor finishes an effect, including suppressed toasts.
    pub fn completed(&mut self, effect: Notification) {
        match effect {
            Notification::Reset(notice) => {
                self.reset_generations
                    .insert(notice.object, notice.generation);
            }
            Notification::Violation { target, .. } => {
                self.seen.insert((target.chain, target.event));
            }
            Notification::Remember(key) => {
                self.seen.insert(key);
            }
            Notification::Retain(pending) => self.seen.retain(|key| pending.contains(key)),
            Notification::Clear => self.seen.clear(),
        }
    }
}
