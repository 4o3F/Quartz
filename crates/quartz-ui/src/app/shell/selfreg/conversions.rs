//! Copies editable response fields into strict request definitions.

use quartz_protocol::selfreg as wire;

pub(in crate::app::shell) fn chain(
    value: &wire::FocusChainDefinitionView,
) -> wire::FocusChainDefinition {
    wire::FocusChainDefinition {
        version: value.version,
        id: value.id.clone(),
        name: value.name.clone(),
        marker: value.marker.clone(),
        task: match value.task {
            wire::FocusTaskSpecView::Open => wire::FocusTaskSpec::Open {},
            wire::FocusTaskSpecView::Fixed { duration_ms } => {
                wire::FocusTaskSpec::Fixed { duration_ms }
            }
        },
        observability: value.observability,
        default_unit_type: value.default_unit_type.clone(),
        hierarchy: value
            .hierarchy
            .as_ref()
            .map(|hierarchy| wire::FocusHierarchy {
                version: hierarchy.version,
                arities: hierarchy.arities.clone(),
                requirements: hierarchy
                    .requirements
                    .iter()
                    .map(|level| wire::FocusLevelRequirements {
                        level: level.level,
                        requirements: level
                            .requirements
                            .iter()
                            .map(|requirement| match requirement {
                                wire::FocusGroupRequirementView::ReservationAfterUnits {
                                    positions,
                                } => wire::FocusGroupRequirement::ReservationAfterUnits {
                                    positions: positions.clone(),
                                },
                                wire::FocusGroupRequirementView::UnitTypeTarget {
                                    unit_type,
                                    count,
                                } => wire::FocusGroupRequirement::UnitTypeTarget {
                                    unit_type: unit_type.clone(),
                                    count: *count,
                                },
                            })
                            .collect(),
                    })
                    .collect(),
            }),
        monitor: wire::FocusMonitorSettings {
            version: value.monitor.version,
            grace_ms: value.monitor.grace_ms,
            conditions: value
                .monitor
                .conditions
                .iter()
                .map(|condition| match condition {
                    wire::FocusMonitorConditionView::Distraction => {
                        wire::FocusMonitorCondition::Distraction {}
                    }
                    wire::FocusMonitorConditionView::Locked { after_ms } => {
                        wire::FocusMonitorCondition::Locked {
                            after_ms: *after_ms,
                        }
                    }
                    wire::FocusMonitorConditionView::Away { after_ms } => {
                        wire::FocusMonitorCondition::Away {
                            after_ms: *after_ms,
                        }
                    }
                })
                .collect(),
        },
    }
}

pub(in crate::app::shell) fn reservation(
    value: &wire::FocusReservationDefinitionView,
) -> wire::FocusReservationDefinition {
    wire::FocusReservationDefinition {
        version: value.version,
        id: value.id.clone(),
        target_chain: value.target_chain.clone(),
        stages: value
            .stages
            .iter()
            .map(|stage| wire::FocusReservationStage {
                signal: stage.signal,
                within_ms: stage.within_ms,
            })
            .collect(),
        per_count_ms: value.per_count_ms,
    }
}

pub(in crate::app::shell) fn policy(value: &wire::PolicyDefinitionView) -> wire::PolicyDefinition {
    let check = |value: &wire::SelfregRuleReferenceView| wire::SelfregRuleReference {
        full_name: value.full_name.clone(),
        version: value.version,
    };
    wire::PolicyDefinition {
        version: value.version,
        id: value.id.clone(),
        name: value.name.clone(),
        description: value.description.clone(),
        kind: value.kind,
        evaluation: match &value.evaluation {
            wire::PolicyEvaluationModeView::Manual => wire::PolicyEvaluationMode::Manual {},
            wire::PolicyEvaluationModeView::Automatic { check: value } => {
                wire::PolicyEvaluationMode::Automatic {
                    check: check(value),
                }
            }
            wire::PolicyEvaluationModeView::AutomaticSuggestion { check: value } => {
                wire::PolicyEvaluationMode::AutomaticSuggestion {
                    check: check(value),
                }
            }
        },
        strengthenable: value.strengthenable.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_old_conversion<
        T: serde::de::DeserializeOwned + serde::Serialize + PartialEq + std::fmt::Debug,
    >(
        source: &impl serde::Serialize,
        actual: T,
    ) {
        let expected: T =
            serde_json::from_value(serde_json::to_value(source).expect("source JSON"))
                .expect("old conversion");
        assert_eq!(actual, expected);
        assert_eq!(
            serde_json::to_vec(&actual).expect("actual bytes"),
            serde_json::to_vec(&expected).expect("old bytes")
        );
    }

    #[test]
    fn editable_definitions_match_old_json_conversion() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../quartz-protocol/tests/fixtures/selfreg-responses.json"
        )))
        .expect("responses");
        let source: wire::FocusChainDefinitionView = serde_json::from_value(
            fixture
                .pointer("/focus_get/state/definition/definition")
                .expect("/focus_get/state/definition/definition field")
                .clone(),
        )
        .expect("chain");
        assert_old_conversion(&source, chain(&source));
        let mut source = source;
        source.task = wire::FocusTaskSpecView::Open;
        source.hierarchy = None;
        source.observability = wire::FocusObservability::OffComputer;
        assert_old_conversion(&source, chain(&source));
        let source: wire::FocusReservationDefinitionView = serde_json::from_value(
            fixture
                .pointer("/focus_get_reservation/state/definition/definition")
                .expect("/focus_get_reservation/state/definition/definition field")
                .clone(),
        )
        .expect("reservation");
        assert_old_conversion(&source, reservation(&source));
        for value in fixture
            .pointer("/policy_library/policies")
            .expect("/policy_library/policies field")
            .as_array()
            .expect("policies")
        {
            let source: wire::PolicyDefinitionView =
                serde_json::from_value(value.get("definition").expect("definition field").clone())
                    .expect("policy");
            assert_old_conversion(&source, policy(&source));
        }
    }
}
