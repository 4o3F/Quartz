//! RSIP 国策库、点亮树、证据建议与用户结算。

mod definition;
mod group;
mod protection;
mod settlement;
mod tree;

pub use definition::{EvaluationMode, PolicyCheckRef, PolicyDefinition, PolicyKind};
pub use group::PolicyGroup;
pub use protection::FrozenRange;
pub use settlement::{
    DailyStatus, SettlementDecision, SettlementRecord, SettlementResult, Suggestion, UnmetAction,
};
pub use tree::{ExtinguishPreview, Placement, PolicyState, PolicyStatus, State, TreeEntry};

use crate::selfreg::signal::{Evidence, ObjectId, RequestId, Signal, SignalSource, UtcMillis};
use serde::{Deserialize, Serialize};
use snafu::Snafu;
use std::borrow::Borrow;

/// 配置、时钟、版本或协议状态不允许本次操作。
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
pub enum Error {
    #[snafu(display("unsupported configuration version {version}"))]
    UnsupportedVersion { version: u32 },
    #[snafu(display("strength level description must contain 1 to 200 characters"))]
    InvalidStrengthDescription,
    #[snafu(display("policy is not strengthenable"))]
    NotStrengthenable,
    #[snafu(display("most recent settlement must be satisfied"))]
    StrengthRequiresSatisfied,
    #[snafu(display("policy was already strengthened on this logical date"))]
    DailyStrengthLimit,
    #[snafu(display("policy is frozen on this logical date"))]
    Frozen,
    #[snafu(display("policy is not frozen"))]
    NotFrozen,
    #[snafu(display("freeze must start today and end on or after today"))]
    InvalidFreezeRange,
    #[snafu(display("freeze reason is required"))]
    InvalidFreezeReason,
    #[snafu(display("invalid policy definition"))]
    InvalidDefinition,
    #[snafu(display("group requires at least two distinct available library policies"))]
    InvalidGroupMembers,
    #[snafu(display("group tolerance must be less than its member count"))]
    InvalidGroupTolerance,
    #[snafu(display("policy is not a failed member of this lit group"))]
    NotFailedMember,
    #[snafu(display("failed group member must be re-lit before settlement"))]
    GroupMemberFailed,
    #[snafu(display("group members must be settled before the group"))]
    GroupSettlementPending,
    #[snafu(display("invalid policy check reference"))]
    InvalidPolicyCheck,
    #[snafu(display("invalid logical day"))]
    InvalidLogicalDay,
    #[snafu(display("event clock is outside its logical day"))]
    InvalidContext,
    #[snafu(display("policy already exists"))]
    PolicyExists,
    #[snafu(display("policy does not exist"))]
    UnknownPolicy,
    #[snafu(display("policy is archived"))]
    Archived,
    #[snafu(display("policy is already lit"))]
    AlreadyLit,
    #[snafu(display("policy is not lit"))]
    NotLit,
    #[snafu(display("parent must be another lit policy"))]
    InvalidParent,
    #[snafu(display("a policy has already been lit on this logical day"))]
    DailyLightLimit,
    #[snafu(display("base version {actual} does not match state version {expected}"))]
    StaleVersion { expected: u64, actual: u64 },
    #[snafu(display("request has already been applied"))]
    DuplicateRequest,
    #[snafu(display("extinguish preview is stale"))]
    StalePreview,
    #[snafu(display("invalid extinguish preview"))]
    InvalidPreview,
    #[snafu(display("policy was not lit on this logical day"))]
    NotLitOnDay,
    #[snafu(display("logical day is in the future"))]
    FutureDay,
    #[snafu(display("logical day boundaries do not match the recorded day"))]
    DayMismatch,
    #[snafu(display("daily result has already been confirmed"))]
    AlreadySettled,
    #[snafu(display("daily result is already pending"))]
    AlreadyPending,
    #[snafu(display("invalid settlement result"))]
    InvalidSettlement,
    #[snafu(display("signal is not policy evidence"))]
    UnsupportedSignal,
    #[snafu(display("invalid signal evidence or object"))]
    InvalidSignal,
    #[snafu(display("signal belongs to an earlier policy activation"))]
    StaleSignal,
    #[snafu(display("policy activation does not match the event"))]
    StaleActivation,
    #[snafu(display("event does not match the current state"))]
    InvalidEvent,
    #[snafu(display("event clock precedes the policy operation"))]
    TimeOrder,
    #[snafu(display("protocol arithmetic overflow"))]
    Overflow,
}

/// 外壳提供的逻辑日和 UTC 半开区间。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogicalDay {
    pub date: String,
    pub start: UtcMillis,
    pub end: UtcMillis,
}

impl LogicalDay {
    pub(super) fn validate(&self) -> Result<(), Error> {
        let date = self
            .date
            .parse::<jiff::civil::Date>()
            .map_err(|_| Error::InvalidLogicalDay)?;
        if date.to_string() != self.date || self.start >= self.end {
            return Err(Error::InvalidLogicalDay);
        }
        Ok(())
    }
}

/// 事件处理时钟与逻辑日，回放时直接使用记录值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub at: UtcMillis,
    pub logical_day: LogicalDay,
}

impl Context {
    fn validate(&self) -> Result<(), Error> {
        self.logical_day.validate()?;
        if self.at < self.logical_day.start || self.at >= self.logical_day.end {
            return Err(Error::InvalidContext);
        }
        Ok(())
    }
}

/// 用户操作包含定义、点亮、熄灭与结算确认。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserAction {
    Create(PolicyDefinition),
    GroupCreate {
        definition: PolicyDefinition,
        members: Vec<ObjectId>,
        tolerance: u64,
        parent: Option<ObjectId>,
    },
    GroupRelightMember {
        group: ObjectId,
        member: ObjectId,
    },
    Update(PolicyDefinition),
    Archive(ObjectId),
    Light {
        policy: ObjectId,
        parent: Option<ObjectId>,
    },
    Extinguish(ExtinguishPreview),
    Strengthen(ObjectId),
    Freeze {
        policy: ObjectId,
        from: String,
        until: String,
        reason: String,
    },
    Unfreeze(ObjectId),
    Settle {
        policy: ObjectId,
        day: LogicalDay,
        decision: SettlementDecision,
    },
}

/// 用户命令独立于信号类型，不提供从信号的转换或反序列化。
///
/// ```compile_fail
/// use quartz_domain::selfreg::{rsip::UserCommand, signal::Signal};
/// fn extinguish_from_signal(signal: Signal) -> UserCommand {
///     signal.into()
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserCommand {
    pub request_uuid: RequestId,
    pub base_version: u64,
    pub action: UserAction,
}

/// 外部证据通过信号进入，用户确认通过独立命令进入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    User(UserCommand),
    Signal(Signal),
    Evidence {
        signal: Signal,
        day: Option<LogicalDay>,
        anchor: Option<String>,
    },
}

impl From<Signal> for Command {
    fn from(signal: Signal) -> Self {
        Self::Signal(signal)
    }
}

/// 事件保存定义修订、点亮代次与提交后的状态版本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventMetadata {
    pub object: ObjectId,
    pub context: Context,
    pub request_uuid: RequestId,
    pub source: SignalSource,
    pub signal_at: Option<UtcMillis>,
    pub configuration_version: u64,
    pub generation: u64,
    pub state_version: u64,
}

/// 一条事件包含一次命令的完整效果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    PolicyGroupCreated {
        metadata: EventMetadata,
        definition: PolicyDefinition,
        members: Vec<ObjectId>,
        tolerance: u64,
        parent: Option<ObjectId>,
    },
    PolicyGroupMemberFailed {
        metadata: EventMetadata,
        day: LogicalDay,
        group: ObjectId,
    },
    PolicyGroupMemberRelit {
        metadata: EventMetadata,
        member: ObjectId,
    },
    PolicyStrengthened {
        metadata: EventMetadata,
    },
    PolicyFrozen {
        metadata: EventMetadata,
        from: String,
        until: String,
        reason: String,
    },
    PolicyUnfrozen {
        metadata: EventMetadata,
    },
    PolicyStrengthReset {
        metadata: EventMetadata,
        day: LogicalDay,
    },
    PolicyCreated {
        metadata: EventMetadata,
        definition: PolicyDefinition,
    },
    PolicyUpdated {
        metadata: EventMetadata,
        definition: PolicyDefinition,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<PolicyStatus>,
    },
    PolicyLit {
        metadata: EventMetadata,
        parent: Option<ObjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        explanation: Option<String>,
    },
    PoliciesExtinguished {
        metadata: EventMetadata,
        policies: Vec<ObjectId>,
    },
    EvidenceRecorded {
        metadata: EventMetadata,
        result: SettlementResult,
        evidence: Evidence,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        day: Option<LogicalDay>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<String>,
    },
    SettlementDeferred {
        metadata: EventMetadata,
        day: LogicalDay,
    },
    PolicySettled {
        metadata: EventMetadata,
        day: LogicalDay,
        result: SettlementResult,
        extinguished: Vec<ObjectId>,
    },
}

impl Event {
    /// 返回所有事件共有的元数据。
    #[must_use]
    pub fn metadata(&self) -> &EventMetadata {
        match self {
            Self::PolicyGroupCreated { metadata, .. }
            | Self::PolicyGroupMemberFailed { metadata, .. }
            | Self::PolicyGroupMemberRelit { metadata, .. }
            | Self::PolicyStrengthened { metadata, .. }
            | Self::PolicyFrozen { metadata, .. }
            | Self::PolicyUnfrozen { metadata, .. }
            | Self::PolicyStrengthReset { metadata, .. }
            | Self::PolicyCreated { metadata, .. }
            | Self::PolicyUpdated { metadata, .. }
            | Self::PolicyLit { metadata, .. }
            | Self::PoliciesExtinguished { metadata, .. }
            | Self::EvidenceRecorded { metadata, .. }
            | Self::SettlementDeferred { metadata, .. }
            | Self::PolicySettled { metadata, .. } => metadata,
        }
    }
}

pub(super) fn next(value: u64) -> Result<u64, Error> {
    value.checked_add(1).ok_or(Error::Overflow)
}

pub(super) fn metadata(
    state: &State,
    object: &ObjectId,
    command: &UserCommand,
    context: &Context,
) -> Result<EventMetadata, Error> {
    let policy = state.policy(object)?;
    Ok(EventMetadata {
        object: object.clone(),
        context: context.clone(),
        request_uuid: command.request_uuid.clone(),
        source: SignalSource::User,
        signal_at: None,
        configuration_version: policy.configuration_version,
        generation: policy.generation,
        state_version: next(state.version())?,
    })
}

/// 校验命令，返回原子提交的完整事件组。
///
/// # Errors
/// 重复请求、过期版本、非法树操作或无效结算返回错误。
pub fn decide(state: &State, command: &Command, context: &Context) -> Result<Vec<Event>, Error> {
    context.validate()?;
    let request = match command {
        Command::User(command) => &command.request_uuid,
        Command::Signal(signal) | Command::Evidence { signal, .. } => &signal.request_uuid,
    };
    if state.requests.contains(request) {
        return Err(Error::DuplicateRequest);
    }
    let event = match command {
        Command::User(command) => {
            if command.base_version != state.version() {
                return Err(Error::StaleVersion {
                    expected: state.version(),
                    actual: command.base_version,
                });
            }
            match &command.action {
                UserAction::Strengthen(_) | UserAction::Freeze { .. } | UserAction::Unfreeze(_) => {
                    protection::decide(state, command, context)?
                }
                UserAction::GroupCreate { .. } | UserAction::GroupRelightMember { .. } => {
                    group::decide(state, command, context)?
                }
                UserAction::Settle { .. } => settlement::decide(state, command, context)?,
                _ => tree::decide(state, command, context)?,
            }
        }
        Command::Signal(signal) => settlement::signal_event(state, signal, context)?,
        Command::Evidence {
            signal,
            day,
            anchor,
        } => {
            let mut event = settlement::signal_event(state, signal, context)?;
            if let Event::EvidenceRecorded {
                day: saved_day,
                anchor: saved_anchor,
                ..
            } = &mut event
            {
                *saved_day = day.clone();
                *saved_anchor = anchor.clone();
            }
            event
        }
    };
    apply(state, &event)?;
    Ok(vec![event])
}

/// 应用已记录事件，成功时返回新状态。
///
/// # Errors
/// 事件来源、版本、树结构或结算条件不匹配时返回错误。
pub fn apply(state: &State, event: &Event) -> Result<State, Error> {
    let metadata = event.metadata();
    metadata.context.validate()?;
    if state.requests.contains(&metadata.request_uuid) {
        return Err(Error::DuplicateRequest);
    }
    let expected = next(state.version())?;
    if metadata.state_version != expected {
        return Err(Error::StaleVersion {
            expected,
            actual: metadata.state_version,
        });
    }
    if metadata.configuration_version == 0 {
        return Err(Error::InvalidEvent);
    }
    if !matches!(event, Event::EvidenceRecorded { .. })
        && (metadata.source != SignalSource::User || metadata.signal_at.is_some())
    {
        return Err(Error::InvalidEvent);
    }
    let mut updated = state.clone();
    match event {
        Event::PolicyGroupCreated { .. }
        | Event::PolicyGroupMemberFailed { .. }
        | Event::PolicyGroupMemberRelit { .. } => group::apply(&mut updated, event)?,
        Event::PolicyStrengthened { .. }
        | Event::PolicyFrozen { .. }
        | Event::PolicyUnfrozen { .. } => protection::apply(&mut updated, event)?,
        Event::PolicyCreated { .. }
        | Event::PolicyUpdated { .. }
        | Event::PolicyLit { .. }
        | Event::PoliciesExtinguished { .. } => tree::apply(&mut updated, event)?,
        _ => settlement::apply(&mut updated, event)?,
    }
    updated.revision = expected;
    updated.requests.insert(metadata.request_uuid.clone());
    Ok(updated)
}

/// 按输入顺序从空状态回放拥有的事件或事件引用。
///
/// # Errors
/// 返回首条非法事件的应用错误。
pub fn replay<I>(events: I) -> Result<State, Error>
where
    I: IntoIterator,
    I::Item: Borrow<Event>,
{
    events
        .into_iter()
        .try_fold(State::default(), |state, event| {
            apply(&state, event.borrow())
        })
}

#[cfg(test)]
mod tests;
