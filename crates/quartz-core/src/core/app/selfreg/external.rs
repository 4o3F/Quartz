use super::{Error, Event, Request, Snapshot};
use crate::selfreg_external::VerifiedSignal;
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::{
    ctdp, rsip,
    signal::{
        Evidence, ObjectId, Observation, RequestId, Signal, SignalKind, SignalSource, UtcMillis,
    },
};
use quartz_protocol as wire;
use std::time::Duration;

fn rejected() -> Error {
    Error::External {
        source: crate::selfreg_external::Error::Rejected,
    }
}
pub fn request(verified: VerifiedSignal) -> Result<Request, Error> {
    Ok(Request {
        uuid: verified.request_uuid().0.clone().into(),
        expected_version: verified
            .expected_version()
            .0
            .try_into()
            .map_err(|_| rejected())?,
        command: super::Command::External(Box::new(verified)),
    })
}
fn evidence(value: &wire::selfreg::ExternalObservation) -> Evidence {
    match value {
        wire::selfreg::ExternalObservation::None {} => Evidence::None,
        wire::selfreg::ExternalObservation::Present {} => Evidence::External {
            observation: Observation::Present,
        },
        wire::selfreg::ExternalObservation::Absent {} => Evidence::External {
            observation: Observation::Absent,
        },
        wire::selfreg::ExternalObservation::Count { value } => Evidence::External {
            observation: Observation::Count(*value),
        },
        wire::selfreg::ExternalObservation::Duration { duration_ms } => Evidence::External {
            observation: Observation::Duration(Duration::from_millis(*duration_ms)),
        },
    }
}
pub(super) struct Decision {
    pub events: Vec<Event>,
    pub publish: bool,
}

pub(super) fn decide(
    current: &Snapshot,
    payload: &wire::selfreg::ExternalSignal,
    source: SignalSource,
    request_uuid: RequestId,
    context: &common::Context,
) -> Result<Decision, Error> {
    let mut unit_type = None;
    let (object, at, observation, kind) = match payload {
        wire::selfreg::ExternalSignal::Start {
            object,
            at,
            evidence,
            goal,
            unit_type: label,
            ..
        } => {
            if label.as_ref().is_some_and(|s| s.trim().is_empty()) {
                return Err(rejected());
            }
            unit_type = label.clone();
            (
                object,
                at,
                evidence,
                SignalKind::Start { goal: goal.clone() },
            )
        }
        wire::selfreg::ExternalSignal::Reserve {
            object,
            at,
            evidence,
            count,
            stage,
            ..
        } => {
            if stage.is_some_and(|stage| stage != 0) {
                return Err(rejected());
            }
            (object, at, evidence, SignalKind::Reserve { count: *count })
        }
        wire::selfreg::ExternalSignal::Immediate {
            object,
            at,
            evidence,
            generation,
            stage,
            ..
        } => {
            let reservation = current
                .ctdp
                .reservations()
                .get(&ObjectId::from(object.0.clone()))
                .ok_or_else(rejected)?;
            let ctdp::ReservationPhase::Waiting(active) = &reservation.phase else {
                return Err(rejected());
            };
            if generation.0 != reservation.generation || *stage as usize != active.stage {
                return Err(rejected());
            }
            (object, at, evidence, SignalKind::Immediate)
        }
        wire::selfreg::ExternalSignal::Report {
            object,
            at,
            evidence,
            target,
            ..
        } => {
            super::focus::active(current, target).map_err(|_| rejected())?;
            (object, at, evidence, SignalKind::ReportSuspected)
        }
        wire::selfreg::ExternalSignal::PolicyEvidence {
            object,
            at,
            evidence,
            suggestion,
            ..
        } => (
            object,
            at,
            evidence,
            SignalKind::PolicyEvidence {
                suggestion: match suggestion {
                    wire::selfreg::ExternalPolicySuggestion::Satisfied => {
                        quartz_domain::selfreg::signal::PolicySuggestion::Satisfied
                    }
                    wire::selfreg::ExternalPolicySuggestion::Unsatisfied => {
                        quartz_domain::selfreg::signal::PolicySuggestion::Unsatisfied
                    }
                },
            },
        ),
        wire::selfreg::ExternalSignal::Heartbeat { .. } => {
            return Ok(Decision {
                events: Vec::new(),
                publish: false,
            });
        }
    };
    let signal = Signal {
        source,
        kind,
        object: Some(object.0.clone().into()),
        at: UtcMillis::new(*at),
        request_uuid,
        evidence: evidence(observation),
    };
    if let wire::selfreg::ExternalSignal::PolicyEvidence {
        logical_day,
        anchor,
        ..
    } = payload
    {
        let context = common::Context {
            at: context.at,
            logical_day: common::LogicalDay {
                date: context.logical_day.date,
                start: context.logical_day.start,
                end: context.logical_day.end,
            },
        };
        let command = rsip::Command::Evidence {
            signal,
            day: logical_day.as_ref().map(|d| common::LogicalDay {
                date: d.date,
                start: UtcMillis::new(d.start_utc_ms),
                end: UtcMillis::new(d.end_utc_ms),
            }),
            anchor: anchor.clone(),
        };
        let events = rsip::decide(&current.rsip, &command, &context).map_err(|_| rejected())?;
        return Ok(Decision {
            events: events.into_iter().map(Event::Rsip).collect(),
            publish: true,
        });
    }
    let mut events = ctdp::decide(&current.ctdp, &ctdp::Command::Signal(signal), context)
        .map_err(|_| rejected())?;
    if let Some(unit_type) = unit_type {
        for event in &mut events {
            if let ctdp::Event::SessionStarted { session, .. } = event {
                session.unit_type = Some(unit_type.clone());
            }
        }
    }
    Ok(Decision {
        events: events.into_iter().map(Event::Ctdp).collect(),
        publish: true,
    })
}
