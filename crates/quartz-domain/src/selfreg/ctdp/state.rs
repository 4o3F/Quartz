//! 命令校验与事件应用；本模块不读取时钟或持久化数据。

use super::{
    ActiveReservation, ChainDefinition, JudgmentTarget, PrecedentChoice, PrecedentId,
    ReservationDefinition, ReservationPhase, ReservationState, StageSignal, SuspectId,
    SuspicionReason, TaskSpec,
    adjudication::{self, Adjudications},
    hierarchy::{self, UnitHistory},
};
use crate::selfreg::signal::{
    Evidence, ObjectId, RequestId, Signal, SignalKind, SignalSource, UtcMillis,
};
use serde::{Deserialize, Serialize};
use snafu::Snafu;
use std::collections::BTreeMap;

/// 配置、时钟或状态不允许本次转换。
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
pub enum Error {
    #[snafu(display("unsupported configuration version {version}"))]
    UnsupportedVersion { version: u32 },
    #[snafu(display("invalid protocol definition"))]
    InvalidDefinition,
    #[snafu(display("invalid hierarchy configuration"))]
    InvalidHierarchy,
    #[snafu(display("unit type must not be blank"))]
    InvalidUnitType,
    #[snafu(display("completed node {node} does not exist"))]
    UnknownNode { node: u64 },
    #[snafu(display("duration must be positive whole milliseconds within range"))]
    InvalidDuration,
    #[snafu(display("invalid reservation count"))]
    InvalidCount,
    #[snafu(display("invalid logical day or event clock"))]
    InvalidContext,
    #[snafu(display("object already exists"))]
    ObjectExists,
    #[snafu(display("object does not exist"))]
    UnknownObject,
    #[snafu(display("object is archived"))]
    Archived,
    #[snafu(display("object has an active task or reservation"))]
    Busy,
    #[snafu(display("no task is running"))]
    NoSession,
    #[snafu(display("no reservation is waiting"))]
    NoReservation,
    #[snafu(display("fixed task duration has not elapsed"))]
    TaskNotComplete,
    #[snafu(display("reservation deadline has elapsed"))]
    ReservationOverdue,
    #[snafu(display("deadline has not elapsed"))]
    NotDue,
    #[snafu(display("user judgment is pending"))]
    PendingJudgment,
    #[snafu(display("unexpected reservation signal"))]
    UnexpectedSignal,
    #[snafu(display("event clock precedes the active operation"))]
    TimeOrder,
    #[snafu(display("protocol arithmetic overflow"))]
    Overflow,
    #[snafu(display("event does not match the current state"))]
    InvalidEvent,
    #[snafu(display("signal is not supported by the ctdp foundation"))]
    UnsupportedSignal,
    #[snafu(display("invalid signal evidence or object"))]
    InvalidSignal,
    #[snafu(display("precedent text must not be blank"))]
    InvalidPrecedentText,
    #[snafu(display("invalid machine condition reference"))]
    InvalidMachineCondition,
    #[snafu(display("precedent text already exists as {id}"))]
    PrecedentTextExists { id: PrecedentId },
    #[snafu(display("precedent id already exists as {id}"))]
    PrecedentIdExists { id: PrecedentId },
    #[snafu(display("precedent {id} is not in the current generation"))]
    UnknownPrecedent { id: PrecedentId },
    #[snafu(display("suspected event {id} does not exist"))]
    UnknownSuspect { id: SuspectId },
    #[snafu(display("suspected event {id} already exists"))]
    SuspectExists { id: SuspectId },
    #[snafu(display("suspected event {id} has already been judged"))]
    AlreadyJudged { id: SuspectId },
    #[snafu(display("judgment generation {actual} does not match current generation {expected}"))]
    StaleGeneration { expected: u64, actual: u64 },
}

/// 外壳已经解析的逻辑日及 UTC 边界。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogicalDay {
    pub date: String,
    pub start: UtcMillis,
    pub end: UtcMillis,
}

/// 本次处理的时钟与逻辑日，不在回放时重新求值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub at: UtcMillis,
    pub logical_day: LogicalDay,
}

impl Context {
    fn validate(&self) -> Result<(), Error> {
        let date = self
            .logical_day
            .date
            .parse::<jiff::civil::Date>()
            .map_err(|_| Error::InvalidContext)?;
        if date.to_string() != self.logical_day.date
            || self.at < self.logical_day.start
            || self.at >= self.logical_day.end
        {
            return Err(Error::InvalidContext);
        }
        Ok(())
    }
}

/// 用户入口可发出的定义、任务与裁决命令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserAction {
    CreateChain(ChainDefinition),
    UpdateChain(ChainDefinition),
    ArchiveChain(ObjectId),
    CreateReservation(ReservationDefinition),
    UpdateReservation(ReservationDefinition),
    ArchiveReservation(ObjectId),
    Start {
        object: ObjectId,
        goal: Option<String>,
        unit_type: Option<String>,
    },
    Complete(ObjectId),
    Abandon(ObjectId),
    JudgeFail(JudgmentTarget),
    JudgeAllow {
        target: JudgmentTarget,
        precedent: PrecedentChoice,
    },
}

/// 仅用户入口构造；信号类型没有到该类型的转换或反序列化实现。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserCommand {
    pub request_uuid: RequestId,
    pub action: UserAction,
}

/// 调度外壳提供的预约到期通知。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeadlineCommand {
    pub request_uuid: RequestId,
    pub reservation: ObjectId,
    pub generation: u64,
    pub stage: usize,
}

/// 用户操作、信号与调度通知保持独立。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    TrayAbandon {
        request_uuid: RequestId,
        object: ObjectId,
    },
    TrayComplete {
        request_uuid: RequestId,
        object: ObjectId,
    },
    User(UserCommand),
    Signal(Signal),
    Deadline(DeadlineCommand),
}

impl From<Signal> for Command {
    fn from(signal: Signal) -> Self {
        Self::Signal(signal)
    }
}

/// 已记录事件使用的时钟、来源与定义修订。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventMetadata {
    pub object: ObjectId,
    pub context: Context,
    pub request_uuid: RequestId,
    pub source: SignalSource,
    pub signal_at: Option<UtcMillis>,
    pub configuration_version: u64,
}

/// 追加事件携带转换所需的数据，不依赖当前设置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    ChainCreated {
        metadata: EventMetadata,
        definition: ChainDefinition,
    },
    ChainUpdated {
        metadata: EventMetadata,
        definition: ChainDefinition,
    },
    ChainArchived {
        metadata: EventMetadata,
    },
    ReservationCreated {
        metadata: EventMetadata,
        definition: ReservationDefinition,
    },
    ReservationUpdated {
        metadata: EventMetadata,
        definition: ReservationDefinition,
    },
    ReservationArchived {
        metadata: EventMetadata,
    },
    SessionStarted {
        metadata: EventMetadata,
        session: Session,
    },
    SessionCompleted {
        metadata: EventMetadata,
        node: u64,
    },
    SessionAbandoned {
        metadata: EventMetadata,
    },
    ReservationMade {
        metadata: EventMetadata,
        reservation: ActiveReservation,
    },
    ReservationAdvanced {
        metadata: EventMetadata,
        reservation: ActiveReservation,
    },
    ReservationFulfilled {
        metadata: EventMetadata,
        node: u64,
    },
    ReservationExpired {
        metadata: EventMetadata,
        generation: u64,
        stage: usize,
    },
    ViolationSuspected {
        metadata: EventMetadata,
        evidence: Evidence,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        explanation: Option<String>,
    },
    JudgedFail {
        metadata: EventMetadata,
        target: JudgmentTarget,
    },
    JudgedAllow {
        metadata: EventMetadata,
        target: JudgmentTarget,
        precedent: PrecedentChoice,
    },
    ChainReset {
        metadata: EventMetadata,
        target: JudgmentTarget,
        generation: u64,
    },
}

impl Event {
    /// 返回所有事件共有的元数据。
    #[must_use]
    pub fn metadata(&self) -> &EventMetadata {
        match self {
            Self::ChainCreated { metadata, .. }
            | Self::ChainUpdated { metadata, .. }
            | Self::ChainArchived { metadata }
            | Self::ReservationCreated { metadata, .. }
            | Self::ReservationUpdated { metadata, .. }
            | Self::ReservationArchived { metadata }
            | Self::SessionStarted { metadata, .. }
            | Self::SessionCompleted { metadata, .. }
            | Self::SessionAbandoned { metadata }
            | Self::ReservationMade { metadata, .. }
            | Self::ReservationAdvanced { metadata, .. }
            | Self::ReservationFulfilled { metadata, .. }
            | Self::ReservationExpired { metadata, .. }
            | Self::ViolationSuspected { metadata, .. }
            | Self::JudgedFail { metadata, .. }
            | Self::JudgedAllow { metadata, .. }
            | Self::ChainReset { metadata, .. } => metadata,
        }
    }
}

/// 定义的可用状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefinitionStatus {
    Active,
    Archived,
}

/// 任务保存实际时长、目标和定义修订。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub request_uuid: RequestId,
    pub started_at: UtcMillis,
    pub deadline: Option<UtcMillis>,
    pub task: TaskSpec,
    pub goal: Option<String>,
    pub unit_type: Option<String>,
    pub configuration_version: u64,
    pub reservation: Option<ObjectId>,
}

/// 待裁决时保留任务和节点。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChainPhase {
    Ready,
    Running(Session),
    AwaitingJudgment(Session),
}

/// 一条主链的独立状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainState {
    pub definition: ChainDefinition,
    pub configuration_version: u64,
    pub status: DefinitionStatus,
    pub nodes: u64,
    pub generation: u64,
    pub phase: ChainPhase,
}

/// 多链投影，仅由事件应用修改。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub(super) chains: BTreeMap<ObjectId, ChainState>,
    pub(super) reservations: BTreeMap<ObjectId, ReservationState>,
    pub(super) adjudications: BTreeMap<ObjectId, Adjudications>,
    pub(super) unit_history: BTreeMap<ObjectId, UnitHistory>,
}

impl State {
    /// 返回所有主链，包括归档定义。
    #[must_use]
    pub fn chains(&self) -> &BTreeMap<ObjectId, ChainState> {
        &self.chains
    }

    /// 返回所有预约链，包括归档定义。
    #[must_use]
    pub fn reservations(&self) -> &BTreeMap<ObjectId, ReservationState> {
        &self.reservations
    }

    pub(super) fn chain(&self, id: &ObjectId) -> Result<&ChainState, Error> {
        let chain = self.chains.get(id).ok_or(Error::UnknownObject)?;
        require_active(chain.status)?;
        Ok(chain)
    }

    pub(super) fn reservation(&self, id: &ObjectId) -> Result<&ReservationState, Error> {
        let reservation = self.reservations.get(id).ok_or(Error::UnknownObject)?;
        require_active(reservation.status)?;
        Ok(reservation)
    }

    fn vacant(&self, id: &ObjectId) -> Result<(), Error> {
        if self.chains.contains_key(id) || self.reservations.contains_key(id) {
            return Err(Error::ObjectExists);
        }
        Ok(())
    }

    fn reservation_for(&self, chain: &ObjectId) -> Option<&ReservationState> {
        self.reservations.values().find(|state| {
            &state.definition.target_chain == chain
                && !matches!(state.phase, ReservationPhase::Ready)
        })
    }

    fn chain_ready(&self, id: &ObjectId) -> Result<&ChainState, Error> {
        let chain = self.chain(id)?;
        match chain.phase {
            ChainPhase::Ready => Ok(chain),
            ChainPhase::Running(_) => Err(Error::Busy),
            ChainPhase::AwaitingJudgment(_) => Err(Error::PendingJudgment),
        }
    }

    fn definition_ready(&self, id: &ObjectId) -> Result<(), Error> {
        self.chain_ready(id)?;
        if self.reservation_for(id).is_some() {
            return Err(Error::Busy);
        }
        Ok(())
    }
}

fn require_active(status: DefinitionStatus) -> Result<(), Error> {
    if status == DefinitionStatus::Archived {
        return Err(Error::Archived);
    }
    Ok(())
}

pub(super) fn next(value: u64) -> Result<u64, Error> {
    value.checked_add(1).ok_or(Error::Overflow)
}

pub(super) fn metadata(
    object: &ObjectId,
    version: u64,
    request_uuid: &RequestId,
    source: SignalSource,
    signal_at: Option<UtcMillis>,
    context: &Context,
) -> EventMetadata {
    EventMetadata {
        object: object.clone(),
        context: context.clone(),
        request_uuid: request_uuid.clone(),
        source,
        signal_at,
        configuration_version: version,
    }
}

/// 校验命令并返回一组原子提交的事件。
///
/// # Errors
/// 无效配置、状态冲突、无效裁决或时钟错误返回错误；状态保持不变。
pub fn decide(state: &State, command: &Command, context: &Context) -> Result<Vec<Event>, Error> {
    context.validate()?;
    let events = match command {
        Command::TrayAbandon {
            request_uuid,
            object,
        } => {
            let chain = state.chain(object)?;
            vec![Event::SessionAbandoned {
                metadata: metadata(
                    object,
                    chain.configuration_version,
                    request_uuid,
                    SignalSource::Tray,
                    None,
                    context,
                ),
            }]
        }
        Command::TrayComplete {
            request_uuid,
            object,
        } => {
            let chain = state.chain(object)?;
            vec![Event::SessionCompleted {
                metadata: metadata(
                    object,
                    chain.configuration_version,
                    request_uuid,
                    SignalSource::Tray,
                    None,
                    context,
                ),
                node: next(chain.nodes)?,
            }]
        }
        Command::User(command) => user_events(state, command, context)?,
        Command::Signal(signal) => signal_events(state, signal, context, None)?,
        Command::Deadline(command) => deadline_events(state, command, context)?,
    };
    let mut projected = state.clone();
    for event in &events {
        projected = apply(&projected, event)?;
    }
    Ok(events)
}

fn user_events(
    state: &State,
    command: &UserCommand,
    context: &Context,
) -> Result<Vec<Event>, Error> {
    let make = |object: &ObjectId, version| {
        metadata(
            object,
            version,
            &command.request_uuid,
            SignalSource::User,
            None,
            context,
        )
    };
    let event = match &command.action {
        UserAction::CreateChain(definition) => Event::ChainCreated {
            metadata: make(&definition.id, 1),
            definition: definition.clone(),
        },
        UserAction::UpdateChain(definition) => Event::ChainUpdated {
            metadata: make(
                &definition.id,
                next(state.chain(&definition.id)?.configuration_version)?,
            ),
            definition: definition.clone(),
        },
        UserAction::ArchiveChain(id) => Event::ChainArchived {
            metadata: make(id, next(state.chain(id)?.configuration_version)?),
        },
        UserAction::CreateReservation(definition) => Event::ReservationCreated {
            metadata: make(&definition.id, 1),
            definition: definition.clone(),
        },
        UserAction::UpdateReservation(definition) => Event::ReservationUpdated {
            metadata: make(
                &definition.id,
                next(state.reservation(&definition.id)?.configuration_version)?,
            ),
            definition: definition.clone(),
        },
        UserAction::ArchiveReservation(id) => Event::ReservationArchived {
            metadata: make(id, next(state.reservation(id)?.configuration_version)?),
        },
        UserAction::Start {
            object,
            goal,
            unit_type,
        } => {
            let signal = Signal {
                source: SignalSource::User,
                kind: SignalKind::Start { goal: goal.clone() },
                object: Some(object.clone()),
                at: context.at,
                request_uuid: command.request_uuid.clone(),
                evidence: Evidence::None,
            };
            return signal_events(state, &signal, context, unit_type.as_deref());
        }
        UserAction::Complete(id) => {
            let chain = state.chain(id)?;
            Event::SessionCompleted {
                metadata: make(id, chain.configuration_version),
                node: next(chain.nodes)?,
            }
        }
        UserAction::Abandon(id) => Event::SessionAbandoned {
            metadata: make(id, state.chain(id)?.configuration_version),
        },
        UserAction::JudgeFail(_) | UserAction::JudgeAllow { .. } => {
            return adjudication::decide(state, command, context);
        }
    };
    Ok(vec![event])
}

fn signal_events(
    state: &State,
    signal: &Signal,
    context: &Context,
    unit_type: Option<&str>,
) -> Result<Vec<Event>, Error> {
    validate_evidence(&signal.source, &signal.evidence)?;
    if signal.at > context.at {
        return Err(Error::TimeOrder);
    }
    let id = signal.object.as_ref().ok_or(Error::InvalidSignal)?;
    let make = |object: &ObjectId, version| {
        metadata(
            object,
            version,
            &signal.request_uuid,
            signal.source.clone(),
            Some(signal.at),
            context,
        )
    };
    let event = match &signal.kind {
        SignalKind::Start { goal } => {
            if unit_type.is_some_and(|label| label.trim().is_empty()) {
                return Err(Error::InvalidUnitType);
            }
            let chain = state.chain_ready(id)?;
            let reservation = state.reservation_for(id);
            let task = start_task(chain, reservation, context.at)?;
            let deadline = match &task {
                TaskSpec::Fixed { duration } => {
                    Some(context.at.checked_add(*duration).ok_or(Error::Overflow)?)
                }
                TaskSpec::Open => None,
            };
            let session = Session {
                request_uuid: signal.request_uuid.clone(),
                started_at: context.at,
                deadline,
                task,
                goal: goal.clone(),
                unit_type: unit_type
                    .map(str::to_owned)
                    .or_else(|| chain.definition.default_unit_type.clone()),
                configuration_version: chain.configuration_version,
                reservation: reservation.map(|state| state.definition.id.clone()),
            };
            let mut events = vec![Event::SessionStarted {
                metadata: make(id, chain.configuration_version),
                session,
            }];
            if let Some(reservation) = reservation {
                events.push(Event::ReservationFulfilled {
                    metadata: make(
                        &reservation.definition.id,
                        reservation.configuration_version,
                    ),
                    node: next(reservation.nodes)?,
                });
            }
            return Ok(events);
        }
        SignalKind::Reserve { count } => {
            let reservation = state.reservation(id)?;
            let chain = state.chain_ready(&reservation.definition.target_chain)?;
            Event::ReservationMade {
                metadata: make(id, reservation.configuration_version),
                reservation: ActiveReservation::begin(
                    reservation,
                    &chain.definition.task,
                    *count,
                    context.at,
                )?,
            }
        }
        SignalKind::Immediate => {
            let reservation = state.reservation(id)?;
            let active = waiting(&reservation.phase)?;
            Event::ReservationAdvanced {
                metadata: make(id, active.configuration_version),
                reservation: active.advance(context.at)?,
            }
        }
        SignalKind::ReportSuspected => {
            let version = if let Some(chain) = state.chains.get(id) {
                if signal.source == SignalSource::Monitor
                    && chain.definition.observability == super::Observability::OffComputer
                {
                    return Err(Error::InvalidSignal);
                }
                chain.configuration_version
            } else {
                state.reservation(id)?.configuration_version
            };
            Event::ViolationSuspected {
                explanation: None,
                metadata: make(id, version),
                evidence: signal.evidence.clone(),
            }
        }
        SignalKind::PolicyEvidence { .. } | SignalKind::Heartbeat => {
            return Err(Error::UnsupportedSignal);
        }
    };
    Ok(vec![event])
}

fn start_task(
    chain: &ChainState,
    reservation: Option<&ReservationState>,
    at: UtcMillis,
) -> Result<TaskSpec, Error> {
    let Some(reservation) = reservation else {
        return Ok(chain.definition.task.clone());
    };
    let active = waiting(&reservation.phase)?;
    active.check_time(at)?;
    if active.definition.stages[active.stage].signal != StageSignal::StartTask {
        return Err(Error::UnexpectedSignal);
    }
    Ok(active.task.clone())
}

fn waiting(phase: &ReservationPhase) -> Result<&ActiveReservation, Error> {
    match phase {
        ReservationPhase::Ready => Err(Error::NoReservation),
        ReservationPhase::Waiting(active) => Ok(active),
        ReservationPhase::AwaitingJudgment(_) => Err(Error::PendingJudgment),
    }
}

fn deadline_events(
    state: &State,
    command: &DeadlineCommand,
    context: &Context,
) -> Result<Vec<Event>, Error> {
    let reservation = state.reservation(&command.reservation)?;
    let active = match &reservation.phase {
        ReservationPhase::Waiting(active) | ReservationPhase::AwaitingJudgment(active) => active,
        ReservationPhase::Ready => return Ok(Vec::new()),
    };
    if active.generation != command.generation
        || active.stage != command.stage
        || active.deadline.is_none()
        || adjudication::has_expiry(
            state,
            &command.reservation,
            command.generation,
            command.stage,
        )
    {
        return Ok(Vec::new());
    }
    Ok(vec![Event::ReservationExpired {
        metadata: metadata(
            &command.reservation,
            active.configuration_version,
            &command.request_uuid,
            SignalSource::Monitor,
            None,
            context,
        ),
        generation: command.generation,
        stage: command.stage,
    }])
}

fn validate_evidence(source: &SignalSource, evidence: &Evidence) -> Result<(), Error> {
    if let Evidence::FactRange { first, last } | Evidence::AvailabilityRange { first, last } =
        evidence
        && (first.get() == 0 || first > last || matches!(source, SignalSource::External(_)))
    {
        return Err(Error::InvalidSignal);
    }
    Ok(())
}

pub(super) fn version(metadata: &EventMetadata, expected: u64) -> Result<(), Error> {
    if metadata.configuration_version != expected {
        return Err(Error::InvalidEvent);
    }
    Ok(())
}

pub(super) fn user(metadata: &EventMetadata) -> Result<(), Error> {
    if metadata.source != SignalSource::User || metadata.signal_at.is_some() {
        return Err(Error::InvalidEvent);
    }
    Ok(())
}

/// 应用一条已记录事件，成功时返回新状态。
///
/// # Errors
/// 事件版本、对象、时钟或阶段不匹配时返回错误；原状态保持不变。
pub fn apply(state: &State, event: &Event) -> Result<State, Error> {
    let metadata = event.metadata();
    metadata.context.validate()?;
    if metadata.configuration_version == 0
        || metadata
            .signal_at
            .is_some_and(|at| at > metadata.context.at)
    {
        return Err(Error::InvalidEvent);
    }
    let mut updated = state.clone();
    let id = &metadata.object;
    let at = metadata.context.at;
    match event {
        Event::ChainCreated { definition, .. } => {
            user(metadata)?;
            version(metadata, 1)?;
            state.vacant(id)?;
            definition.validate()?;
            if &definition.id != id {
                return Err(Error::InvalidEvent);
            }
            updated.chains.insert(
                id.clone(),
                ChainState {
                    definition: definition.clone(),
                    configuration_version: 1,
                    status: DefinitionStatus::Active,
                    nodes: 0,
                    generation: 0,
                    phase: ChainPhase::Ready,
                },
            );
        }
        Event::ChainUpdated { definition, .. } => {
            user(metadata)?;
            state.definition_ready(id)?;
            version(metadata, next(state.chain(id)?.configuration_version)?)?;
            definition.validate()?;
            if &definition.id != id {
                return Err(Error::InvalidEvent);
            }
            let chain = updated.chains.get_mut(id).ok_or(Error::UnknownObject)?;
            chain.definition = definition.clone();
            chain.configuration_version = metadata.configuration_version;
        }
        Event::ChainArchived { .. } => {
            user(metadata)?;
            state.definition_ready(id)?;
            version(metadata, next(state.chain(id)?.configuration_version)?)?;
            let chain = updated.chains.get_mut(id).ok_or(Error::UnknownObject)?;
            chain.status = DefinitionStatus::Archived;
            chain.configuration_version = metadata.configuration_version;
        }
        Event::ReservationCreated { definition, .. } => {
            user(metadata)?;
            version(metadata, 1)?;
            state.vacant(id)?;
            definition.validate()?;
            state.chain(&definition.target_chain)?;
            if &definition.id != id {
                return Err(Error::InvalidEvent);
            }
            updated.reservations.insert(
                id.clone(),
                ReservationState {
                    definition: definition.clone(),
                    configuration_version: 1,
                    status: DefinitionStatus::Active,
                    nodes: 0,
                    generation: 0,
                    last_generation: 0,
                    phase: ReservationPhase::Ready,
                },
            );
        }
        Event::ReservationUpdated { definition, .. } => {
            user(metadata)?;
            let reservation = state.reservation(id)?;
            if !matches!(reservation.phase, ReservationPhase::Ready) {
                return Err(Error::Busy);
            }
            version(metadata, next(reservation.configuration_version)?)?;
            definition.validate()?;
            state.chain(&definition.target_chain)?;
            if &definition.id != id {
                return Err(Error::InvalidEvent);
            }
            let reservation = updated
                .reservations
                .get_mut(id)
                .ok_or(Error::UnknownObject)?;
            reservation.definition = definition.clone();
            reservation.configuration_version = metadata.configuration_version;
        }
        Event::ReservationArchived { .. } => {
            user(metadata)?;
            let reservation = state.reservation(id)?;
            if !matches!(reservation.phase, ReservationPhase::Ready) {
                return Err(Error::Busy);
            }
            version(metadata, next(reservation.configuration_version)?)?;
            let reservation = updated
                .reservations
                .get_mut(id)
                .ok_or(Error::UnknownObject)?;
            reservation.status = DefinitionStatus::Archived;
            reservation.configuration_version = metadata.configuration_version;
        }
        Event::SessionStarted { session, .. } => {
            let chain = state.chain_ready(id)?;
            version(metadata, chain.configuration_version)?;
            let reservation = state.reservation_for(id);
            let task = start_task(chain, reservation, at)?;
            let deadline = match &task {
                TaskSpec::Fixed { duration } => {
                    Some(at.checked_add(*duration).ok_or(Error::Overflow)?)
                }
                TaskSpec::Open => None,
            };
            if session.started_at != at
                || session.request_uuid != metadata.request_uuid
                || session.configuration_version != metadata.configuration_version
                || session.task != task
                || session.deadline != deadline
                || session
                    .unit_type
                    .as_ref()
                    .is_some_and(|label| label.trim().is_empty())
                || (session.unit_type.is_none() && chain.definition.default_unit_type.is_some())
                || session.reservation.as_ref() != reservation.map(|state| &state.definition.id)
            {
                return Err(Error::InvalidEvent);
            }
            updated
                .chains
                .get_mut(id)
                .ok_or(Error::UnknownObject)?
                .phase = ChainPhase::Running(session.clone());
        }
        Event::SessionCompleted { node, .. } => {
            if !matches!(metadata.source, SignalSource::User | SignalSource::Tray)
                || metadata.signal_at.is_some()
            {
                return Err(Error::InvalidEvent);
            }
            let chain = state.chain(id)?;
            version(metadata, chain.configuration_version)?;
            let ChainPhase::Running(session) = &chain.phase else {
                return Err(Error::NoSession);
            };
            if at < session.started_at {
                return Err(Error::TimeOrder);
            }
            if session.deadline.is_some_and(|deadline| at < deadline) {
                return Err(Error::TaskNotComplete);
            }
            if *node != next(chain.nodes)? {
                return Err(Error::InvalidEvent);
            }
            let chain = updated.chains.get_mut(id).ok_or(Error::UnknownObject)?;
            chain.nodes = *node;
            chain.phase = ChainPhase::Ready;
            hierarchy::record_completion(&mut updated, id, *node, session.unit_type.clone())?;
        }
        Event::SessionAbandoned { .. } => {
            if !matches!(metadata.source, SignalSource::User | SignalSource::Tray)
                || metadata.signal_at.is_some()
            {
                return Err(Error::InvalidEvent);
            }
            let chain = state.chain(id)?;
            version(metadata, chain.configuration_version)?;
            let session = match &chain.phase {
                ChainPhase::Running(session) | ChainPhase::AwaitingJudgment(session) => session,
                ChainPhase::Ready => return Err(Error::NoSession),
            };
            if at < session.started_at {
                return Err(Error::TimeOrder);
            }
            updated
                .chains
                .get_mut(id)
                .ok_or(Error::UnknownObject)?
                .phase = ChainPhase::AwaitingJudgment(session.clone());
            adjudication::report(
                &mut updated,
                metadata,
                Evidence::None,
                SuspicionReason::Abandoned,
            )?;
        }
        Event::ReservationMade {
            reservation: active,
            ..
        } => {
            let reservation = state.reservation(id)?;
            version(metadata, reservation.configuration_version)?;
            let chain = state.chain_ready(&reservation.definition.target_chain)?;
            if state
                .reservation_for(&reservation.definition.target_chain)
                .is_some()
            {
                return Err(Error::Busy);
            }
            let expected =
                ActiveReservation::begin(reservation, &chain.definition.task, active.count, at)?;
            if *active != expected {
                return Err(Error::InvalidEvent);
            }
            let reservation = updated
                .reservations
                .get_mut(id)
                .ok_or(Error::UnknownObject)?;
            reservation.last_generation = active.generation;
            reservation.phase = ReservationPhase::Waiting(active.clone());
            hierarchy::record_reservation(&mut updated, &active.definition.target_chain)?;
        }
        Event::ReservationAdvanced {
            reservation: advanced,
            ..
        } => {
            let reservation = state.reservation(id)?;
            let active = waiting(&reservation.phase)?;
            version(metadata, active.configuration_version)?;
            if *advanced != active.advance(at)? {
                return Err(Error::InvalidEvent);
            }
            updated
                .reservations
                .get_mut(id)
                .ok_or(Error::UnknownObject)?
                .phase = ReservationPhase::Waiting(advanced.clone());
        }
        Event::ReservationFulfilled { node, .. } => {
            let reservation = state.reservation(id)?;
            let active = waiting(&reservation.phase)?;
            version(metadata, active.configuration_version)?;
            active.check_time(at)?;
            let chain = state.chain(&reservation.definition.target_chain)?;
            let ChainPhase::Running(session) = &chain.phase else {
                return Err(Error::InvalidEvent);
            };
            if active.definition.stages[active.stage].signal != StageSignal::StartTask
                || session.reservation.as_ref() != Some(id)
                || session.request_uuid != metadata.request_uuid
                || session.started_at != at
                || *node != next(reservation.nodes)?
            {
                return Err(Error::InvalidEvent);
            }
            let reservation = updated
                .reservations
                .get_mut(id)
                .ok_or(Error::UnknownObject)?;
            reservation.nodes = *node;
            reservation.phase = ReservationPhase::Ready;
        }
        Event::ReservationExpired {
            generation, stage, ..
        } => {
            if metadata.source != SignalSource::Monitor || metadata.signal_at.is_some() {
                return Err(Error::InvalidEvent);
            }
            let reservation = state.reservation(id)?;
            let active = match &reservation.phase {
                ReservationPhase::Waiting(active) | ReservationPhase::AwaitingJudgment(active) => {
                    active
                }
                ReservationPhase::Ready => return Err(Error::NoReservation),
            };
            version(metadata, active.configuration_version)?;
            if active.generation != *generation || active.stage != *stage {
                return Err(Error::InvalidEvent);
            }
            let deadline = active.deadline.ok_or(Error::UnexpectedSignal)?;
            if at < deadline {
                return Err(Error::NotDue);
            }
            if adjudication::has_expiry(state, id, *generation, *stage) {
                return Err(Error::InvalidEvent);
            }
            updated
                .reservations
                .get_mut(id)
                .ok_or(Error::UnknownObject)?
                .phase = ReservationPhase::AwaitingJudgment(active.clone());
            adjudication::report(
                &mut updated,
                metadata,
                Evidence::None,
                SuspicionReason::ReservationExpired {
                    attempt: *generation,
                    stage: *stage,
                },
            )?;
        }
        Event::ViolationSuspected { evidence, .. } => {
            validate_evidence(&metadata.source, evidence)?;
            if let Some(chain) = state.chains.get(id) {
                require_active(chain.status)?;
                version(metadata, chain.configuration_version)?;
                let session = match &chain.phase {
                    ChainPhase::Running(session) | ChainPhase::AwaitingJudgment(session) => session,
                    ChainPhase::Ready => return Err(Error::NoSession),
                };
                if at < session.started_at
                    || (metadata.source == SignalSource::Monitor
                        && chain.definition.observability == super::Observability::OffComputer)
                {
                    return Err(Error::InvalidSignal);
                }
                updated
                    .chains
                    .get_mut(id)
                    .ok_or(Error::UnknownObject)?
                    .phase = ChainPhase::AwaitingJudgment(session.clone());
            } else {
                let reservation = state.reservation(id)?;
                let active = match &reservation.phase {
                    ReservationPhase::Waiting(active)
                    | ReservationPhase::AwaitingJudgment(active) => active,
                    ReservationPhase::Ready => return Err(Error::NoReservation),
                };
                version(metadata, active.configuration_version)?;
                if at < active.stage_started_at {
                    return Err(Error::TimeOrder);
                }
                updated
                    .reservations
                    .get_mut(id)
                    .ok_or(Error::UnknownObject)?
                    .phase = ReservationPhase::AwaitingJudgment(active.clone());
            }
            adjudication::report(
                &mut updated,
                metadata,
                evidence.clone(),
                SuspicionReason::Reported,
            )?;
        }
        Event::JudgedFail { .. } | Event::JudgedAllow { .. } | Event::ChainReset { .. } => {
            let mut judged = adjudication::apply(state, event)?;
            if matches!(event, Event::ChainReset { .. }) {
                judged.unit_history.remove(id);
            }
            return Ok(judged);
        }
    }
    Ok(updated)
}

impl State {
    /// Restores retained configuration after historical events were removed, preserving known facts.
    pub fn restore_chain_definition(
        &mut self,
        definition: ChainDefinition,
        revision: u64,
        generation: u64,
        status: DefinitionStatus,
    ) -> Result<(), Error> {
        definition.validate()?;
        if revision == 0 {
            return Err(Error::InvalidDefinition);
        }
        let chain = self
            .chains
            .get_mut(&definition.id)
            .ok_or(Error::UnknownObject)?;
        if chain.generation < generation {
            self.unit_history.remove(&definition.id);
            chain.generation = generation;
            chain.nodes = 0;
            chain.phase = ChainPhase::Ready;
        }
        chain.definition = definition;
        chain.configuration_version = revision;
        chain.status = status;
        Ok(())
    }
    /// Restores retained reservation configuration without reconstructing nodes or active attempts.
    pub fn restore_reservation_definition(
        &mut self,
        definition: ReservationDefinition,
        revision: u64,
        generation: u64,
        status: DefinitionStatus,
    ) -> Result<(), Error> {
        definition.validate()?;
        if revision == 0 || !self.chains.contains_key(&definition.target_chain) {
            return Err(Error::InvalidDefinition);
        }
        if self.chains.contains_key(&definition.id) {
            return Err(Error::ObjectExists);
        }
        let reservation = self
            .reservations
            .entry(definition.id.clone())
            .or_insert_with(|| ReservationState {
                definition: definition.clone(),
                configuration_version: revision,
                status,
                nodes: 0,
                generation,
                last_generation: 0,
                phase: ReservationPhase::Ready,
            });
        if reservation.generation < generation {
            reservation.generation = generation;
            reservation.nodes = 0;
            reservation.phase = super::reservation::ReservationPhase::Ready;
        }
        reservation.definition = definition;
        reservation.configuration_version = revision;
        reservation.status = status;
        Ok(())
    }
}
