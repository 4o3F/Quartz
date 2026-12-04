//! Policy definitions, state, and settlement suggestions.
use super::{Evidence, Observation, day, millis, object, rsip, rule_reference, wire};

pub(super) fn policy_definition(
    value: &rsip::PolicyDefinition,
) -> Result<wire::selfreg::PolicyDefinitionView, quartz_protocol::ProtocolError> {
    Ok(wire::selfreg::PolicyDefinitionView {
        version: value.version,
        id: object(&value.id)?,
        name: value.name.clone(),
        description: value.description.clone(),
        kind: value.kind,
        evaluation: match &value.evaluation {
            rsip::EvaluationMode::Manual => wire::selfreg::PolicyEvaluationModeView::Manual,
            rsip::EvaluationMode::Automatic { check } => {
                wire::selfreg::PolicyEvaluationModeView::Automatic {
                    check: rule_reference(&check.full_name, check.version)?,
                }
            }
            rsip::EvaluationMode::AutomaticSuggestion { check } => {
                wire::selfreg::PolicyEvaluationModeView::AutomaticSuggestion {
                    check: rule_reference(&check.full_name, check.version)?,
                }
            }
        },
        strengthenable: value.strengthenable.clone(),
    })
}
pub(super) fn frozen_range(value: &rsip::FrozenRange) -> wire::selfreg::PolicyFrozenRange {
    wire::selfreg::PolicyFrozenRange {
        generation: value.generation,
        from: value.from.to_string(),
        until: value.until.to_string(),
        reason: value.reason.clone(),
        ended_early: value.ended_early,
    }
}
pub fn policy(
    state: &rsip::State,
    value: &rsip::PolicyState,
) -> Result<wire::selfreg::PolicyState, quartz_protocol::ProtocolError> {
    Ok(wire::selfreg::PolicyState {
        definition: policy_definition(&value.definition)?,
        configuration_version: value.configuration_version,
        generation: value.generation,
        parent: match &value.placement {
            rsip::Placement::Lit { parent } => parent.as_ref().map(object).transpose()?,
            rsip::Placement::Library => None,
        },
        lit: matches!(value.placement, rsip::Placement::Lit { .. }),
        archived: value.status == rsip::PolicyStatus::Archived,
        internalized_days: value.internalized_days,
        strength: value.strength,
        last_strengthened: value.last_strengthened.clone(),
        frozen_ranges: value.frozen_ranges.iter().map(frozen_range).collect(),
        latest_satisfied: state.latest_satisfied(&value.definition.id),
        member_of: value.member_of.as_ref().map(object).transpose()?,
        failed: value.failed,
        group: value
            .group
            .as_ref()
            .map(|group| {
                Ok(wire::selfreg::PolicyGroupView {
                    tolerance: group.tolerance,
                    members: group
                        .members
                        .iter()
                        .map(|id| {
                            let member = state.policy(id).map_err(super::internal)?;
                            policy(state, member)
                        })
                        .collect::<Result<_, quartz_protocol::ProtocolError>>()?,
                })
            })
            .transpose()?,
    })
}
pub(in crate::core::app::selfreg::calls) fn result(
    value: rsip::SettlementResult,
) -> wire::selfreg::PolicyCheckResult {
    match value {
        rsip::SettlementResult::Satisfied => wire::selfreg::PolicyCheckResult::Satisfied,
        rsip::SettlementResult::Unsatisfied => wire::selfreg::PolicyCheckResult::Unsatisfied,
        rsip::SettlementResult::Pending => wire::selfreg::PolicyCheckResult::Unknown,
    }
}
pub(in crate::core::app::selfreg::calls) fn suggestion(
    policy: &rsip::PolicyState,
    value: &rsip::Suggestion,
) -> Result<wire::selfreg::PolicySuggestion, quartz_protocol::ProtocolError> {
    let (first_fact, last_fact, duration_ms) = match &value.evidence {
        Evidence::FactRange { first, last } | Evidence::AvailabilityRange { first, last } => {
            (Some(*first), Some(*last), 0)
        }
        Evidence::External {
            observation: Observation::Duration(duration),
        } => (None, None, millis(*duration)?),
        _ => (None, None, 0),
    };
    let check = match &policy.definition.evaluation {
        rsip::EvaluationMode::Manual => None,
        rsip::EvaluationMode::Automatic { check }
        | rsip::EvaluationMode::AutomaticSuggestion { check } => {
            Some(rule_reference(&check.full_name, check.version)?)
        }
    };
    Ok(wire::selfreg::PolicySuggestion {
        policy: object(&policy.definition.id)?,
        configuration_version: value.metadata.common.configuration_version,
        check,
        logical_day: day(&value.day)?,
        result: result(value.result),
        evidence: wire::selfreg::PolicyCheckEvidence {
            first_fact,
            last_fact,
            duration_ms,
            active_time: None,
        },
        unknown: vec![],
    })
}
