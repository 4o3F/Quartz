use super::calls::{self, focus::WriteRequest};
use super::{Command, Error, Selfreg, Snapshot, storage};
use quartz_domain::rules::{
    self, Content, ParseContext, Rule, RuleBody, RuleKind, RuleOrigin, RuleSet, SetHeader,
    registry::RuleSnapshot,
};
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::{
    ctdp,
    signal::{Evidence, ObjectId, RequestId, Signal, SignalKind, SignalSource},
};
use quartz_schema as wire;
use quartz_schema::selfreg::ChainId;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const MAX_PRECEDENT_TEXT_CHARS: usize = 2000;
const MAX_GENERATION_PRECEDENT_BYTES: usize = 256 * 1024;
const PRECEDENT_RECORD_OVERHEAD_BYTES: usize = 256;

pub(super) fn validate_precedent_text(
    state: &ctdp::State,
    object: &ObjectId,
    text: &str,
) -> Result<(), Error> {
    if text.chars().count() > MAX_PRECEDENT_TEXT_CHARS {
        return Err(reject());
    }
    let existing_bytes: usize = state
        .precedents(object)
        .map_err(|source| Error::Ctdp { source })?
        .iter()
        .try_fold(0, |bytes, record| {
            precedent_bytes(&record.precedent.text).map(|size| bytes + size)
        })?;
    if existing_bytes + precedent_bytes(text)? > MAX_GENERATION_PRECEDENT_BYTES {
        return Err(reject());
    }
    Ok(())
}

fn precedent_bytes(text: &str) -> Result<usize, Error> {
    Ok(quartz_data::budget::JsonBytes::measure(&text)? + PRECEDENT_RECORD_OVERHEAD_BYTES)
}

fn reject() -> Error {
    Error::Focus {
        kind: quartz_protocol::ErrorKind::BadRequest,
    }
}
fn stale() -> Error {
    Error::Focus {
        kind: quartz_protocol::ErrorKind::SelfregPreviewStale,
    }
}
fn hierarchy(value: wire::selfreg::FocusHierarchy) -> Result<ctdp::Hierarchy, Error> {
    if value.version != 1 {
        return Err(reject());
    }
    Ok(ctdp::Hierarchy {
        arities: value.arities,
        requirements: value
            .requirements
            .into_iter()
            .map(|level| {
                Ok(ctdp::LevelRequirements {
                    level: level.level,
                    requirements: level
                        .requirements
                        .into_iter()
                        .map(|requirement| {
                            Ok(match requirement {
                                wire::selfreg::FocusGroupRequirement::ReservationAfterUnits {
                                    positions,
                                } => ctdp::GroupRequirement::ReservationAfterUnits {
                                    positions: positions
                                        .into_iter()
                                        .map(|position| position.try_into().map_err(|_| reject()))
                                        .collect::<Result<_, Error>>()?,
                                },
                                wire::selfreg::FocusGroupRequirement::UnitTypeTarget {
                                    unit_type,
                                    count,
                                } => ctdp::GroupRequirement::UnitTypeTarget {
                                    unit_type,
                                    count: count.try_into().map_err(|_| reject())?,
                                },
                            })
                        })
                        .collect::<Result<_, Error>>()?,
                })
            })
            .collect::<Result<_, Error>>()?,
    })
}
fn object(value: &wire::selfreg::ProtocolObjectId) -> ObjectId {
    value.0.clone().into()
}
fn uuid(value: &wire::selfreg::SelfregRequestUuid) -> RequestId {
    value.0.clone().into()
}
fn duration(value: std::num::NonZeroU64) -> Duration {
    Duration::from_millis(value.get())
}
fn task(value: &wire::selfreg::FocusTaskSpec) -> ctdp::TaskSpec {
    match value {
        wire::selfreg::FocusTaskSpec::Fixed { duration_ms } => ctdp::TaskSpec::Fixed {
            duration: duration(*duration_ms),
        },
        wire::selfreg::FocusTaskSpec::Open {} => ctdp::TaskSpec::Open,
    }
}
fn definition(
    value: wire::selfreg::FocusDefinition,
    operation: DefinitionOperation,
) -> Result<ctdp::UserAction, Error> {
    Ok(match value {
        wire::selfreg::FocusDefinition::Chain { definition: d } => {
            let value = ctdp::ChainDefinition {
                version: d.version,
                id: object(&d.id),
                name: d.name,
                marker: d.marker,
                task: task(&d.task),
                observability: d.observability,
                default_unit_type: d.default_unit_type,
                hierarchy: d.hierarchy.map(hierarchy).transpose()?,
                monitor: ctdp::MonitorSettings {
                    version: d.monitor.version,
                    grace: duration(d.monitor.grace_ms),
                    conditions: d
                        .monitor
                        .conditions
                        .into_iter()
                        .map(|c| match c {
                            wire::selfreg::FocusMonitorCondition::Distraction {} => {
                                ctdp::MonitorCondition::Distraction
                            }
                            wire::selfreg::FocusMonitorCondition::Locked { after_ms } => {
                                ctdp::MonitorCondition::Locked {
                                    after: Duration::from_millis(after_ms),
                                }
                            }
                            wire::selfreg::FocusMonitorCondition::Away { after_ms } => {
                                ctdp::MonitorCondition::Away {
                                    after: Duration::from_millis(after_ms),
                                }
                            }
                        })
                        .collect(),
                },
            };
            match operation {
                DefinitionOperation::Create => ctdp::UserAction::CreateChain(value),
                DefinitionOperation::Update => ctdp::UserAction::UpdateChain(value),
            }
        }
        wire::selfreg::FocusDefinition::Reservation { definition: d } => {
            let value = ctdp::ReservationDefinition {
                version: d.version,
                id: object(&d.id),
                target_chain: object(&d.target_chain),
                stages: d
                    .stages
                    .into_iter()
                    .map(|s| ctdp::ReservationStage {
                        signal: s.signal,
                        within: s.within_ms.map(duration),
                    })
                    .collect(),
                per_count: d.per_count_ms.map(duration),
            };
            match operation {
                DefinitionOperation::Create => ctdp::UserAction::CreateReservation(value),
                DefinitionOperation::Update => ctdp::UserAction::UpdateReservation(value),
            }
        }
    })
}
enum DefinitionOperation {
    Create,
    Update,
}
pub(super) fn active(
    snapshot: &Snapshot,
    target: &wire::selfreg::FocusActivityRef,
) -> Result<ObjectId, Error> {
    match target {
        wire::selfreg::FocusActivityRef::Task {
            object: id,
            generation,
            session_uuid,
        } => {
            let id = object(id);
            let chain = snapshot.ctdp.chains().get(&id).ok_or_else(reject)?;
            if chain.generation != generation.0 {
                return Err(stale());
            }
            let session = match &chain.phase {
                ctdp::ChainPhase::Running(s) | ctdp::ChainPhase::AwaitingJudgment(s) => s,
                ctdp::ChainPhase::Ready => return Err(stale()),
            };
            if session.request_uuid != uuid(session_uuid) {
                return Err(stale());
            }
            Ok(id)
        }
        wire::selfreg::FocusActivityRef::Reservation {
            object: id,
            generation,
            stage,
        } => {
            let id = object(id);
            let chain = snapshot.ctdp.reservations().get(&id).ok_or_else(reject)?;
            let reservation = match &chain.phase {
                ctdp::ReservationPhase::Waiting(s)
                | ctdp::ReservationPhase::AwaitingJudgment(s) => s,
                ctdp::ReservationPhase::Ready => return Err(stale()),
            };
            if chain.generation != generation.0 || reservation.stage != *stage as usize {
                return Err(stale());
            }
            Ok(id)
        }
    }
}
fn target(
    connection: &mut storage::read::SelfregRead<'_>,
    value: &wire::selfreg::FocusSuspectRef,
) -> Result<ctdp::JudgmentTarget, Error> {
    let target = connection
        .suspect_target(value.event_id.0.try_into().map_err(|_| reject())?)
        .map_err(|_| stale())?;
    if target.object != object(&value.object) || target.generation != value.generation.0 {
        return Err(stale());
    }
    Ok(target)
}
pub(crate) fn machine(
    value: &wire::selfreg::PrecedentMachineRule,
    snapshot: &RuleSnapshot,
    generation: u64,
) -> Result<Rule, Error> {
    let priority = value.priority.unwrap_or(500);
    if !(0..=1000).contains(&priority) {
        return Err(reject());
    }
    let rule = Rule {
        id: value.id.clone(),
        label: Some(value.label.clone()),
        priority: priority as u16,
        builtin: None,
        body: RuleBody::Precedent {
            caps: value
                .caps
                .map(|caps| rules::PrecedentCaps {
                    continuous_ms: caps.continuous_ms,
                    cumulative_ms: caps.cumulative_ms,
                })
                .filter(|caps| !caps.is_empty()),
            mode: match value.mode {
                wire::rules::RuleMatch::All => rules::MatchMode::All,
                wire::rules::RuleMatch::Any => rules::MatchMode::Any,
            },
            when: value
                .when
                .iter()
                .map(|c| rules::Condition {
                    field: c.field,
                    op: c.op,
                    value: c.value.clone(),
                    case: if c.case_sensitive {
                        rules::CaseSensitivity::Sensitive
                    } else {
                        rules::CaseSensitivity::Folded
                    },
                    negate: c.negate,
                })
                .collect(),
        },
    };
    let set = RuleSet {
        header: SetHeader {
            key: "user.preview".to_owned(),
            kind: RuleKind::Precedent,
            name: "Preview".to_owned(),
            parent: None,
            description: None,
            precedent: Some(
                rules::registry::PrecedentBinding::new(
                    ChainId(1),
                    generation.try_into().map_err(|_| reject())?,
                )
                .map_err(|_| reject())?,
            ),
        },
        content: Content {
            rule: vec![rule],
            order: vec![rules::EntryPosition::Rule(0)],
            ..Default::default()
        },
        locations: Default::default(),
    };
    let parsed = RuleSet::parse(
        "precedent.toml",
        &set.canonical_text(),
        ParseContext {
            origin: RuleOrigin::User,
            references: &snapshot.state().references,
        },
    )
    .map_err(|_| reject())?;
    parsed.content.rule.into_iter().next().ok_or_else(reject)
}
#[derive(Debug)]
struct Ticket {
    binding: String,
    dependencies: String,
    epoch: u64,
    issued: i64,
    ready: Arc<AtomicBool>,
}
#[derive(Debug, Default)]
pub(crate) struct Tickets {
    entries: BTreeMap<String, Ticket>,
    sequence: u64,
}
// Lookup failures are checked when the decision reaches that dependency,
// preserving the command validation order.
pub(super) struct Loaded {
    target: Option<Result<ctdp::JudgmentTarget, Error>>,
    dependencies: Option<Result<String, storage::Error>>,
    ready: bool,
}
impl Loaded {
    pub(super) fn load(
        service: &Selfreg,
        connection: &mut storage::SelfregTx<'_>,
        request: &WriteRequest,
    ) -> Self {
        let suspect = match request {
            WriteRequest::JudgeFail(r) => Some(&r.suspect),
            WriteRequest::JudgeAllow(r) => Some(&r.suspect),
            _ => None,
        };
        let machine = matches!(request, WriteRequest::JudgeAllow(r) if matches!(&r.precedent, wire::selfreg::PrecedentChoice::New { machine_condition: Some(_), .. }));
        let ready = match request {
            WriteRequest::JudgeAllow(r) if machine => r
                .preview_token
                .as_ref()
                .and_then(|token| service.previews.entries.get(&token.0))
                .is_some_and(|ticket| ticket.ready.load(Ordering::Acquire)),
            _ => false,
        };
        Self {
            target: suspect.map(|suspect| target(&mut connection.read(), suspect)),
            dependencies: machine.then(|| connection.preview_dependencies()),
            ready,
        }
    }
    fn target(&mut self) -> Result<ctdp::JudgmentTarget, Error> {
        self.target.take().ok_or_else(stale)?
    }
}
impl Selfreg {
    /// Drops every outstanding allow preview after a committed user write that may rewrite facts
    /// inside a preview window; the next confirmation then fails as stale and the UI re-previews.
    pub(crate) fn invalidate_focus_previews(&mut self) {
        self.previews.entries.clear();
    }
    #[cfg(test)]
    pub(crate) fn test_issue_focus_preview(&mut self) {
        self.previews.sequence += 1;
        self.previews.entries.insert(
            self.previews.sequence.to_string(),
            Ticket {
                binding: String::new(),
                dependencies: String::new(),
                epoch: 0,
                issued: 0,
                ready: Arc::new(AtomicBool::new(true)),
            },
        );
    }
    #[cfg(test)]
    pub(crate) fn focus_preview_count(&self) -> usize {
        self.previews.entries.len()
    }
    pub fn wire_request(request: WriteRequest) -> Result<super::Request, Error> {
        let (id, version) = request.identity();
        Ok(super::Request {
            uuid: uuid(id),
            expected_version: version.0.try_into().map_err(|_| reject())?,
            command: Command::Focus(Box::new(request)),
        })
    }
    fn check_ticket(
        &self,
        loaded: &mut Loaded,
        rules: &RuleSnapshot,
        request: &wire::selfreg::FocusJudgeAllowRequest,
        context: &common::Context,
    ) -> Result<(), Error> {
        let token = request.preview_token.as_ref().ok_or_else(reject)?;
        let ticket = self.previews.entries.get(&token.0).ok_or_else(stale)?;
        let binding = binding(
            request.expected_version,
            &request.suspect,
            &request.precedent,
            request.scope,
        )?;
        if !loaded.ready
            || binding != ticket.binding
            || context.at.get() < ticket.issued
            || context.at.get().saturating_sub(ticket.issued) > 600_000
            || rules.epoch().get() != ticket.epoch
            || loaded.dependencies.take().ok_or_else(stale)?? != ticket.dependencies
        {
            return Err(stale());
        }
        Ok(())
    }
    pub(super) fn prepare_focus(
        &self,
        mut loaded: Loaded,
        rules: &RuleSnapshot,
        request: WriteRequest,
        current: &Snapshot,
        context: &common::Context,
    ) -> Result<Command, Error> {
        let request_uuid = uuid(request.identity().0);
        let signal = |object, kind, evidence| {
            Command::Ctdp(ctdp::Command::Signal(Signal {
                source: SignalSource::User,
                kind,
                object: Some(object),
                at: context.at,
                request_uuid: request_uuid.clone(),
                evidence,
            }))
        };
        let action = match request {
            WriteRequest::Save(r) => return Ok(Command::Focus(Box::new(WriteRequest::Save(r)))),
            WriteRequest::Create(r) => definition(r.definition, DefinitionOperation::Create)?,
            WriteRequest::Update(r) => definition(r.definition, DefinitionOperation::Update)?,
            WriteRequest::Archive(r) => {
                let id = object(&r.object);
                if current.ctdp.chains().contains_key(&id) {
                    ctdp::UserAction::ArchiveChain(id)
                } else {
                    ctdp::UserAction::ArchiveReservation(id)
                }
            }
            WriteRequest::Start(r) => ctdp::UserAction::Start {
                object: object(&r.object),
                goal: r.goal,
                unit_type: r.unit_type,
            },
            WriteRequest::Reserve(r) => {
                if r.stage.is_some_and(|s| s != 0) {
                    return Err(reject());
                }
                return Ok(signal(
                    object(&r.object),
                    SignalKind::Reserve { count: r.count },
                    Evidence::None,
                ));
            }
            WriteRequest::Immediate(r) => {
                let id = object(&r.object);
                let state = current.ctdp.reservations().get(&id).ok_or_else(reject)?;
                let ctdp::ReservationPhase::Waiting(active) = &state.phase else {
                    return Err(stale());
                };
                if state.generation != r.generation.0 || active.stage != r.stage as usize {
                    return Err(stale());
                }
                return Ok(signal(id, SignalKind::Immediate, Evidence::None));
            }
            WriteRequest::Complete(r) => {
                if !matches!(r.target, wire::selfreg::FocusActivityRef::Task { .. }) {
                    return Err(reject());
                }
                ctdp::UserAction::Complete(active(current, &r.target)?)
            }
            WriteRequest::Abandon(r) => {
                if !matches!(r.target, wire::selfreg::FocusActivityRef::Task { .. }) {
                    return Err(reject());
                }
                let object = active(current, &r.target)?;
                if r.tray_confirmation {
                    return Ok(Command::Ctdp(ctdp::Command::TrayAbandon {
                        request_uuid,
                        object,
                    }));
                }
                ctdp::UserAction::Abandon(object)
            }
            WriteRequest::Report(r) => {
                let evidence = match r.evidence {
                    None | Some(wire::selfreg::SelfregEvidence::None {}) => Evidence::None,
                    Some(wire::selfreg::SelfregEvidence::Facts {
                        fact_kind,
                        first,
                        last,
                    }) => {
                        if first.get() == 0 || first > last {
                            return Err(reject());
                        }
                        match fact_kind {
                            wire::selfreg::SelfregFactKind::Foreground => {
                                Evidence::FactRange { first, last }
                            }
                            wire::selfreg::SelfregFactKind::Availability => {
                                Evidence::AvailabilityRange { first, last }
                            }
                        }
                    }
                    Some(wire::selfreg::SelfregEvidence::External { .. }) => return Err(reject()),
                };
                return Ok(signal(
                    active(current, &r.target)?,
                    SignalKind::ReportSuspected,
                    evidence,
                ));
            }
            WriteRequest::JudgeFail(_) => ctdp::UserAction::JudgeFail(loaded.target()?),
            WriteRequest::JudgeAllow(r) => {
                let target = loaded.target()?;
                let precedent = match &r.precedent {
                    wire::selfreg::PrecedentChoice::Existing { id } => {
                        ctdp::PrecedentChoice::Existing(ctdp::PrecedentId::new(id.0.clone().into()))
                    }
                    wire::selfreg::PrecedentChoice::New {
                        id,
                        text,
                        machine_condition,
                    } => {
                        validate_precedent_text(&current.ctdp, &target.object, text.as_str())?;
                        let precedent = ctdp::PrecedentChoice::New(ctdp::Precedent {
                            id: ctdp::PrecedentId::new(id.0.clone().into()),
                            text: text.as_str().to_owned(),
                            machine_condition: None,
                        });
                        if let Some(candidate) = machine_condition {
                            self.check_ticket(&mut loaded, rules, &r, context)?;
                            return Ok(Command::AllowWithRule {
                                command: ctdp::UserCommand {
                                    request_uuid,
                                    action: ctdp::UserAction::JudgeAllow { target, precedent },
                                },
                                rule: Box::new(machine(candidate, rules, r.suspect.generation.0)?),
                            });
                        }
                        precedent
                    }
                };
                ctdp::UserAction::JudgeAllow { target, precedent }
            }
        };
        Ok(Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid,
            action,
        })))
    }
    pub fn preview_focus(
        &mut self,
        store: &mut quartz_data::store::Store,
        registry: &quartz_data::rules::registry::RegistryShell,
        request: wire::selfreg::FocusPreviewAllowRequest,
        context: &common::Context,
    ) -> Result<quartz_data::query::selfreg_preview::Input, Error> {
        let current = self.snapshot()?;
        if request.expected_version.0 != current.last_event_id as u64 {
            return Err(Error::VersionConflict {
                expected: request
                    .expected_version
                    .0
                    .try_into()
                    .map_err(|_| reject())?,
                actual: current.last_event_id,
            });
        }
        let target = target(&mut store.selfreg().read(), &request.suspect)?;
        if !current
            .ctdp
            .pending(&target.object)
            .map_err(|source| Error::Ctdp { source })?
            .iter()
            .any(|p| p.id == target.suspect && p.generation == target.generation)
        {
            return Err(stale());
        }
        let rules = registry.snapshots().load();
        let (text, rule) = match &request.precedent {
            wire::selfreg::PrecedentChoice::New {
                text,
                machine_condition,
                ..
            } => {
                validate_precedent_text(&current.ctdp, &target.object, text.as_str())?;
                (
                    text.as_str().to_owned(),
                    machine_condition
                        .as_ref()
                        .map(|c| machine(c, &rules, target.generation))
                        .transpose()?,
                )
            }
            wire::selfreg::PrecedentChoice::Existing { id } => {
                let records = current
                    .ctdp
                    .precedents(&target.object)
                    .map_err(|source| Error::Ctdp { source })?;
                let record = records
                    .into_iter()
                    .find(|p| p.precedent.id.as_str() == id.to_string())
                    .ok_or_else(reject)?;
                (record.precedent.text.clone(), None)
            }
        };
        if rule.is_some() && request.scope == wire::selfreg::PrecedentScope::TextOnly {
            return Err(reject());
        }
        let range = quartz_data::query::input::QueryRange {
            start: context
                .at
                .get()
                .checked_sub(30 * 86_400_000)
                .ok_or_else(reject)?,
            end: context.at.get(),
        };
        let windows = store
            .selfreg()
            .task_windows(&target.object, range.start, range.end)?;
        let dependencies = store.selfreg().preview_dependencies()?;
        let binding = binding(
            request.expected_version,
            &request.suspect,
            &request.precedent,
            request.scope,
        )?;
        self.previews.sequence = self.previews.sequence.checked_add(1).ok_or_else(reject)?;
        let token = quartz_domain::text::encode_hex(&Sha256::digest(serde_json::to_vec(&(
            &binding,
            context.at,
            self.previews.sequence,
        ))?));
        let ready = Arc::new(AtomicBool::new(false));
        if self.previews.entries.len() >= 128
            && let Some(old) = self
                .previews
                .entries
                .iter()
                .min_by_key(|(_, v)| v.issued)
                .map(|(k, _)| k.clone())
        {
            self.previews.entries.remove(&old);
        }
        self.previews.entries.insert(
            token.clone(),
            Ticket {
                binding,
                dependencies,
                epoch: rules.epoch().get(),
                issued: context.at.get(),
                ready: ready.clone(),
            },
        );
        Ok(quartz_data::query::selfreg_preview::Input {
            rule,
            rules,
            range,
            windows,
            ready,
            response: wire::selfreg::FocusPreviewAllowResponse {
                token: wire::selfreg::SelfregPreviewToken(token),
                version: request.expected_version,
                generation: request.suspect.generation,
                text,
                scope: request.scope,
                days: 30,
                matched_duration_ms: 0,
                capped_duration_ms: 0,
                matched_tasks: 0,
                matched_segments: 0,
                missing_facts: 0,
                applications: vec![],
                domains: vec![],
                application_summaries: vec![],
                domain_summaries: vec![],
                samples: vec![],
                truncated: false,
            },
        })
    }
}
fn binding(
    version: wire::selfreg::SelfregVersion,
    target: &wire::selfreg::FocusSuspectRef,
    precedent: &wire::selfreg::PrecedentChoice,
    scope: wire::selfreg::PrecedentScope,
) -> Result<String, Error> {
    Ok(quartz_domain::text::encode_hex(&Sha256::digest(
        serde_json::to_vec(&(version, target, precedent, scope))?,
    )))
}

pub fn response(
    request: &WriteRequest,
    receipt: &super::Receipt,
) -> Result<calls::focus::Response, quartz_protocol::ProtocolError> {
    let wire = calls::receipt(receipt)?;
    if let WriteRequest::Report(r) = request {
        let (wire::selfreg::FocusActivityRef::Task {
            object, generation, ..
        }
        | wire::selfreg::FocusActivityRef::Reservation {
            object, generation, ..
        }) = &r.target;
        return Ok(calls::focus::Response::Report(
            wire::selfreg::FocusReportResponse {
                suspect: wire::selfreg::FocusSuspectRefView {
                    object: object.clone(),
                    generation: *generation,
                    event_id: *wire
                        .event_ids
                        .first()
                        .ok_or_else(|| calls::error(quartz_protocol::ErrorKind::Internal))?,
                },
                receipt: wire,
            },
        ));
    }
    Ok(calls::focus::Response::Receipt(wire))
}

/// Decides both definitions against a temporary state before persistence.
pub(super) fn save_chain_events(
    request: WriteRequest,
    current: &Snapshot,
    context: &common::Context,
) -> Result<Vec<storage::Event>, Error> {
    let WriteRequest::Save(request) = request else {
        return Err(reject());
    };
    if request.booking.is_some() && request.archive_booking.is_some() {
        return Err(reject());
    }
    let chain_id = object(&request.chain.id);
    let operation = if current.ctdp.chains().contains_key(&chain_id) {
        DefinitionOperation::Update
    } else {
        DefinitionOperation::Create
    };
    let mut actions = vec![definition(
        wire::selfreg::FocusDefinition::Chain {
            definition: request.chain,
        },
        operation,
    )?];
    if let Some(booking) = request.booking {
        if object(&booking.target_chain) != chain_id {
            return Err(reject());
        }
        let operation = if current
            .ctdp
            .reservations()
            .contains_key(&object(&booking.id))
        {
            DefinitionOperation::Update
        } else {
            DefinitionOperation::Create
        };
        if let Some(existing) = current.ctdp.reservations().get(&object(&booking.id))
            && existing.definition.target_chain != chain_id
        {
            return Err(reject());
        }
        actions.push(definition(
            wire::selfreg::FocusDefinition::Reservation {
                definition: booking,
            },
            operation,
        )?);
    }
    if let Some(id) = request.archive_booking {
        let id = object(&id);
        let booking = current.ctdp.reservations().get(&id).ok_or_else(reject)?;
        if booking.definition.target_chain != chain_id {
            return Err(reject());
        }
        actions.push(ctdp::UserAction::ArchiveReservation(id));
    }
    let mut state = current.ctdp.clone();
    let mut events = Vec::new();
    for action in actions {
        let command = ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid(&request.request_uuid),
            action,
        });
        for event in
            ctdp::decide(&state, &command, context).map_err(|source| Error::Ctdp { source })?
        {
            state = ctdp::apply(&state, &event).map_err(|source| Error::Ctdp { source })?;
            events.push(storage::Event::Ctdp(event));
        }
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;

    fn old_decode<T: serde::de::DeserializeOwned>(value: &impl serde::Serialize) -> T {
        serde_json::from_value(serde_json::to_value(value).expect("serialize source"))
            .expect("old conversion")
    }

    #[test]
    fn hierarchy_conversion_matches_json_and_rejects_wide_requirements() {
        let mut value: wire::selfreg::FocusHierarchy = serde_json::from_value(serde_json::json!({
            "version":1,"arities":[3,3],"requirements":[{"level":1,"requirements":[
                {"kind":"reservation_after_units","positions":[1,2]},
                {"kind":"unit_type_target","unit_type":"chapter","count":2}
            ]}]
        }))
        .expect("hierarchy");
        assert_eq!(
            hierarchy(value.clone()).expect("converted"),
            old_decode::<ctdp::Hierarchy>(&value)
        );
        for requirement in [
            wire::selfreg::FocusGroupRequirement::ReservationAfterUnits {
                positions: vec![NonZeroU64::new(u64::from(u32::MAX) + 1).expect("positive")],
            },
            wire::selfreg::FocusGroupRequirement::UnitTypeTarget {
                unit_type: "chapter".into(),
                count: NonZeroU64::new(u64::from(u32::MAX) + 1).expect("positive"),
            },
        ] {
            value
                .requirements
                .first_mut()
                .expect("hierarchy level")
                .requirements = vec![requirement];
            assert!(
                serde_json::from_value::<ctdp::Hierarchy>(
                    serde_json::to_value(&value).expect("JSON")
                )
                .is_err()
            );
            assert!(matches!(
                hierarchy(value.clone()),
                Err(Error::Focus {
                    kind: quartz_protocol::ErrorKind::BadRequest
                })
            ));
        }
        value.version = 2;
        value.requirements.clear();
        assert!(matches!(
            hierarchy(value),
            Err(Error::Focus {
                kind: quartz_protocol::ErrorKind::BadRequest
            })
        ));
    }

    #[test]
    fn focus_definitions_keep_leaf_and_machine_rule_values() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../quartz-protocol/tests/fixtures/selfreg-requests.json"
        )))
        .expect("requests");
        for key in ["focus_create", "focus_update"] {
            let value: wire::selfreg::FocusDefinition = serde_json::from_value(
                fixture
                    .get(key)
                    .expect("indexed item")
                    .get("definition")
                    .expect("definition field")
                    .clone(),
            )
            .expect("definition");
            let action = definition(value.clone(), DefinitionOperation::Create).expect("action");
            match (value, action) {
                (
                    wire::selfreg::FocusDefinition::Chain { definition: source },
                    ctdp::UserAction::CreateChain(actual),
                ) => {
                    assert_eq!(
                        actual.observability,
                        old_decode::<ctdp::Observability>(&source.observability)
                    );
                    assert_eq!(
                        actual.hierarchy,
                        source.hierarchy.as_ref().map(old_decode::<ctdp::Hierarchy>)
                    );
                }
                (
                    wire::selfreg::FocusDefinition::Reservation { definition: source },
                    ctdp::UserAction::CreateReservation(actual),
                ) => {
                    for (actual, source) in actual.stages.iter().zip(source.stages) {
                        assert_eq!(
                            actual.signal,
                            old_decode::<ctdp::StageSignal>(&source.signal)
                        );
                        assert_eq!(actual.within, source.within_ms.map(duration));
                    }
                }
                _ => panic!("definition kind changed"),
            }
        }
        let snapshot = quartz_domain::rules::registry::RuleRegistry::from_state(Default::default())
            .expect("registry")
            .snapshots()
            .load();
        for mode in [wire::rules::RuleMatch::All, wire::rules::RuleMatch::Any] {
            let value: wire::selfreg::PrecedentMachineRule = serde_json::from_value(serde_json::json!({
                "id":"lookup","label":"Lookup","priority":500,"mode":mode,
                "caps":{"continuous_ms":60000,"cumulative_ms":120000},
                "when":[{"field":"app.exe_name","op":"equals","value":"editor.exe","case_sensitive":true,"negate":true}]
            })).expect("machine rule");
            let actual = machine(&value, &snapshot, 1).expect("rule");
            let RuleBody::Precedent { caps, mode, when } = actual.body else {
                panic!("precedent rule");
            };
            assert_eq!(
                caps,
                value.caps.as_ref().map(old_decode::<rules::PrecedentCaps>)
            );
            assert_eq!(mode, old_decode::<rules::MatchMode>(&value.mode));
            let condition = when.first().expect("converted condition");
            let source = value.when.first().expect("source condition");
            assert_eq!(condition.field, old_decode::<rules::Field>(&source.field));
            assert_eq!(condition.op, old_decode::<rules::Operator>(&source.op));
            assert_eq!(condition.case, rules::CaseSensitivity::Sensitive);
            assert!(condition.negate);
        }
    }
}
