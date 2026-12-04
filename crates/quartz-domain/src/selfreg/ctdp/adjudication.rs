//! 待裁决队列、用户裁决与代次隔离。

use super::{
    ChainPhase, Error, Event, PrecedentChoice, PrecedentId, PrecedentRecord, ReservationPhase,
    State, UserAction, UserCommand,
    state::{metadata, next, user, version},
};
use crate::selfreg::common::{Context, EventMetadata};
use crate::selfreg::ctdp::{EventError, JudgmentError, OperationError};
use crate::selfreg::signal::{Evidence, ObjectId, RequestId, SignalSource, UtcMillis};
use serde::{Deserialize, Serialize};
use std::fmt;

/// 疑似事件的稳定标识，使用产生该事件的请求 UUID。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SuspectId(RequestId);

impl SuspectId {
    /// 包装已经验证的请求 UUID。
    #[must_use]
    pub fn new(id: RequestId) -> Self {
        Self(id)
    }

    /// 返回规范 UUID 文本。
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for SuspectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 裁决必须同时绑定链、代次和疑似事件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgmentTarget {
    pub object: ObjectId,
    pub generation: u64,
    pub suspect: SuspectId,
}

/// 产生疑似事件的原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SuspicionReason {
    Reported,
    Abandoned,
    ReservationExpired { attempt: u64, stage: usize },
}

/// 保留原始来源、证据与时钟的待裁决项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingViolation {
    pub id: SuspectId,
    pub generation: u64,
    pub metadata: EventMetadata,
    pub evidence: Evidence,
    pub reason: SuspicionReason,
}

impl PendingViolation {
    /// 返回用户裁决所需的完整目标。
    #[must_use]
    pub fn target(&self) -> JudgmentTarget {
        JudgmentTarget {
            object: self.metadata.object.clone(),
            generation: self.generation,
            suspect: self.id.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CaseStatus {
    Pending,
    Allowed(PrecedentId),
    ResetPending(EventMetadata),
    Failed,
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Case {
    violation: PendingViolation,
    status: CaseStatus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Adjudications {
    cases: Vec<Case>,
    precedents: Vec<PrecedentRecord>,
}

impl State {
    /// 返回主链或预约链当前的节点数。
    ///
    /// # Errors
    /// 对象不存在时返回错误。
    pub fn nodes(&self, object: &ObjectId) -> Result<u64, Error> {
        self.chains
            .get(object)
            .map(|chain| chain.nodes)
            .or_else(|| self.reservations.get(object).map(|chain| chain.nodes))
            .ok_or(Error::Operation {
                source: OperationError::UnknownObject,
            })
    }

    /// 返回主链或预约链当前代次。
    ///
    /// # Errors
    /// 对象不存在时返回错误。
    pub fn generation(&self, object: &ObjectId) -> Result<u64, Error> {
        self.chains
            .get(object)
            .map(|chain| chain.generation)
            .or_else(|| self.reservations.get(object).map(|chain| chain.generation))
            .ok_or(Error::Operation {
                source: OperationError::UnknownObject,
            })
    }

    /// 按报告顺序返回本代次的待裁决列表。
    ///
    /// # Errors
    /// 对象不存在时返回错误。
    pub fn pending(&self, object: &ObjectId) -> Result<Vec<&PendingViolation>, Error> {
        let generation = self.generation(object)?;
        Ok(self
            .adjudications
            .get(object)
            .into_iter()
            .flat_map(|state| &state.cases)
            .filter(|case| {
                case.violation.generation == generation && case.status == CaseStatus::Pending
            })
            .map(|case| &case.violation)
            .collect())
    }

    /// 按创建顺序返回本代次的判例及复用次数。
    ///
    /// # Errors
    /// 对象不存在时返回错误。
    pub fn precedents(&self, object: &ObjectId) -> Result<Vec<&PrecedentRecord>, Error> {
        let generation = self.generation(object)?;
        Ok(self
            .adjudications
            .get(object)
            .into_iter()
            .flat_map(|state| &state.precedents)
            .filter(|record| record.generation == generation)
            .collect())
    }

    fn configuration_version(&self, object: &ObjectId) -> Result<u64, Error> {
        if self.chains.contains_key(object) {
            Ok(self.chain(object)?.configuration_version)
        } else {
            Ok(self.reservation(object)?.configuration_version)
        }
    }
}

pub(super) fn report(
    state: &mut State,
    metadata: &EventMetadata,
    evidence: Evidence,
    reason: SuspicionReason,
) -> Result<(), Error> {
    let generation = state.generation(&metadata.object)?;
    let id = SuspectId::new(metadata.request_uuid.clone());
    let records = state
        .adjudications
        .entry(metadata.object.clone())
        .or_default();
    if records.cases.iter().any(|case| case.violation.id == id) {
        return Err(Error::Judgment {
            source: JudgmentError::SuspectExists { id },
        });
    }
    records.cases.push(Case {
        violation: PendingViolation {
            id,
            generation,
            metadata: metadata.clone(),
            evidence,
            reason,
        },
        status: CaseStatus::Pending,
    });
    Ok(())
}

pub(super) fn has_expiry(state: &State, object: &ObjectId, attempt: u64, stage: usize) -> bool {
    state.adjudications.get(object).is_some_and(|records| {
        records.cases.iter().any(|case| {
            case.violation.reason == SuspicionReason::ReservationExpired { attempt, stage }
        })
    })
}

fn check_generation(state: &State, target: &JudgmentTarget) -> Result<(), Error> {
    let expected = state.generation(&target.object)?;
    if target.generation != expected {
        return Err(Error::Judgment {
            source: JudgmentError::StaleGeneration {
                expected,
                actual: target.generation,
            },
        });
    }
    Ok(())
}

fn case<'state>(state: &'state State, target: &JudgmentTarget) -> Result<&'state Case, Error> {
    check_generation(state, target)?;
    let case = state
        .adjudications
        .get(&target.object)
        .and_then(|records| {
            records
                .cases
                .iter()
                .find(|case| case.violation.id == target.suspect)
        })
        .ok_or_else(|| Error::Judgment {
            source: JudgmentError::UnknownSuspect {
                id: target.suspect.clone(),
            },
        })?;
    if case.violation.generation != target.generation {
        return Err(Error::Judgment {
            source: JudgmentError::StaleGeneration {
                expected: target.generation,
                actual: case.violation.generation,
            },
        });
    }
    Ok(case)
}

fn pending<'state>(
    state: &'state State,
    target: &JudgmentTarget,
    at: UtcMillis,
) -> Result<&'state Case, Error> {
    let case = case(state, target)?;
    if case.status != CaseStatus::Pending {
        return Err(Error::Judgment {
            source: JudgmentError::AlreadyJudged {
                id: target.suspect.clone(),
            },
        });
    }
    if at < case.violation.metadata.context.at {
        return Err(Error::Event {
            source: EventError::TimeOrder,
        });
    }
    Ok(case)
}

fn check_precedent(
    state: &State,
    target: &JudgmentTarget,
    choice: &PrecedentChoice,
) -> Result<(), Error> {
    match choice {
        PrecedentChoice::New(precedent) => {
            precedent.validate()?;
            for record in state.precedents(&target.object)? {
                if record.precedent.text.trim() == precedent.text.trim() {
                    return Err(Error::Judgment {
                        source: JudgmentError::PrecedentTextExists {
                            id: record.precedent.id.clone(),
                        },
                    });
                }
            }
            if state.adjudications.values().any(|records| {
                records
                    .precedents
                    .iter()
                    .any(|record| record.precedent.id == precedent.id)
            }) {
                return Err(Error::Judgment {
                    source: JudgmentError::PrecedentIdExists {
                        id: precedent.id.clone(),
                    },
                });
            }
        }
        PrecedentChoice::Existing(id) => {
            let record = state
                .precedents(&target.object)?
                .into_iter()
                .find(|record| &record.precedent.id == id)
                .ok_or_else(|| Error::Judgment {
                    source: JudgmentError::UnknownPrecedent { id: id.clone() },
                })?;
            next(record.reuse_count)?;
        }
    }
    Ok(())
}

pub(super) fn decide(
    state: &State,
    command: &UserCommand,
    context: &Context,
) -> Result<Vec<Event>, Error> {
    let target = match &command.action {
        UserAction::JudgeFail(target) | UserAction::JudgeAllow { target, .. } => target,
        _ => {
            return Err(Error::Event {
                source: EventError::InvalidEvent,
            });
        }
    };
    pending(state, target, context.at)?;
    let metadata = metadata(
        &target.object,
        state.configuration_version(&target.object)?,
        &command.request_uuid,
        SignalSource::User,
        None,
        context,
    );
    match &command.action {
        UserAction::JudgeFail(_) => Ok(vec![
            Event::JudgedFail {
                metadata: metadata.clone(),
                target: target.clone(),
            },
            Event::ChainReset {
                metadata,
                target: target.clone(),
                generation: next(target.generation)?,
            },
        ]),
        UserAction::JudgeAllow { precedent, .. } => {
            if let PrecedentChoice::New(precedent) = precedent {
                state.validate_precedent_text(&target.object, &precedent.text)?;
            }
            check_precedent(state, target, precedent)?;
            Ok(vec![Event::JudgedAllow {
                metadata,
                target: target.clone(),
                precedent: precedent.clone(),
            }])
        }
        _ => Err(Error::Event {
            source: EventError::InvalidEvent,
        }),
    }
}

fn case_mut<'state>(
    state: &'state mut State,
    target: &JudgmentTarget,
) -> Result<&'state mut Case, Error> {
    state
        .adjudications
        .get_mut(&target.object)
        .and_then(|records| {
            records
                .cases
                .iter_mut()
                .find(|case| case.violation.id == target.suspect)
        })
        .ok_or_else(|| Error::Judgment {
            source: JudgmentError::UnknownSuspect {
                id: target.suspect.clone(),
            },
        })
}

pub(super) fn apply_mut(state: &mut State, event: &Event) -> Result<(), Error> {
    let metadata = event.metadata();
    user(metadata)?;
    let target = match event {
        Event::JudgedFail { target, .. }
        | Event::JudgedAllow { target, .. }
        | Event::ChainReset { target, .. } => target,
        _ => {
            return Err(Error::Event {
                source: EventError::InvalidEvent,
            });
        }
    };
    if metadata.object != target.object {
        return Err(Error::Event {
            source: EventError::InvalidEvent,
        });
    }
    version(metadata, state.configuration_version(&target.object)?)?;
    match event {
        Event::JudgedFail { .. } => {
            pending(state, target, metadata.context.at)?;
            next(target.generation)?;
            case_mut(state, target)?.status = CaseStatus::ResetPending(metadata.clone());
        }
        Event::ChainReset { generation, .. } => {
            let case = case(state, target)?;
            if case.status != CaseStatus::ResetPending(metadata.clone())
                || *generation != next(target.generation)?
            {
                return Err(Error::Event {
                    source: EventError::InvalidEvent,
                });
            }
            let records = state
                .adjudications
                .get_mut(&target.object)
                .ok_or(Error::Event {
                    source: EventError::InvalidEvent,
                })?;
            for case in &mut records.cases {
                if case.violation.id == target.suspect {
                    case.status = CaseStatus::Failed;
                } else if case.violation.generation == target.generation
                    && case.status == CaseStatus::Pending
                {
                    case.status = CaseStatus::Superseded;
                }
            }
            if let Some(chain) = state.chains.get_mut(&target.object) {
                chain.nodes = 0;
                chain.generation = *generation;
                chain.phase = ChainPhase::Ready;
            } else {
                let chain = state
                    .reservations
                    .get_mut(&target.object)
                    .ok_or(Error::Operation {
                        source: OperationError::UnknownObject,
                    })?;
                chain.nodes = 0;
                chain.generation = *generation;
                chain.phase = ReservationPhase::Ready;
            }
        }
        Event::JudgedAllow { precedent, .. } => {
            let case = pending(state, target, metadata.context.at)?;
            let expired = matches!(
                case.violation.reason,
                SuspicionReason::ReservationExpired { .. }
            );
            check_precedent(state, target, precedent)?;
            let records = state
                .adjudications
                .get_mut(&target.object)
                .ok_or(Error::Event {
                    source: EventError::InvalidEvent,
                })?;
            let id = match precedent {
                PrecedentChoice::New(precedent) => {
                    records.precedents.push(PrecedentRecord {
                        precedent: precedent.clone(),
                        generation: target.generation,
                        reuse_count: 0,
                    });
                    precedent.id.clone()
                }
                PrecedentChoice::Existing(id) => {
                    let record = records
                        .precedents
                        .iter_mut()
                        .find(|record| {
                            record.generation == target.generation && &record.precedent.id == id
                        })
                        .ok_or_else(|| Error::Judgment {
                            source: JudgmentError::UnknownPrecedent { id: id.clone() },
                        })?;
                    record.reuse_count = next(record.reuse_count)?;
                    id.clone()
                }
            };
            case_mut(state, target)?.status = CaseStatus::Allowed(id);
            let has_pending = state
                .adjudications
                .get(&target.object)
                .expect("judged object retains adjudications")
                .cases
                .iter()
                .any(|case| {
                    case.violation.generation == target.generation
                        && matches!(
                            case.status,
                            CaseStatus::Pending | CaseStatus::ResetPending(_)
                        )
                });
            if let Some(chain) = state.chains.get_mut(&target.object) {
                let ChainPhase::AwaitingJudgment(session) = &chain.phase else {
                    return Err(Error::Event {
                        source: EventError::InvalidEvent,
                    });
                };
                if !has_pending {
                    chain.phase = ChainPhase::Running(session.clone());
                }
            } else {
                let chain = state
                    .reservations
                    .get_mut(&target.object)
                    .ok_or(Error::Operation {
                        source: OperationError::UnknownObject,
                    })?;
                let ReservationPhase::AwaitingJudgment(active) = &chain.phase else {
                    return Err(Error::Event {
                        source: EventError::InvalidEvent,
                    });
                };
                let mut active = active.clone();
                if expired {
                    active.deadline = None;
                }
                chain.phase = if has_pending {
                    ReservationPhase::AwaitingJudgment(active)
                } else {
                    ReservationPhase::Waiting(active)
                };
            }
        }
        _ => {
            return Err(Error::Event {
                source: EventError::InvalidEvent,
            });
        }
    }
    Ok(())
}
