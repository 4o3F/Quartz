//! Pure request decisions and preparation of protocol state changes.
use super::external;
use super::{
    Change, Command, Decision, DecisionState, Error, LoadedRequest, PendingRule, Receipt, Request,
    Selfreg, calls, focus, toast,
};
use crate::core::app::deadlines::DeadlineOccurrence;
use quartz_data::{
    rules::selfreg::PrecedentRuleRef,
    store::selfreg::{self as storage, Event},
};
use quartz_domain::selfreg::signal::{SignalKind, SignalSource};
use quartz_domain::{
    facts::QueryRange,
    rules::registry::RuleSnapshot,
    selfreg::{common, ctdp, rsip, signal::UtcMillis},
};

impl Selfreg {
    // All storage and clock observations are supplied by the caller.
    pub(super) fn decide(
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

fn redacted(ranges: &[QueryRange], at: UtcMillis) -> bool {
    ranges
        .iter()
        .any(|range| range.start <= at.get() && at.get() < range.end)
}

// Registry compilation supplies the versioned reference before the pure state transition.
pub(super) fn finish_rule(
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
    pub(super) fn finish(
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
