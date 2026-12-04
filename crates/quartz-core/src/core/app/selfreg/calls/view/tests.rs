use super::*;
use super::{
    focus::{chain_definition, reservation_definition},
    history::event_evidence,
    policy::{frozen_range, policy_definition},
};

fn old_convert<T: serde::de::DeserializeOwned>(value: &impl serde::Serialize) -> T {
    serde_json::from_value(serde_json::to_value(value).expect("serialize source"))
        .expect("old conversion")
}

#[test]
fn history_conversions_match_old_json_fields() {
    let fixture: wire::selfreg::SelfregHistoryResponse =
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../quartz-protocol/tests/fixtures/selfreg-history.json"
        )))
        .expect("history");
    for row in fixture.events {
        let event: storage::Event =
            serde_json::from_value(row.payload.data.clone()).expect("stored event");
        let old_evidence: Evidence = row
            .payload
            .data
            .get("event")
            .expect("event field")
            .get("evidence")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .expect("old evidence")
            .unwrap_or(Evidence::None);
        assert_eq!(event_evidence(&event), old_evidence);
        match event {
            storage::Event::Ctdp(
                ctdp::Event::ChainCreated { definition, .. }
                | ctdp::Event::ChainUpdated { definition, .. },
            ) => {
                let wire::selfreg::FocusDefinitionView::Chain { definition: actual } =
                    chain_definition(&definition).expect("chain view")
                else {
                    panic!("chain");
                };
                assert_eq!(
                    actual.observability,
                    old_convert::<wire::selfreg::FocusObservability>(&definition.observability)
                );
                let expected = definition.hierarchy.as_ref().map(|hierarchy| {
                    let mut value = serde_json::to_value(hierarchy).expect("hierarchy");
                    value
                        .as_object_mut()
                        .expect("hierarchy object")
                        .insert("version".into(), 1.into());
                    serde_json::from_value::<wire::selfreg::FocusHierarchyView>(value)
                        .expect("old hierarchy")
                });
                assert_eq!(actual.hierarchy, expected);
            }
            storage::Event::Ctdp(
                ctdp::Event::ReservationCreated { definition, .. }
                | ctdp::Event::ReservationUpdated { definition, .. },
            ) => {
                let wire::selfreg::FocusDefinitionView::Reservation { definition: actual } =
                    reservation_definition(&definition).expect("reservation view")
                else {
                    panic!("reservation");
                };
                for (actual, source) in actual.stages.iter().zip(&definition.stages) {
                    assert_eq!(
                        actual.signal,
                        old_convert::<wire::selfreg::FocusStageSignal>(&source.signal)
                    );
                }
            }
            storage::Event::Rsip(
                rsip::Event::PolicyCreated { definition, .. }
                | rsip::Event::PolicyUpdated { definition, .. },
            ) => {
                let actual = policy_definition(&definition).expect("policy view");
                let expected: wire::selfreg::PolicyDefinitionView = old_convert(&definition);
                assert_eq!(actual, expected);
                assert_eq!(
                    serde_json::to_vec(&actual).expect("actual bytes"),
                    serde_json::to_vec(&expected).expect("old bytes")
                );
            }
            _ => {}
        }
    }
}

#[test]
fn reference_and_freeze_conversions_match_json_and_reject_zero_versions() {
    let reference = ctdp::MachineConditionRef {
        full_name: "user.precedent/one".into(),
        version: 2,
    };
    assert_eq!(
        rule_reference(&reference.full_name, reference.version).expect("reference"),
        old_convert::<wire::selfreg::SelfregRuleReferenceView>(&reference)
    );
    let invalid = rsip::PolicyCheckRef {
        full_name: reference.full_name,
        version: 0,
    };
    assert!(
        serde_json::from_value::<wire::selfreg::SelfregRuleReferenceView>(
            serde_json::to_value(&invalid).expect("JSON")
        )
        .is_err()
    );
    assert_eq!(
        rule_reference(&invalid.full_name, invalid.version)
            .expect_err("zero version")
            .kind,
        quartz_protocol::ErrorKind::Internal
    );
    let definition = rsip::PolicyDefinition {
        version: 1,
        id: "00000000-0000-4000-8000-000000000001".parse().expect("id"),
        name: "Read".into(),
        description: "Read daily".into(),
        kind: rsip::PolicyKind::Active,
        evaluation: rsip::EvaluationMode::Automatic { check: invalid },
        strengthenable: None,
    };
    assert!(
        serde_json::from_value::<wire::selfreg::PolicyDefinitionView>(
            serde_json::to_value(&definition).expect("JSON")
        )
        .is_err()
    );
    assert_eq!(
        policy_definition(&definition)
            .expect_err("zero version")
            .kind,
        quartz_protocol::ErrorKind::Internal
    );
    let range = rsip::FrozenRange {
        generation: 3,
        from: "2026-11-26".parse().expect("date"),
        until: "2026-11-27".parse().expect("date"),
        reason: "Travel".into(),
        ended_early: true,
    };
    assert_eq!(
        frozen_range(&range),
        old_convert::<wire::selfreg::PolicyFrozenRange>(&range)
    );
}
