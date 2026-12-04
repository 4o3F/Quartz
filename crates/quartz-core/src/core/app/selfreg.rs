#[cfg(test)]
mod acceptance;
pub(crate) mod calls;
pub(crate) mod external;
mod fingerprint;
pub(crate) mod focus;
pub mod hotkeys;
pub(crate) mod monitor;
pub(crate) mod policy;
pub(in crate::core::app) mod port;
mod recovery;
#[cfg(any(test, feature = "test-support"))]
mod test_support;
#[cfg(any(test, feature = "test-support"))]
pub use test_support::SelfregPortBuilder;
pub mod toast;
pub mod tray;

pub(crate) const REPLAY_VERSION: u32 = 2;

mod command;
mod conversion;
mod decision;
mod error;
mod loading;
mod persistence;
mod schedule;
mod snapshot;

pub use command::{
    CaptureBarrier, CaptureFactKind, Command, MonitorCandidate, MonitorTaskRef, Request,
};
pub use error::Error;
pub use snapshot::Snapshot;

use decision::finish_rule;
use persistence::Committed;
use quartz_data::{
    rules::registry::{RegistryResult, RegistryShell},
    store::selfreg::{self as storage, Event},
};
use quartz_domain::{
    facts::QueryRange,
    rules::Rule,
    selfreg::{
        common, ctdp,
        signal::{Evidence, ObjectId, RequestId},
    },
};
use quartz_schema::selfreg::ChainId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub request_uuid: RequestId,
    pub event_ids: Vec<i64>,
    pub state_version: i64,
}

#[derive(Debug)]
pub struct Publication {
    pub reset_notices: Vec<toast::ResetNotice>,
    pub snapshot: Arc<Snapshot>,
    pub rules: Option<RegistryResult>,
}
#[derive(Debug)]
pub struct Outcome {
    pub receipt: Receipt,
    pub publication: Option<Publication>,
}

#[derive(Debug)]
pub struct Selfreg {
    cache: Option<Arc<Snapshot>>,
    previews: focus::Tickets,
    policy_previews: policy::Tickets,
}

impl Selfreg {
    pub fn load(connection: &mut storage::SelfregDb<'_>) -> Result<Self, Error> {
        let cache = connection.transaction::<_, Error>(|connection| {
            let events = connection.load_events()?;
            recovery::replay(connection, events)
        })?;
        Ok(Self {
            cache: Some(Arc::new(cache)),
            previews: Default::default(),
            policy_previews: Default::default(),
        })
    }

    pub fn snapshot(&self) -> Result<Arc<Snapshot>, Error> {
        self.cache.clone().ok_or(Error::NotLoaded)
    }

    pub fn rebuild(&mut self, connection: &mut storage::SelfregDb<'_>) -> Result<(), Error> {
        self.cache = None;
        *self = Self::load(connection)?;
        Ok(())
    }

    pub fn handle(
        &mut self,
        connection: &mut storage::SelfregDb<'_>,
        registry: &mut RegistryShell,
        request: Request,
        context: &common::Context,
    ) -> Result<Outcome, Error> {
        if request.command.identity().0 != request.uuid {
            return Err(Error::RequestIdentity);
        }
        let hash = match &request.command {
            Command::External(verified) => verified.hash().to_owned(),
            _ => quartz_domain::text::encode_hex(&Sha256::digest(fingerprint::encode(&request)?)),
        };
        let transaction = connection.immediate::<_, Error>(|connection| {
            let loaded = self.load_request(connection, &request)?;
            let decision =
                self.decide(request, hash, loaded, &registry.snapshots().load(), context)?;
            let (change, prepared) = match decision {
                Decision::Replay(receipt) => return Ok((receipt, None)),
                Decision::Apply(change) => (change, None),
                Decision::AppendRule(pending) => {
                    let PendingRule {
                        state,
                        command,
                        rule,
                        object,
                        generation,
                    } = *pending;
                    let append = registry
                        .append_precedent_rule(object, generation, *rule)
                        .map_err(|source| Error::PrepareRule { source })?;
                    let change = finish_rule(state, command, append.reference(), context)?;
                    (Box::new(change), Some(append))
                }
            };
            change.persist(connection, prepared, context)
        })?;
        let (receipt, committed) = transaction;
        let publication = if let Some(Committed {
            candidate,
            rules,
            reset_notices,
        }) = committed
        {
            let snapshot = Arc::new(candidate);
            self.cache = Some(snapshot.clone());
            let rules = rules
                .map(|rules| rules.publish())
                .transpose()
                .map_err(|source| Error::PublishCommitted {
                    receipt: receipt.clone(),
                    source,
                })?;
            Some(Publication {
                snapshot,
                rules,
                reset_notices,
            })
        } else {
            None
        };
        Ok(Outcome {
            receipt,
            publication,
        })
    }
}

enum LoadedRequest {
    Replay(storage::StoredRequest),
    Fresh(Box<LoadedState>),
}
struct LoadedState {
    current: Arc<Snapshot>,
    persisted_version: i64,
    redactions: Vec<QueryRange>,
    focus: Option<focus::Loaded>,
    monitor_evidence: Option<Result<Option<Evidence>, storage::Error>>,
    rule_object: Option<Result<ChainId, storage::Error>>,
    external_source: Option<i64>,
}

enum Decision {
    Replay(Receipt),
    Apply(Box<Change>),
    AppendRule(Box<PendingRule>),
}
struct PendingRule {
    state: DecisionState,
    command: ctdp::UserCommand,
    rule: Box<Rule>,
    object: ChainId,
    generation: i64,
}
struct DecisionState {
    current: Arc<Snapshot>,
    redactions: Vec<QueryRange>,
    request_uuid: RequestId,
    hash: String,
    external_source: Option<i64>,
    explanation: Option<String>,
    light_explanation: Option<String>,
    publish: bool,
}
struct Change {
    events: Vec<Event>,
    candidate: Snapshot,
    receipt: Receipt,
    excluded: std::collections::BTreeSet<ObjectId>,
    reset_notices: Vec<toast::ResetNotice>,
    external: Option<Box<crate::selfreg_external::VerifiedSignal>>,
    hash: String,
    external_source: Option<i64>,
    publish: bool,
}
#[cfg(test)]
mod tests;
