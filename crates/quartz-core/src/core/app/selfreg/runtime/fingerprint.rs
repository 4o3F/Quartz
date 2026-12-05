use super::{Command, Request};
use quartz_domain::selfreg::{ctdp, rsip};
use serde_json::{Value, json};

pub(super) fn encode(request: &Request) -> Result<Vec<u8>, serde_json::Error> {
    if let Command::Deadline(deadline) = &request.command {
        return serde_json::to_vec(
            &json!({ "version": 1, "protocol": "deadline", "command": deadline }),
        );
    }
    let command = match &request.command {
        Command::Focus(request) => json!({ "focus":request }),
        Command::External(verified) => json!({ "external": verified.payload() }),
        Command::Policy(request) => json!({ "policy":request }),
        Command::Deadline(deadline) => json!({ "deadline": deadline }),
        Command::Monitor(candidate) => {
            json!({ "protocol": "ctdp", "monitor": candidate.signal, "fact_kind": candidate.kind, "task": candidate.task,
            "run": candidate.barrier.run.get(), "after": candidate.barrier.sequence,
            "first": candidate.first.get(), "last": candidate.last.get() })
        }
        Command::Ctdp(command) => ctdp(command),
        Command::Rsip(command) => rsip(command),
        Command::AllowWithRule { command, rule } => {
            json!({ "protocol": "ctdp", "user": ctdp_action(&command.action), "machine_rule": rule })
        }
    };
    let expected_version = match &request.command {
        Command::Monitor(candidate) if candidate.task.is_some() => None,
        _ => Some(request.expected_version),
    };
    serde_json::to_vec(
        &json!({ "version": 1, "expected_version": expected_version, "command": command }),
    )
}
fn ctdp(command: &ctdp::Command) -> Value {
    match command {
        ctdp::Command::TrayAbandon { object, .. } => {
            json!({"protocol":"ctdp", "tray_abandon":object})
        }
        ctdp::Command::TrayComplete { object, .. } => {
            json!({"protocol":"ctdp", "tray_complete":object})
        }
        ctdp::Command::User(command) => {
            json!({ "protocol": "ctdp", "user": ctdp_action(&command.action) })
        }
        ctdp::Command::Signal(signal) => json!({ "protocol": "ctdp", "signal": signal }),
        ctdp::Command::Deadline(command) => json!({ "protocol": "ctdp", "deadline": {
            "reservation": command.reservation, "generation": command.generation, "stage": command.stage,
        }}),
    }
}
fn ctdp_action(action: &ctdp::UserAction) -> Value {
    use ctdp::UserAction as A;
    match action {
        A::CreateChain(value) => json!(["create_chain", value]),
        A::UpdateChain(value) => json!(["update_chain", value]),
        A::ArchiveChain(value) => json!(["archive_chain", value]),
        A::CreateReservation(value) => json!(["create_reservation", value]),
        A::UpdateReservation(value) => json!(["update_reservation", value]),
        A::ArchiveReservation(value) => json!(["archive_reservation", value]),
        A::Start {
            object,
            goal,
            unit_type,
        } => json!(["start", object, goal, unit_type]),
        A::Complete(value) => json!(["complete", value]),
        A::Abandon(value) => json!(["abandon", value]),
        A::JudgeFail(value) => json!(["judge_fail", value]),
        A::JudgeAllow { target, precedent } => json!(["judge_allow", target, precedent]),
    }
}
fn rsip(command: &rsip::Command) -> Value {
    match command {
        rsip::Command::Signal(signal) => json!({ "protocol": "rsip", "signal": signal }),
        rsip::Command::Evidence {
            signal,
            day,
            anchor,
        } => json!({ "protocol": "rsip", "signal": signal, "day": day, "anchor": anchor }),
        rsip::Command::User(command) => {
            use rsip::UserAction as A;
            let action = match &command.action {
                A::GroupCreate {
                    definition,
                    members,
                    tolerance,
                    parent,
                } => json!(["group_create", definition, members, tolerance, parent]),
                A::GroupRelightMember { group, member } => {
                    json!(["group_relight_member", group, member])
                }
                A::Create(value) => json!(["create", value]),
                A::Update(value) => json!(["update", value]),
                A::Strengthen(value) => json!(["strengthen", value]),
                A::Freeze {
                    policy,
                    from,
                    until,
                    reason,
                } => json!(["freeze", policy, from, until, reason]),
                A::Unfreeze(value) => json!(["unfreeze", value]),
                A::Archive(value) => json!(["archive", value]),
                A::Light { policy, parent } => json!(["light", policy, parent]),
                A::Extinguish(preview) => json!(["extinguish", preview]),
                A::Settle {
                    policy,
                    day,
                    decision,
                } => {
                    let decision = match decision {
                        rsip::SettlementDecision::Satisfied => "satisfied",
                        rsip::SettlementDecision::Pending => "pending",
                        rsip::SettlementDecision::Unsatisfied {
                            action: rsip::UnmetAction::Keep,
                        } => "unsatisfied_keep",
                        rsip::SettlementDecision::Unsatisfied {
                            action: rsip::UnmetAction::Extinguish,
                        } => "unsatisfied_extinguish",
                    };
                    json!(["settle", policy, day, decision])
                }
            };
            json!({ "protocol": "rsip", "base_version": command.base_version, "user": action })
        }
    }
}
