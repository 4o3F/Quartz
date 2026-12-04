#![cfg_attr(
    not(test),
    expect(dead_code, reason = "reserved for C1 selfreg integration")
)]

use super::deadlines::{DeadlineOccurrence, ProtocolDeadline};
use crate::{
    rules::{
        registry::{ExecutedRules, RegistryResult, RegistryShell, RunRegistryCommandError},
        selfreg::{PrecedentRuleRef, PreparePrecedentError, PreparedPrecedent},
    },
    store::{
        rules::ExecutePrecedentWritesError,
        selfreg::{self as storage, Event},
    },
};
use quartz_domain::capture::{RowId, RunId};
use quartz_domain::facts::QueryRange;
use quartz_domain::rules::registry::RuleSnapshot;
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::signal::{Evidence, Signal, SignalKind};
use quartz_domain::selfreg::{
    ctdp, rsip,
    signal::{ObjectId, RequestId, SignalSource, UtcMillis},
};
use quartz_domain::{capture::UtcInstant, rules::Rule};
use quartz_protocol::selfreg::ChainId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use snafu::Snafu;
use std::sync::Arc;

#[cfg(test)]
mod acceptance;
#[cfg(any(test, feature = "test-support"))]
pub mod calls;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) mod calls;
#[cfg(any(test, feature = "test-support"))]
pub mod external;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) mod external;
mod fingerprint;
#[cfg(any(test, feature = "test-support"))]
pub mod focus;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) mod focus;
pub mod hotkeys;
#[cfg(any(test, feature = "test-support"))]
pub mod monitor;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) mod monitor;
#[cfg(any(test, feature = "test-support"))]
pub mod policy;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) mod policy;
mod recovery;
pub mod toast;
pub mod tray;

pub(crate) const REPLAY_VERSION: u32 = 2;

#[derive(Debug, Clone)]
pub enum Command {
    Focus(Box<calls::focus::WriteRequest>),
    Policy(Box<calls::policy::WriteRequest>),
    External(Box<crate::selfreg_external::VerifiedSignal>),
    Deadline(ProtocolDeadline),
    Monitor(Box<MonitorCandidate>),
    Ctdp(ctdp::Command),
    Rsip(rsip::Command),
    AllowWithRule {
        command: ctdp::UserCommand,
        rule: Box<Rule>,
    },
}
impl Command {
    fn identity(&self) -> (RequestId, SignalSource) {
        match self {
            Self::Ctdp(
                ctdp::Command::TrayComplete { request_uuid, .. }
                | ctdp::Command::TrayAbandon { request_uuid, .. },
            ) => (request_uuid.clone(), SignalSource::Tray),
            Self::Focus(request) => {
                let (request_uuid, _) = request.identity();
                (request_uuid.0.clone().into(), SignalSource::User)
            }
            Self::Policy(request) => {
                let (request_uuid, _) = request.identity();
                (request_uuid.0.clone().into(), SignalSource::User)
            }
            Self::External(verified) => {
                (verified.request_uuid().0.clone().into(), verified.source())
            }
            Self::Deadline(deadline) => (deadline.request_uuid(), SignalSource::Monitor),
            Self::Monitor(candidate) => {
                (candidate.signal.request_uuid.clone(), SignalSource::Monitor)
            }
            Self::Ctdp(ctdp::Command::User(command)) | Self::AllowWithRule { command, .. } => {
                (command.request_uuid.clone(), SignalSource::User)
            }
            Self::Ctdp(ctdp::Command::Deadline(command)) => {
                (command.request_uuid.clone(), SignalSource::Monitor)
            }
            Self::Ctdp(ctdp::Command::Signal(signal))
            | Self::Rsip(rsip::Command::Signal(signal))
            | Self::Rsip(rsip::Command::Evidence { signal, .. }) => {
                (signal.request_uuid.clone(), signal.source.clone())
            }
            Self::Rsip(rsip::Command::User(command)) => {
                (command.request_uuid.clone(), SignalSource::User)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureBarrier {
    pub run: RunId,
    pub sequence: u64,
}
impl CaptureBarrier {
    pub(super) fn admits(self, required: Self) -> bool {
        self.run == required.run && self.sequence >= required.sequence
    }
}
#[derive(Debug, Clone)]
pub struct MonitorCandidate {
    pub kind: CaptureFactKind,
    pub task: Option<MonitorTaskRef>,
    pub committed_ids: Option<(u64, u64)>,
    pub barrier: CaptureBarrier,
    pub first: RowId,
    pub last: RowId,
    pub signal: Signal,
    pub expected_version: i64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CaptureFactKind {
    Interval,
    Availability,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MonitorTaskRef {
    pub session: RequestId,
    pub generation: u64,
    pub rule_epoch: u64,
    pub metadata_version: i64,
}
impl MonitorCandidate {
    pub(super) fn validate(&self) -> Result<(), Error> {
        if self.signal.source != SignalSource::Monitor
            || self.signal.kind != SignalKind::ReportSuspected
            || self.signal.object.is_none()
            || self.signal.evidence != Evidence::None
            || self.first.get() == 0
            || self.first > self.last
        {
            return Err(Error::InvalidMonitor);
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Request {
    pub uuid: RequestId,
    pub expected_version: i64,
    pub command: Command,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub request_uuid: RequestId,
    pub event_ids: Vec<i64>,
    pub state_version: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub ctdp: ctdp::State,
    pub rsip: rsip::State,
    pub last_event_id: i64,
    pub replay_version: u32,
    pub incomplete: std::collections::BTreeSet<ObjectId>,
    pub confirmed: std::collections::BTreeSet<ObjectId>,
}
impl Snapshot {
    pub(crate) fn operable(&self, object: &quartz_domain::selfreg::signal::ObjectId) -> bool {
        !self.incomplete.contains(object) || self.confirmed.contains(object)
    }
    fn apply(&self, events: &[Event]) -> Result<Self, Error> {
        let mut candidate = self.clone();
        for event in events {
            match event {
                Event::HistoryRedacted {
                    metadata, affected, ..
                } => {
                    if *affected {
                        candidate.incomplete.insert(metadata.object.clone());
                        candidate.confirmed.remove(&metadata.object);
                    }
                }
                Event::Ctdp(event) => {
                    if matches!(event, ctdp::Event::ChainReset { .. })
                        && candidate.incomplete.contains(&event.metadata().object)
                    {
                        candidate.confirmed.insert(event.metadata().object.clone());
                    }
                    candidate.ctdp = ctdp::apply(&candidate.ctdp, event)
                        .map_err(|source| Error::Ctdp { source })?
                }
                Event::Rsip(event) => {
                    if candidate
                        .incomplete
                        .contains(&event.metadata().common.object)
                        && matches!(
                            event,
                            rsip::Event::PolicyLit { .. }
                                | rsip::Event::PolicyStrengthReset { .. }
                                | rsip::Event::PolicySettled { .. }
                        )
                    {
                        candidate
                            .confirmed
                            .insert(event.metadata().common.object.clone());
                    }
                    candidate.rsip = rsip::apply(&candidate.rsip, event)
                        .map_err(|source| Error::Rsip { source })?
                }
            }
        }
        Ok(candidate)
    }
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

#[derive(Debug, Snafu)]
#[snafu(module)]
pub enum Error {
    #[snafu(display("stale protocol deadline"))]
    StaleDeadline,
    #[snafu(display("protocol request was deleted"))]
    RequestDeleted,
    #[snafu(display("protocol history requires user confirmation"))]
    HistoryIncomplete,
    #[snafu(display("protocol deadline has not elapsed"))]
    NotDue,
    #[snafu(display("monitor report requires a capture barrier"))]
    BarrierRequired,
    #[snafu(display("capture evidence has not committed"))]
    BarrierPending,
    #[snafu(display("capture barrier belongs to another run"))]
    StaleCapture,
    #[snafu(display("invalid monitor candidate"))]
    InvalidMonitor,
    #[snafu(display("monitor plan is stale"))]
    StaleMonitor,
    #[snafu(display("could not read monitor categories"))]
    MonitorCategories {
        source: crate::store::categories::ExecuteCategoryCommandError,
    },
    #[snafu(display("focus request rejected"))]
    Focus { kind: quartz_protocol::ErrorKind },
    #[snafu(display("busy"))]
    Busy,
    #[snafu(display("selfreg is disabled"))]
    Disabled,
    #[snafu(display("request_conflict"))]
    RequestConflict,
    #[snafu(display("version_conflict: expected {expected}, actual {actual}"))]
    VersionConflict { expected: i64, actual: i64 },
    #[snafu(display("request uuid does not match command"))]
    RequestIdentity,
    #[snafu(display("machine condition must use the dedicated user append command"))]
    MachineCondition,
    #[snafu(display("selfreg cache must be rebuilt"))]
    NotLoaded,
    #[snafu(display("protocol storage failed"))]
    Storage { source: storage::Error },
    #[snafu(display("ctdp command or replay failed"))]
    Ctdp { source: ctdp::Error },
    #[snafu(display("rsip command or replay failed"))]
    Rsip { source: rsip::Error },
    #[snafu(display("external signal failed"))]
    External {
        source: crate::selfreg_external::Error,
    },
    #[snafu(display("could not encode protocol request"))]
    Json { source: serde_json::Error },
    #[snafu(display("could not prepare machine precedent"))]
    PrepareRule { source: PreparePrecedentError },
    #[snafu(display("could not persist machine precedent"))]
    ExecuteRule { source: ExecutePrecedentWritesError },
    #[snafu(display("protocol clock is outside supported range"))]
    Clock {
        source: quartz_domain::capture::AdvanceTimeError,
    },
    #[snafu(display("could not resolve protocol logical day"))]
    Context { source: crate::query::RunQueryError },
    #[snafu(display("could not read protocol clock"))]
    ReadClock {
        source: crate::core::sources::ReadClockError,
    },
    #[snafu(display("could not evaluate policy checks"))]
    PolicyQuery { source: crate::query::RunQueryError },
    #[snafu(display("protocol generation is outside storage range"))]
    Generation,
    #[snafu(display("protocol committed but rule publication failed"))]
    PublishCommitted {
        receipt: Receipt,
        source: RunRegistryCommandError,
    },
}
impl From<storage::Error> for Error {
    fn from(source: storage::Error) -> Self {
        Self::Storage { source }
    }
}
impl From<serde_json::Error> for Error {
    fn from(source: serde_json::Error) -> Self {
        Self::Json { source }
    }
}

#[derive(Debug)]
pub struct Selfreg {
    cache: Option<Arc<Snapshot>>,
    previews: focus::Tickets,
    policy_previews: policy::Tickets,
}

impl Selfreg {
    pub(super) fn deadlines(
        &self,
        connection: &mut storage::SelfregTx<'_>,
    ) -> Result<Vec<ProtocolDeadline>, Error> {
        let snapshot = self.snapshot()?;
        let mut deadlines = Vec::new();
        for (id, chain) in snapshot.ctdp.chains() {
            if !snapshot.operable(id) {
                continue;
            }
            let session = match &chain.phase {
                ctdp::ChainPhase::Running(session)
                | ctdp::ChainPhase::AwaitingJudgment(session) => session,
                ctdp::ChainPhase::Ready => continue,
            };
            if let Some(at) = session.deadline {
                deadlines.push(ProtocolDeadline::new(
                    connection.chain_id(id)?,
                    id.clone(),
                    chain.generation,
                    at,
                    DeadlineOccurrence::Task {
                        started_by: session.request_uuid.clone(),
                    },
                ));
            }
        }
        for (id, chain) in snapshot.ctdp.reservations() {
            if !snapshot.operable(id) {
                continue;
            }
            let active = match &chain.phase {
                ctdp::ReservationPhase::Waiting(active)
                | ctdp::ReservationPhase::AwaitingJudgment(active) => active,
                ctdp::ReservationPhase::Ready => continue,
            };
            if let Some(at) = active.deadline {
                let expired = snapshot.ctdp.pending(id).map_err(|source| Error::Ctdp { source })?.iter().any(|pending| {
                    matches!(pending.reason, ctdp::SuspicionReason::ReservationExpired { attempt, stage } if attempt == active.generation && stage == active.stage)
                });
                if !expired {
                    deadlines.push(ProtocolDeadline::new(
                        connection.chain_id(id)?,
                        id.clone(),
                        active.generation,
                        at,
                        DeadlineOccurrence::Reservation {
                            chain_generation: chain.generation,
                            stage: active.stage,
                        },
                    ));
                }
            }
        }
        let mut pending = Vec::new();
        for deadline in deadlines {
            if connection.request(&deadline.request_uuid())?.is_none() {
                pending.push(deadline);
            }
        }
        pending.sort_by(ProtocolDeadline::order);
        Ok(pending)
    }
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
    fn load_request(
        &self,
        connection: &mut storage::SelfregTx<'_>,
        request: &Request,
    ) -> Result<LoadedRequest, Error> {
        if !connection.enabled()? {
            return Err(Error::Disabled);
        }
        if let Command::External(verified) = &request.command {
            verified
                .validate(connection)
                .map_err(|source| Error::External { source })?;
        }
        let external_source = connection.external_source_id(&request.command.identity().1)?;
        // Replays do not require a loaded cache or fresh command dependencies.
        if let Some(stored) = connection.request(&request.uuid)? {
            return Ok(LoadedRequest::Replay(stored));
        }
        let current = self.snapshot()?;
        let persisted_version = connection.last_event_id()?;
        let redactions = connection.redaction_ranges()?;
        let focus = match &request.command {
            Command::Focus(request) => Some(focus::Loaded::load(self, connection, request)),
            _ => None,
        };
        let monitor_evidence = match &request.command {
            Command::Monitor(candidate) => Some(match candidate.kind {
                CaptureFactKind::Interval => connection.capture_evidence(
                    candidate.barrier.run,
                    candidate.first,
                    candidate.last,
                ),
                CaptureFactKind::Availability => match candidate.committed_ids {
                    Some((first, last)) => {
                        connection.availability_evidence(candidate.barrier.run, first, last)
                    }
                    None => Ok(None),
                },
            }),
            _ => None,
        };
        let rule_object = match &request.command {
            Command::AllowWithRule {
                command:
                    ctdp::UserCommand {
                        action: ctdp::UserAction::JudgeAllow { target, .. },
                        ..
                    },
                ..
            } => Some(connection.chain_id(&target.object)),
            Command::Focus(request) => match request.as_ref() {
                calls::focus::WriteRequest::JudgeAllow(r)
                    if matches!(
                        &r.precedent,
                        quartz_protocol::selfreg::PrecedentChoice::New {
                            machine_condition: Some(_),
                            ..
                        }
                    ) =>
                {
                    Some(connection.chain_id(&r.suspect.object.0.clone().into()))
                }
                _ => None,
            },
            _ => None,
        };
        Ok(LoadedRequest::Fresh(Box::new(LoadedState {
            current,
            persisted_version,
            redactions,
            focus,
            monitor_evidence,
            rule_object,
            external_source,
        })))
    }

    // All storage and clock observations are supplied by the caller.
    fn decide(
        &self,
        request: Request,
        hash: String,
        loaded: LoadedRequest,
        rules: &RuleSnapshot,
        context: &common::Context,
    ) -> Result<Decision, Error> {
        let loaded = match loaded {
            LoadedRequest::Replay(stored) => {
                if stored.hash != hash {
                    return Err(Error::RequestConflict);
                }
                if stored.deleted {
                    return Err(Error::RequestDeleted);
                }
                return Ok(Decision::Replay(storage::decode(&stored.receipt)?));
            }
            LoadedRequest::Fresh(loaded) => *loaded,
        };
        let current = loaded.current;
        let persisted_version = loaded.persisted_version;
        if current.last_event_id != persisted_version {
            return Err(Error::VersionConflict {
                expected: current.last_event_id,
                actual: persisted_version,
            });
        }
        let creation = match &request.command {
            Command::Focus(request) => {
                matches!(request.as_ref(), calls::focus::WriteRequest::Create(_))
            }
            Command::Policy(request) => {
                matches!(request.as_ref(), calls::policy::WriteRequest::Create(_))
            }
            _ => false,
        };
        if creation && request.expected_version != 0 {
            return Err(Error::Focus {
                kind: quartz_protocol::ErrorKind::BadRequest,
            });
        }
        if !creation && request.expected_version != persisted_version {
            return Err(Error::VersionConflict {
                expected: request.expected_version,
                actual: persisted_version,
            });
        }
        if redacted(&loaded.redactions, context.at) {
            return Err(Error::RequestDeleted);
        }
        let explanation = match &request.command {
            Command::Focus(request) => match request.as_ref() {
                calls::focus::WriteRequest::Report(report) => report.explanation.clone(),
                _ => None,
            },
            _ => None,
        };
        let light_explanation = match &request.command {
            Command::Policy(request) => match request.as_ref() {
                calls::policy::WriteRequest::Light(light) => light.explanation.clone(),
                _ => None,
            },
            _ => None,
        };
        let command = match request.command {
            Command::Focus(request) => self.prepare_focus(
                loaded.focus.ok_or(Error::NotLoaded)?,
                rules,
                *request,
                &current,
                context,
            )?,
            Command::Policy(request) => self.prepare_policy(rules, *request, &current, context)?,
            other => other,
        };
        let mut external = None;
        let mut publish = true;
        let events: Vec<Event> = match command {
            Command::Focus(request) => focus::save_chain_events(*request, &current, context)?,
            Command::Policy(_) => {
                return Err(Error::Focus {
                    kind: quartz_protocol::ErrorKind::BadRequest,
                });
            }
            Command::External(verified) => {
                let decision = external::decide(
                    &current,
                    verified.payload(),
                    verified.source(),
                    verified.request_uuid().0.clone().into(),
                    context,
                )?;
                external = Some(verified);
                publish = decision.publish;
                decision.events
            }
            Command::Deadline(deadline) => {
                if !deadline.is_current(&current.ctdp) {
                    return Err(Error::StaleDeadline);
                }
                if context.at < deadline.at {
                    return Err(Error::NotDue);
                }
                match &deadline.occurrence {
                    DeadlineOccurrence::Monitor(_) => return Err(Error::InvalidMonitor),
                    DeadlineOccurrence::Task { .. } => Vec::new(),
                    DeadlineOccurrence::Reservation { stage, .. } => ctdp::decide(
                        &current.ctdp,
                        &ctdp::Command::Deadline(ctdp::DeadlineCommand {
                            request_uuid: request.uuid.clone(),
                            reservation: deadline.uuid.clone(),
                            generation: deadline.generation(),
                            stage: *stage,
                        }),
                        context,
                    )
                    .map_err(|source| Error::Ctdp { source })?
                    .into_iter()
                    .map(Event::Ctdp)
                    .collect(),
                }
            }
            Command::Monitor(candidate) => {
                candidate.validate()?;
                let mut signal = candidate.signal;
                signal.evidence = loaded
                    .monitor_evidence
                    .ok_or(Error::BarrierPending)??
                    .ok_or(Error::BarrierPending)?;
                ctdp::decide(&current.ctdp, &ctdp::Command::Signal(signal), context)
                    .map_err(|source| Error::Ctdp { source })?
                    .into_iter()
                    .map(Event::Ctdp)
                    .collect()
            }
            Command::Ctdp(command) => {
                if matches!(&command, ctdp::Command::Signal(signal) if signal.source == SignalSource::Monitor && signal.kind == SignalKind::ReportSuspected)
                {
                    return Err(Error::BarrierRequired);
                }
                if let ctdp::Command::User(ctdp::UserCommand {
                    action:
                        ctdp::UserAction::JudgeAllow {
                            target,
                            precedent: ctdp::PrecedentChoice::New(precedent),
                        },
                    ..
                }) = &command
                {
                    focus::validate_precedent_text(&current.ctdp, &target.object, &precedent.text)?;
                    if precedent.machine_condition.is_some() {
                        return Err(Error::MachineCondition);
                    }
                }
                ctdp::decide(&current.ctdp, &command, context)
                    .map_err(|source| Error::Ctdp { source })?
                    .into_iter()
                    .map(Event::Ctdp)
                    .collect()
            }
            Command::AllowWithRule { command, rule } => {
                let ctdp::UserAction::JudgeAllow {
                    target,
                    precedent: ctdp::PrecedentChoice::New(precedent),
                } = &command.action
                else {
                    return Err(Error::MachineCondition);
                };
                focus::validate_precedent_text(&current.ctdp, &target.object, &precedent.text)?;
                if precedent.machine_condition.is_some() {
                    return Err(Error::MachineCondition);
                }
                let object = loaded.rule_object.ok_or(Error::MachineCondition)??;
                let generation = i64::try_from(target.generation).map_err(|_| Error::Generation)?;
                return Ok(Decision::AppendRule(Box::new(PendingRule {
                    state: DecisionState {
                        current,
                        redactions: loaded.redactions,
                        request_uuid: request.uuid,
                        hash,
                        external_source: loaded.external_source,
                        explanation,
                        light_explanation,
                        publish,
                    },
                    command,
                    rule,
                    object,
                    generation,
                })));
            }
            Command::Rsip(command) => {
                let context = common::Context {
                    at: context.at,
                    logical_day: common::LogicalDay {
                        date: context.logical_day.date,
                        start: context.logical_day.start,
                        end: context.logical_day.end,
                    },
                };
                rsip::decide(&current.rsip, &command, &context)
                    .map_err(|source| match source {
                        rsip::Error::AlreadySettled | rsip::Error::AlreadyPending => Error::Focus {
                            kind: quartz_protocol::ErrorKind::SelfregStale {
                                current_version: quartz_protocol::selfreg::SelfregVersion(
                                    current.last_event_id as u64,
                                ),
                            },
                        },
                        source => Error::Rsip { source },
                    })?
                    .into_iter()
                    .map(Event::Rsip)
                    .collect()
            }
        };

        let state = DecisionState {
            current,
            redactions: loaded.redactions,
            request_uuid: request.uuid,
            hash,
            external_source: loaded.external_source,
            explanation,
            light_explanation,
            publish,
        };
        Ok(Decision::Apply(Box::new(state.finish(events, external)?)))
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
fn redacted(ranges: &[QueryRange], at: UtcMillis) -> bool {
    ranges
        .iter()
        .any(|range| range.start <= at.get() && at.get() < range.end)
}

// Registry compilation supplies the versioned reference before the pure state transition.
fn finish_rule(
    state: DecisionState,
    mut command: ctdp::UserCommand,
    reference: &PrecedentRuleRef,
    context: &common::Context,
) -> Result<Change, Error> {
    let ctdp::UserAction::JudgeAllow {
        precedent: ctdp::PrecedentChoice::New(precedent),
        ..
    } = &mut command.action
    else {
        return Err(Error::MachineCondition);
    };
    precedent.machine_condition = Some(ctdp::MachineConditionRef {
        full_name: reference.target.to_string(),
        version: reference.version.get(),
    });
    let events = ctdp::decide(&state.current.ctdp, &ctdp::Command::User(command), context)
        .map_err(|source| Error::Ctdp { source })?
        .into_iter()
        .map(Event::Ctdp)
        .collect();
    state.finish(events, None)
}

impl DecisionState {
    fn finish(
        self,
        mut events: Vec<Event>,
        external: Option<Box<crate::selfreg_external::VerifiedSignal>>,
    ) -> Result<Change, Error> {
        if let Some(text) = self.explanation {
            for event in &mut events {
                if let Event::Ctdp(ctdp::Event::ViolationSuspected { explanation, .. }) = event {
                    *explanation = Some(text.clone());
                }
            }
        }
        if let Some(text) = self.light_explanation {
            for event in &mut events {
                if let Event::Rsip(rsip::Event::PolicyLit { explanation, .. }) = event {
                    *explanation = Some(text.clone());
                }
            }
        }
        let resetting = events
            .iter()
            .any(|e| matches!(e, Event::Ctdp(ctdp::Event::ChainReset { .. })));
        for event in &events {
            let metadata = event.metadata();
            let signal_at = match event {
                Event::Ctdp(e) => e.metadata().signal_at,
                Event::Rsip(e) => e.metadata().common.signal_at,
                Event::HistoryRedacted { .. } => None,
            };
            if redacted(&self.redactions, signal_at.unwrap_or(metadata.at)) {
                return Err(Error::RequestDeleted);
            }
            let explicit_policy = matches!(
                event,
                Event::Rsip(
                    rsip::Event::PolicyGroupCreated { .. }
                        | rsip::Event::PolicyGroupMemberFailed { .. }
                        | rsip::Event::PolicyGroupMemberRelit { .. }
                        | rsip::Event::PolicyLit { .. }
                        | rsip::Event::PolicyStrengthReset { .. }
                        | rsip::Event::PolicySettled { .. }
                        | rsip::Event::SettlementDeferred { .. }
                        | rsip::Event::PoliciesExtinguished { .. }
                        | rsip::Event::PolicyUpdated { .. }
                )
            );
            let definition = matches!(
                event,
                Event::Ctdp(
                    ctdp::Event::ChainUpdated { .. }
                        | ctdp::Event::ChainArchived { .. }
                        | ctdp::Event::ReservationUpdated { .. }
                        | ctdp::Event::ReservationArchived { .. }
                )
            );
            if !self.current.operable(metadata.object)
                && !resetting
                && !explicit_policy
                && !definition
            {
                return Err(Error::HistoryIncomplete);
            }
        }

        let candidate = self.current.apply(&events)?;
        let touched: std::collections::BTreeSet<_> = events
            .iter()
            .map(|event| event.metadata().object.clone())
            .collect();
        let excluded = candidate
            .incomplete
            .iter()
            .filter(|id| !candidate.operable(id) && !touched.contains(*id))
            .cloned()
            .collect();
        let reset_notices = toast::ResetNotice::from_events(&events, &candidate);
        let receipt = Receipt {
            request_uuid: self.request_uuid,
            event_ids: Vec::new(),
            state_version: candidate.last_event_id,
        };
        Ok(Change {
            events,
            candidate,
            receipt,
            excluded,
            reset_notices,
            external,
            hash: self.hash,
            external_source: self.external_source,
            publish: self.publish,
        })
    }
}

struct Committed<'registry> {
    candidate: Snapshot,
    rules: Option<ExecutedRules<'registry>>,
    reset_notices: Vec<toast::ResetNotice>,
}

impl Change {
    fn persist<'registry>(
        mut self,
        connection: &mut storage::SelfregTx<'_>,
        prepared: Option<PreparedPrecedent<'registry>>,
        context: &common::Context,
    ) -> Result<(Receipt, Option<Committed<'registry>>), Error> {
        if !self.events.is_empty() {
            connection.save_objects(
                &self.candidate.ctdp,
                &self.candidate.rsip,
                context.at,
                &self.excluded,
            )?;
        }
        connection.insert_request(
            &self.receipt.request_uuid,
            &self.hash,
            context.at,
            self.external_source,
        )?;
        let rules = prepared
            .map(|prepared| {
                let at = UtcInstant::try_from(context.at.get())
                    .map_err(|source| Error::Clock { source })?;
                prepared
                    .execute(&mut connection.rules(), at)
                    .map_err(|source| Error::ExecuteRule { source })
            })
            .transpose()?;
        // insert_event resolves object and suspect-event references after object writes
        // and earlier event inserts in this transaction.
        // SQLite assigns event ids during insertion; only then can the receipt be finalized.
        self.receipt.event_ids = self
            .events
            .iter()
            .enumerate()
            .map(|(index, event)| connection.insert_event(event, index, self.external_source))
            .collect::<Result<_, _>>()?;
        self.candidate.last_event_id = self
            .receipt
            .event_ids
            .last()
            .copied()
            .unwrap_or(self.candidate.last_event_id);
        self.receipt.state_version = self.candidate.last_event_id;
        connection.save_receipt(&self.receipt.request_uuid, &self.receipt)?;
        if let Some(verified) = &self.external {
            verified
                .touch(connection)
                .map_err(|source| Error::External { source })?;
        }
        if !self.publish {
            return Ok((self.receipt, None));
        }
        Ok((
            self.receipt,
            Some(Committed {
                candidate: self.candidate,
                rules,
                reset_notices: self.reset_notices,
            }),
        ))
    }
}

#[cfg(test)]
mod tests;
