#![cfg_attr(
    not(test),
    expect(dead_code, reason = "reserved for C1 selfreg integration")
)]

use super::deadlines::{DeadlineOccurrence, ProtocolDeadline};
use crate::{
    rules::{
        registry::{RegistryResult, RegistryShell, RunRegistryCommandError},
        selfreg::PreparePrecedentError,
    },
    store::{
        rules::{ExecutePrecedentWritesError, RuleSetTransaction},
        selfreg::{self as storage, Event},
    },
};
use diesel::{Connection, SqliteConnection};
use quartz_domain::capture::{RowId, RunId};
use quartz_domain::{capture::UtcInstant, rules::Rule};
use quartz_protocols::signal::{Evidence, Signal, SignalKind};
use quartz_protocols::{
    ctdp, rsip,
    signal::{RequestId, SignalSource},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use snafu::Snafu;
use std::sync::Arc;

#[cfg(test)]
mod acceptance;
pub(crate) mod external;
mod fingerprint;
pub(crate) mod focus;
pub(crate) mod hotkeys;
pub(crate) mod monitor;
pub(crate) mod policy;
mod recovery;
pub(crate) mod toast;
pub(crate) mod tray;

pub(crate) const REPLAY_VERSION: u32 = 2;

#[derive(Debug, Clone)]
pub(crate) enum Command {
    Focus(Box<crate::ipc::selfreg::focus::WriteRequest>),
    Policy(Box<crate::ipc::selfreg::policy::WriteRequest>),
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
            Self::Focus(request) => (
                request
                    .identity()
                    .0
                    .to_string()
                    .parse()
                    .expect("canonical uuid"),
                SignalSource::User,
            ),
            Self::Policy(request) => (
                request
                    .identity()
                    .0
                    .to_string()
                    .parse()
                    .expect("canonical uuid"),
                SignalSource::User,
            ),
            Self::External(verified) => (
                verified
                    .request_uuid()
                    .to_string()
                    .parse()
                    .expect("canonical request uuid"),
                verified.source(),
            ),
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
pub(crate) struct CaptureBarrier {
    pub run: RunId,
    pub sequence: u64,
}
impl CaptureBarrier {
    pub(super) fn admits(self, required: Self) -> bool {
        self.run == required.run && self.sequence >= required.sequence
    }
}
#[derive(Debug, Clone)]
pub(crate) struct MonitorCandidate {
    pub kind: CaptureFactKind,
    pub task: Option<MonitorTaskRef>,
    pub(super) committed_ids: Option<(u64, u64)>,
    pub barrier: CaptureBarrier,
    pub first: RowId,
    pub last: RowId,
    pub signal: Signal,
    pub expected_version: i64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum CaptureFactKind {
    Interval,
    Availability,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct MonitorTaskRef {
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
pub(crate) struct Request {
    pub uuid: RequestId,
    pub expected_version: i64,
    pub command: Command,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Receipt {
    pub request_uuid: RequestId,
    pub event_ids: Vec<i64>,
    pub state_version: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub ctdp: ctdp::State,
    pub rsip: rsip::State,
    pub last_event_id: i64,
    pub replay_version: u32,
    pub incomplete: std::collections::BTreeSet<quartz_protocols::signal::ObjectId>,
    pub confirmed: std::collections::BTreeSet<quartz_protocols::signal::ObjectId>,
}
impl Snapshot {
    pub(crate) fn operable(&self, object: &quartz_protocols::signal::ObjectId) -> bool {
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
                    if candidate.incomplete.contains(&event.metadata().object)
                        && matches!(
                            event,
                            rsip::Event::PolicyLit { .. }
                                | rsip::Event::PolicyStrengthReset { .. }
                                | rsip::Event::PolicySettled { .. }
                        )
                    {
                        candidate.confirmed.insert(event.metadata().object.clone());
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
pub(crate) struct Publication {
    pub reset_notices: Vec<toast::ResetNotice>,
    pub snapshot: Arc<Snapshot>,
    pub rules: Option<RegistryResult>,
}
#[derive(Debug)]
pub(crate) struct Outcome {
    pub receipt: Receipt,
    pub publication: Option<Publication>,
}

#[derive(Debug, Snafu)]
#[snafu(module)]
pub(crate) enum Error {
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
    #[snafu(display("protocol transaction failed"))]
    Database { source: diesel::result::Error },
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
impl From<diesel::result::Error> for Error {
    fn from(source: diesel::result::Error) -> Self {
        Self::Database { source }
    }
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
pub(crate) struct Selfreg {
    cache: Option<Arc<Snapshot>>,
    previews: focus::Tickets,
    policy_previews: policy::Tickets,
}

impl Selfreg {
    pub(crate) fn begin_policy_checks(
        &self,
        reader: &mut Option<crate::store::ReadOnlyStore>,
        day: rsip::LogicalDay,
        zone: jiff::tz::TimeZone,
        rules: Arc<quartz_domain::rules::registry::RuleSnapshot>,
    ) -> Result<crate::query::selfreg::PolicyCheckJob, Error> {
        let snapshot = self.snapshot()?;
        let requests = snapshot
            .rsip
            .settlements_on(&day)
            .map_err(|source| Error::Rsip { source })?
            .into_iter()
            .filter_map(|status| {
                let policy = status.policy;
                if policy.failed || !snapshot.operable(&policy.definition.id) {
                    return None;
                }
                let check = match &policy.definition.evaluation {
                    rsip::EvaluationMode::Manual => return None,
                    rsip::EvaluationMode::Automatic { check }
                    | rsip::EvaluationMode::AutomaticSuggestion { check } => check.clone(),
                };
                Some(crate::query::selfreg::PolicyCheck {
                    policy: policy.definition.id.clone(),
                    configuration_version: policy.configuration_version,
                    check,
                })
            })
            .collect();
        crate::query::selfreg::PolicyCheckJob::start(reader, day, zone, rules, requests)
            .map_err(|source| Error::PolicyQuery { source })
    }
    pub(super) fn deadlines(
        &self,
        connection: &mut SqliteConnection,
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
                    storage::object_id(connection, id)?,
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
                        storage::object_id(connection, id)?,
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
            if storage::request(connection, &deadline.request_uuid())?.is_none() {
                pending.push(deadline);
            }
        }
        pending.sort_by(ProtocolDeadline::order);
        Ok(pending)
    }
    pub(crate) fn load(connection: &mut SqliteConnection) -> Result<Self, Error> {
        let cache = connection.transaction::<_, Error, _>(|connection| {
            let events = storage::load_events(connection)?;
            recovery::replay(connection, events)
        })?;
        Ok(Self {
            cache: Some(Arc::new(cache)),
            previews: Default::default(),
            policy_previews: Default::default(),
        })
    }

    pub(crate) fn snapshot(&self) -> Result<Arc<Snapshot>, Error> {
        self.cache.clone().ok_or(Error::NotLoaded)
    }

    pub(crate) fn rebuild(&mut self, connection: &mut SqliteConnection) -> Result<(), Error> {
        self.cache = None;
        *self = Self::load(connection)?;
        Ok(())
    }

    pub(crate) fn handle(
        &mut self,
        connection: &mut SqliteConnection,
        registry: &mut RegistryShell,
        request: Request,
        context: &ctdp::Context,
    ) -> Result<Outcome, Error> {
        if request.command.identity().0 != request.uuid {
            return Err(Error::RequestIdentity);
        }
        let hash = match &request.command {
            Command::External(verified) => verified.hash().to_owned(),
            _ => quartz_domain::text::encode_hex(&Sha256::digest(fingerprint::encode(&request)?)),
        };
        let transaction = connection.immediate_transaction::<_, Error, _>(|connection| {
            if !storage::enabled(connection)? {
                return Err(Error::Disabled);
            }
            if let Command::External(verified) = &request.command { verified.validate(connection).map_err(|source| Error::External { source })?; }
            let (_, source) = request.command.identity();
            let external_source = storage::external_source_id(connection, &source)?;
            if let Some(stored) = storage::request(connection, &request.uuid)? {
                if stored.hash != hash {
                    return Err(Error::RequestConflict);
                }
                if stored.deleted { return Err(Error::RequestDeleted); }
                let receipt = storage::decode(&stored.receipt)?;
                return Ok((receipt, None));
            }
            let current = self.snapshot()?;
            let persisted_version = storage::last_event_id(connection)?;
            if current.last_event_id != persisted_version {
                return Err(Error::VersionConflict {
                    expected: current.last_event_id,
                    actual: persisted_version,
                });
            }
            let creation = match &request.command {
                Command::Focus(request) => matches!(request.as_ref(), crate::ipc::selfreg::focus::WriteRequest::Create(_)),
                Command::Policy(request) => matches!(request.as_ref(), crate::ipc::selfreg::policy::WriteRequest::Create(_)),
                _ => false,
            };
            if creation && request.expected_version != 0 {
                return Err(Error::Focus { kind: quartz_protocol::ErrorKind::BadRequest });
            }
            if !creation && request.expected_version != persisted_version {
                return Err(Error::VersionConflict {
                    expected: request.expected_version,
                    actual: persisted_version,
                });
            }
            if storage::redaction::contains(connection, context.at)? { return Err(Error::RequestDeleted); }
            let explanation = match &request.command {
                Command::Focus(request) => match request.as_ref() {
                    crate::ipc::selfreg::focus::WriteRequest::Report(report) => report.explanation.clone(),
                    _ => None,
                },
                _ => None,
            };
            let light_explanation = match &request.command {
                Command::Policy(request) => match request.as_ref() {
                    crate::ipc::selfreg::policy::WriteRequest::Light(light) => light.explanation.clone(),
                    _ => None,
                },
                _ => None,
            };
            let command = match request.command {
                Command::Focus(request) => self.prepare_focus(connection, registry, *request, &current, context)?,
                Command::Policy(request) => self.prepare_policy(registry, *request, &current, context)?,
                other => other,
            };
            let mut external = None;
            let mut prepared = None;
            let mut events: Vec<Event> = match command {
                Command::Focus(request) => focus::save_chain_events(*request, &current, context)?,
                Command::Policy(_) => return Err(Error::Focus { kind: quartz_protocol::ErrorKind::BadRequest }),
                Command::External(verified) => {
                    let events = external::events(&current, &verified, context)?;
                    external = Some(verified);
                    events
                }
                Command::Deadline(deadline) => {
                    if !deadline.is_current(&current.ctdp) { return Err(Error::StaleDeadline); }
                    if context.at < deadline.at { return Err(Error::NotDue); }
                    match &deadline.occurrence {
                        DeadlineOccurrence::Monitor(_) => return Err(Error::InvalidMonitor),
                        DeadlineOccurrence::Task { .. } => Vec::new(),
                        DeadlineOccurrence::Reservation { stage, .. } => {
                            ctdp::decide(&current.ctdp, &ctdp::Command::Deadline(ctdp::DeadlineCommand {
                                request_uuid: request.uuid.clone(), reservation: deadline.uuid.clone(), generation: deadline.generation(), stage: *stage,
                            }), context).map_err(|source| Error::Ctdp { source })?.into_iter().map(Event::Ctdp).collect()
                        }
                    }
                }
                Command::Monitor(candidate) => {
                    candidate.validate()?;
                    let mut signal = candidate.signal;
                    signal.evidence = match candidate.kind {
                        CaptureFactKind::Interval => storage::capture_evidence(connection, candidate.barrier.run, candidate.first, candidate.last)?,
                        CaptureFactKind::Availability => match candidate.committed_ids {
                            Some((first, last)) => storage::availability_evidence(connection, candidate.barrier.run, first, last)?,
                            None => None,
                        },
                    }.ok_or(Error::BarrierPending)?;
                    ctdp::decide(&current.ctdp, &ctdp::Command::Signal(signal), context)
                        .map_err(|source| Error::Ctdp { source })?.into_iter().map(Event::Ctdp).collect()
                }
                Command::Ctdp(command) => {
                    if matches!(&command, ctdp::Command::Signal(signal) if signal.source == SignalSource::Monitor && signal.kind == SignalKind::ReportSuspected) {
                        return Err(Error::BarrierRequired);
                    }
                    if let ctdp::Command::User(ctdp::UserCommand {
                        action:
                            ctdp::UserAction::JudgeAllow {
                                target,
                                precedent: ctdp::PrecedentChoice::New(precedent),
                            },
                        ..
                    }) = &command {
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
                Command::AllowWithRule { mut command, rule } => {
                    let ctdp::UserAction::JudgeAllow {
                        target,
                        precedent: ctdp::PrecedentChoice::New(precedent),
                    } = &mut command.action
                    else {
                        return Err(Error::MachineCondition);
                    };
                    focus::validate_precedent_text(&current.ctdp, &target.object, &precedent.text)?;
                    if precedent.machine_condition.is_some() {
                        return Err(Error::MachineCondition);
                    }
                    let object = storage::object_id(connection, &target.object)?;
                    let generation =
                        i64::try_from(target.generation).map_err(|_| Error::Generation)?;
                    let append = registry
                        .append_precedent_rule(object, generation, *rule)
                        .map_err(|source| Error::PrepareRule { source })?;
                    let reference = append.reference();
                    precedent.machine_condition = Some(ctdp::MachineConditionRef {
                        full_name: reference.target.to_string(),
                        version: reference.version.get(),
                    });
                    let events =
                        ctdp::decide(&current.ctdp, &ctdp::Command::User(command), context)
                            .map_err(|source| Error::Ctdp { source })?;
                    prepared = Some(append);
                    events.into_iter().map(Event::Ctdp).collect()
                }
                Command::Rsip(command) => {
                    let context = rsip::Context {
                        at: context.at,
                        logical_day: rsip::LogicalDay {
                            date: context.logical_day.date.clone(),
                            start: context.logical_day.start,
                            end: context.logical_day.end,
                        },
                    };
                    rsip::decide(&current.rsip, &command, &context)
                        .map_err(|source| match source {
                            rsip::Error::AlreadySettled | rsip::Error::AlreadyPending => Error::Focus {
                                kind: quartz_protocol::ErrorKind::SelfregStale {
                                    current_version: quartz_protocol::SelfregVersion(current.last_event_id as u64),
                                },
                            },
                            source => Error::Rsip { source },
                        })?
                        .into_iter()
                        .map(Event::Rsip)
                        .collect()
                }
            };
            if let Some(text) = explanation {
                for event in &mut events {
                    if let Event::Ctdp(ctdp::Event::ViolationSuspected { explanation, .. }) = event {
                        *explanation = Some(text.clone());
                    }
                }
            }
            if let Some(text) = light_explanation {
                for event in &mut events {
                    if let Event::Rsip(rsip::Event::PolicyLit { explanation, .. }) = event { *explanation = Some(text.clone()); }
                }
            }
            let resetting = events.iter().any(|e| matches!(e, Event::Ctdp(ctdp::Event::ChainReset { .. })));
            for event in &events {
                let metadata = event.metadata();
                let signal_at = match event {
                    Event::Ctdp(e) => e.metadata().signal_at,
                    Event::Rsip(e) => e.metadata().signal_at,
                    Event::HistoryRedacted { .. } => None,
                };
                if storage::redaction::contains(connection, signal_at.unwrap_or(metadata.at))? {
                    return Err(Error::RequestDeleted);
                }
                let explicit_policy = matches!(event, Event::Rsip(rsip::Event::PolicyGroupCreated { .. } | rsip::Event::PolicyGroupMemberFailed { .. } | rsip::Event::PolicyGroupMemberRelit { .. } | rsip::Event::PolicyLit { .. } | rsip::Event::PolicyStrengthReset { .. } | rsip::Event::PolicySettled { .. } | rsip::Event::SettlementDeferred { .. } | rsip::Event::PoliciesExtinguished { .. } | rsip::Event::PolicyUpdated { .. }));
                let definition = matches!(event, Event::Ctdp(ctdp::Event::ChainUpdated { .. } | ctdp::Event::ChainArchived { .. } | ctdp::Event::ReservationUpdated { .. } | ctdp::Event::ReservationArchived { .. }));
                if !current.operable(metadata.object) && !resetting && !explicit_policy && !definition {
                    return Err(Error::HistoryIncomplete);
                }
            }
            let mut candidate = current.apply(&events)?;
            if !events.is_empty() {
                let touched: std::collections::BTreeSet<_> = events.iter().map(|e| e.metadata().object.clone()).collect();
                let excluded = candidate.incomplete.iter().filter(|id| !candidate.operable(id) && !touched.contains(*id)).cloned().collect();
                storage::save_objects(connection, &candidate.ctdp, &candidate.rsip, context.at, &excluded)?;
            }
            storage::insert_request(
                connection,
                &request.uuid,
                &hash,
                context.at,
                external_source,
            )?;
            let rules = prepared
                .map(|prepared| {
                    let at = UtcInstant::try_from(context.at.get())
                        .map_err(|source| Error::Clock { source })?;
                    prepared
                        .execute(&mut RuleSetTransaction::new(connection), at)
                        .map_err(|source| Error::ExecuteRule { source })
                })
                .transpose()?;
            let event_ids: Vec<_> = events
                .iter()
                .enumerate()
                .map(|(index, event)| {
                    storage::insert_event(connection, event, index, external_source)
                })
                .collect::<Result<_, _>>()?;
            candidate.last_event_id = event_ids.last().copied().unwrap_or(current.last_event_id);
            let receipt = Receipt {
                request_uuid: request.uuid,
                event_ids,
                state_version: candidate.last_event_id,
            };
            storage::save_receipt(connection, &receipt.request_uuid, &receipt)?;
            if let Some(verified) = &external { verified.touch(connection).map_err(|source| Error::External { source })?; }
            if external.as_ref().is_some_and(|v| matches!(v.payload(), quartz_protocol::ExternalSignal::Heartbeat { .. })) { return Ok((receipt, None)); }
            let reset_notices = toast::ResetNotice::from_events(&events, &candidate);
            Ok((receipt, Some((candidate, rules, reset_notices))))
        })?;
        let (receipt, committed) = transaction;
        let publication = if let Some((candidate, rules, reset_notices)) = committed {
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

#[cfg(test)]
mod tests;
