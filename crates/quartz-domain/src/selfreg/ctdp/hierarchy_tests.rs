use super::*;
use crate::selfreg::ctdp::{ConfigurationError, EventError, OperationError};
use std::num::NonZeroU64;

fn nonzero(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).expect("positive test count")
}

fn hierarchy(arities: &[u32]) -> Hierarchy {
    Hierarchy::new(arities.iter().copied().map(nonzero).collect()).expect("test hierarchy")
}

fn configured(hierarchy: Hierarchy) -> ChainDefinition {
    ChainDefinition {
        hierarchy: Some(hierarchy),
        ..chain(1, TaskSpec::Open)
    }
}

fn complete(harness: &mut Harness, at: i64, unit_type: Option<&str>) {
    harness.user(
        UserAction::Start {
            object: object(1),
            goal: None,
            unit_type: unit_type.map(str::to_owned),
        },
        at,
    );
    harness.user(UserAction::Complete(object(1)), at + 1);
}

fn with_requirements(
    arities: &[u32],
    level: u32,
    requirements: Vec<GroupRequirement>,
) -> Hierarchy {
    let mut hierarchy = hierarchy(arities);
    hierarchy.requirements.push(LevelRequirements {
        level: nonzero(level),
        requirements,
    });
    hierarchy.validate().expect("test requirements");
    hierarchy
}

fn positions(groups: &[GroupProgress], level: usize) -> Vec<RequirementStatus> {
    let RequirementProgress::ReservationAfterUnits { positions, .. } =
        &groups[level].requirements[0]
    else {
        panic!("reservation requirement")
    };
    positions.iter().map(|position| position.status).collect()
}

fn type_progress(group: &GroupProgress) -> Vec<(String, u64, RequirementStatus)> {
    group
        .requirements
        .iter()
        .filter_map(|requirement| match requirement {
            RequirementProgress::UnitTypeTarget {
                unit_type,
                completed,
                status,
                ..
            } => Some((unit_type.clone(), *completed, *status)),
            _ => None,
        })
        .collect()
}

#[test]
fn default_and_mixed_arities_derive_each_coordinate() {
    let ternary = Hierarchy::ternary(nonzero(3)).expect("default hierarchy");
    assert_eq!(ternary.arities, vec![nonzero(3); 3]);
    let coordinates = ternary
        .coordinates(NonZeroU64::new(14).expect("node"))
        .expect("coordinates");
    assert_eq!(
        coordinates
            .iter()
            .map(|coordinate| {
                (
                    coordinate.level.get(),
                    coordinate.group,
                    coordinate.position.get(),
                    coordinate.arity.get(),
                )
            })
            .collect::<Vec<_>>(),
        [(1, 5, 2, 3), (2, 2, 2, 3), (3, 1, 2, 3)]
    );
    let mixed = hierarchy(&[2, 4, 5]);
    let coordinates = mixed
        .coordinates(NonZeroU64::new(14).expect("node"))
        .expect("coordinates");
    assert_eq!(
        coordinates
            .iter()
            .map(|coordinate| {
                (
                    coordinate.group,
                    coordinate.position.get(),
                    coordinate.arity.get(),
                )
            })
            .collect::<Vec<_>>(),
        [(7, 2, 2), (2, 3, 4), (1, 2, 5)]
    );
    assert!(mixed.coordinates(NonZeroU64::MAX).is_ok());
}

#[test]
fn state_queries_show_empty_partial_and_completed_current_groups() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(configured(hierarchy(&[3, 3]))), 0);
    let groups = harness.state.current_groups(&object(1)).expect("groups");
    assert_eq!(
        (
            groups[0].group,
            groups[0].completed_units,
            groups[0].capacity
        ),
        (1, 0, 3)
    );
    for index in 0..3 {
        complete(&mut harness, index * 10, None);
    }
    let groups = harness
        .state
        .current_groups(&object(1))
        .expect("completed group");
    assert_eq!(
        (
            groups[0].group,
            groups[0].completed_units,
            groups[0].completed_nodes
        ),
        (1, 3, 3)
    );
    complete(&mut harness, 40, None);
    let groups = harness
        .state
        .current_groups(&object(1))
        .expect("next group");
    assert_eq!((groups[0].group, groups[0].completed_units), (2, 1));
    assert_eq!(
        (
            groups[1].group,
            groups[1].completed_units,
            groups[1].completed_nodes,
            groups[1].capacity
        ),
        (1, 1, 4, 9)
    );
    let coordinates = harness
        .state
        .node_coordinates(&object(1), NonZeroU64::new(4).expect("node"))
        .expect("node coordinates");
    assert_eq!(
        (coordinates[0].group, coordinates[0].position.get()),
        (2, 1)
    );
    assert_eq!(
        harness
            .state
            .node_coordinates(&object(1), NonZeroU64::new(5).expect("node")),
        Err(Error::Configuration {
            source: ConfigurationError::UnknownNode { node: 5 }
        })
    );
}

#[test]
fn explicit_unit_type_overrides_default_and_unset_type_falls_back() {
    let config = with_requirements(
        &[3],
        1,
        vec![
            GroupRequirement::UnitTypeTarget {
                unit_type: "阅读".to_owned(),
                count: nonzero(1),
            },
            GroupRequirement::UnitTypeTarget {
                unit_type: "用户自定义类型".to_owned(),
                count: nonzero(1),
            },
        ],
    );
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(configured(config)), 0);
    complete(&mut harness, 10, Some("用户自定义类型"));
    complete(&mut harness, 20, None);
    harness.start(1, 30);
    let ChainPhase::Running(session) = &harness.state.chains()[&object(1)].phase else {
        panic!("running session")
    };
    assert_eq!(session.unit_type.as_deref(), Some("阅读"));
    harness.user(UserAction::Complete(object(1)), 31);
    let groups = harness
        .state
        .current_groups(&object(1))
        .expect("type progress");
    assert_eq!(
        type_progress(&groups[0]),
        [
            ("阅读".to_owned(), 2, RequirementStatus::Satisfied),
            ("用户自定义类型".to_owned(), 1, RequirementStatus::Satisfied),
        ]
    );
    let command = harness.command(UserAction::Start {
        object: object(1),
        goal: None,
        unit_type: Some(" \n ".to_owned()),
    });
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &command, &context(40)),
        Err(Error::Configuration {
            source: ConfigurationError::InvalidUnitType
        })
    );
    assert_eq!(harness.state, before);
}

#[test]
fn labels_remain_optional_without_a_chain_default() {
    let mut definition = configured(hierarchy(&[2]));
    definition.default_unit_type = None;
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(definition), 0);
    harness.start(1, 10);
    let ChainPhase::Running(session) = &harness.state.chains()[&object(1)].phase else {
        panic!("running session")
    };
    assert_eq!(session.unit_type, None);
    harness.user(UserAction::Complete(object(1)), 11);
    complete(&mut harness, 20, Some("任意标签"));
    assert_eq!(harness.state.nodes(&object(1)), Ok(2));
}

#[test]
fn reservation_requirements_track_signals_after_each_position() {
    let config = with_requirements(
        &[3],
        1,
        vec![GroupRequirement::ReservationAfterUnits {
            positions: vec![nonzero(1), nonzero(2)],
        }],
    );
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.user(UserAction::UpdateChain(configured(config)), 0);
    complete(&mut harness, 10, None);
    assert_eq!(
        positions(
            &harness.state.current_groups(&object(1)).expect("groups"),
            0
        ),
        [RequirementStatus::Pending, RequirementStatus::Pending]
    );
    harness.send(2, SignalKind::Reserve { count: None }, 20);
    assert_eq!(
        positions(
            &harness.state.current_groups(&object(1)).expect("groups"),
            0
        ),
        [RequirementStatus::Satisfied, RequirementStatus::Pending]
    );
    complete(&mut harness, 30, None);
    harness.send(2, SignalKind::Reserve { count: None }, 40);
    assert_eq!(
        positions(
            &harness.state.current_groups(&object(1)).expect("groups"),
            0
        ),
        [RequirementStatus::Satisfied, RequirementStatus::Satisfied]
    );
    complete(&mut harness, 50, None);
    let groups = harness.state.current_groups(&object(1)).expect("groups");
    assert!(matches!(
        groups[0].requirements[0],
        RequirementProgress::ReservationAfterUnits {
            status: RequirementStatus::Satisfied,
            ..
        }
    ));
    assert_eq!(harness.state.nodes(&object(1)), Ok(3));
    complete(&mut harness, 60, None);
    assert_eq!(
        positions(
            &harness
                .state
                .current_groups(&object(1))
                .expect("next group"),
            0
        ),
        [RequirementStatus::Pending, RequirementStatus::Pending]
    );
}

#[test]
fn reservations_before_completion_do_not_satisfy_positions_or_punish_missing_requirements() {
    let config = with_requirements(
        &[3],
        1,
        vec![GroupRequirement::ReservationAfterUnits {
            positions: vec![nonzero(1), nonzero(2)],
        }],
    );
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.user(UserAction::UpdateChain(configured(config)), 0);
    harness.send(2, SignalKind::Reserve { count: None }, 5);
    complete(&mut harness, 10, None);
    complete(&mut harness, 20, None);
    harness.send(2, SignalKind::Reserve { count: None }, 30);
    assert_eq!(
        positions(
            &harness.state.current_groups(&object(1)).expect("groups"),
            0
        ),
        [RequirementStatus::Pending, RequirementStatus::Satisfied]
    );
    complete(&mut harness, 40, None);
    assert_eq!(harness.state.nodes(&object(1)), Ok(3));
    assert_eq!(harness.state.generation(&object(1)), Ok(0));
    assert!(
        harness
            .state
            .pending(&object(1))
            .expect("pending")
            .is_empty()
    );
}

#[test]
fn higher_level_positions_refer_to_completed_child_groups() {
    let config = with_requirements(
        &[2, 2],
        2,
        vec![GroupRequirement::ReservationAfterUnits {
            positions: vec![nonzero(1)],
        }],
    );
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.user(UserAction::UpdateChain(configured(config)), 0);
    complete(&mut harness, 10, None);
    harness.send(2, SignalKind::Reserve { count: None }, 20);
    assert_eq!(
        positions(
            &harness.state.current_groups(&object(1)).expect("groups"),
            1
        ),
        [RequirementStatus::Pending]
    );
    complete(&mut harness, 30, None);
    harness.send(2, SignalKind::Reserve { count: None }, 40);
    let groups = harness.state.current_groups(&object(1)).expect("groups");
    assert_eq!(groups[1].completed_units, 1);
    assert_eq!(positions(&groups, 1), [RequirementStatus::Satisfied]);
}

#[test]
fn composite_targets_count_leaf_labels_only_inside_the_current_group() {
    let config = with_requirements(
        &[3, 3],
        2,
        vec![
            GroupRequirement::UnitTypeTarget {
                unit_type: "突击".to_owned(),
                count: nonzero(7),
            },
            GroupRequirement::UnitTypeTarget {
                unit_type: "侦查".to_owned(),
                count: nonzero(2),
            },
        ],
    );
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(configured(config)), 0);
    for index in 0..8 {
        complete(
            &mut harness,
            index * 10,
            Some(if index < 6 { "突击" } else { "侦查" }),
        );
    }
    let groups = harness
        .state
        .current_groups(&object(1))
        .expect("composition");
    assert_eq!(
        type_progress(&groups[1]),
        [
            ("突击".to_owned(), 6, RequirementStatus::Pending),
            ("侦查".to_owned(), 2, RequirementStatus::Satisfied),
        ]
    );
    complete(&mut harness, 80, Some("突击"));
    let groups = harness
        .state
        .current_groups(&object(1))
        .expect("completed composition");
    assert_eq!(groups[1].group, 1);
    assert_eq!(
        type_progress(&groups[1]),
        [
            ("突击".to_owned(), 7, RequirementStatus::Satisfied),
            ("侦查".to_owned(), 2, RequirementStatus::Satisfied),
        ]
    );
    complete(&mut harness, 90, Some("其他类型"));
    let groups = harness
        .state
        .current_groups(&object(1))
        .expect("new composition");
    assert_eq!(groups[1].group, 2);
    assert_eq!(
        type_progress(&groups[1]),
        [
            ("突击".to_owned(), 0, RequirementStatus::Pending),
            ("侦查".to_owned(), 0, RequirementStatus::Pending),
        ]
    );
}

#[test]
fn failure_clears_coordinates_composition_and_reservation_marks() {
    let config = with_requirements(
        &[3],
        1,
        vec![
            GroupRequirement::ReservationAfterUnits {
                positions: vec![nonzero(1)],
            },
            GroupRequirement::UnitTypeTarget {
                unit_type: "阅读".to_owned(),
                count: nonzero(1),
            },
        ],
    );
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.user(UserAction::UpdateChain(configured(config)), 0);
    complete(&mut harness, 10, None);
    harness.send(2, SignalKind::Reserve { count: None }, 20);
    harness.start(1, 30);
    harness.send(1, SignalKind::ReportSuspected, 40);
    harness.fail(1, 50);
    let groups = harness
        .state
        .current_groups(&object(1))
        .expect("reset groups");
    assert_eq!((groups[0].group, groups[0].completed_nodes), (1, 0));
    assert_eq!(positions(&groups, 0), [RequirementStatus::Pending]);
    assert_eq!(
        type_progress(&groups[0]),
        [("阅读".to_owned(), 0, RequirementStatus::Pending)]
    );
    assert_eq!(harness.state.generation(&object(1)), Ok(1));
    complete(&mut harness, 60, Some("其他类型"));
    let coordinate = harness
        .state
        .node_coordinates(&object(1), NonZeroU64::new(1).expect("node"))
        .expect("coordinate");
    assert_eq!((coordinate[0].group, coordinate[0].position.get()), (1, 1));
    assert_eq!(
        replay(&harness.events).expect("replay reset"),
        harness.state
    );
}

#[test]
fn reservation_chain_reset_keeps_main_chain_progress_and_signal_marks() {
    let config = with_requirements(
        &[3],
        1,
        vec![
            GroupRequirement::ReservationAfterUnits {
                positions: vec![nonzero(1)],
            },
            GroupRequirement::UnitTypeTarget {
                unit_type: "阅读".to_owned(),
                count: nonzero(1),
            },
        ],
    );
    let mut harness = Harness::default();
    harness.single_reservation();
    harness.user(UserAction::UpdateChain(configured(config)), 0);
    complete(&mut harness, 10, None);
    harness.send(2, SignalKind::Reserve { count: None }, 20);
    let before = harness.state.current_groups(&object(1)).expect("groups");
    harness.expire(900_020);
    harness.fail(2, 900_030);
    assert_eq!(
        harness.state.current_groups(&object(1)).expect("groups"),
        before
    );
    assert_eq!(harness.state.nodes(&object(1)), Ok(1));
    assert_eq!(positions(&before, 0), [RequirementStatus::Satisfied]);
}

#[test]
fn hierarchy_configuration_round_trips_and_missing_fields_keep_version_one_flat() {
    let config = with_requirements(
        &[2, 4],
        2,
        vec![
            GroupRequirement::ReservationAfterUnits {
                positions: vec![nonzero(1)],
            },
            GroupRequirement::UnitTypeTarget {
                unit_type: "任意类型".to_owned(),
                count: nonzero(7),
            },
        ],
    );
    let definition = configured(config);
    let encoded = serde_json::to_vec(&definition).expect("serialize hierarchy");
    assert_eq!(
        serde_json::from_slice::<ChainDefinition>(&encoded).expect("deserialize hierarchy"),
        definition
    );
    let mut old = serde_json::to_value(chain(1, TaskSpec::Open)).expect("old definition");
    old.as_object_mut()
        .expect("definition object")
        .remove("hierarchy");
    let old: ChainDefinition = serde_json::from_value(old).expect("version one compatibility");
    assert_eq!(old.version, 1);
    assert_eq!(old.hierarchy, None);
    old.validate().expect("valid old definition");
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(old), 0);
    complete(&mut harness, 10, None);
    assert!(
        harness
            .state
            .current_groups(&object(1))
            .expect("flat chain")
            .is_empty()
    );
    assert!(
        harness
            .state
            .node_coordinates(&object(1), NonZeroU64::new(1).expect("node"))
            .expect("flat coordinates")
            .is_empty()
    );
    let mut events = serde_json::to_value(&harness.events).expect("stored events");
    for event in events.as_array_mut().expect("event array") {
        if let Some(definition) = event.get_mut("definition") {
            definition
                .as_object_mut()
                .expect("definition object")
                .remove("hierarchy");
        }
    }
    let loaded: Vec<Event> = serde_json::from_value(events).expect("legacy events");
    assert_eq!(replay(loaded).expect("replay legacy"), harness.state);
}

#[test]
fn changed_configuration_regroups_nodes_without_relabeling_completed_units() {
    let mut harness = Harness::default();
    harness.user(UserAction::CreateChain(configured(hierarchy(&[3, 3]))), 0);
    for index in 0..4 {
        complete(&mut harness, index * 10, None);
    }
    let mut updated = configured(with_requirements(
        &[2, 4],
        2,
        vec![
            GroupRequirement::UnitTypeTarget {
                unit_type: "阅读".to_owned(),
                count: nonzero(4),
            },
            GroupRequirement::UnitTypeTarget {
                unit_type: "新默认".to_owned(),
                count: nonzero(1),
            },
        ],
    ));
    updated.default_unit_type = Some("新默认".to_owned());
    harness.user(UserAction::UpdateChain(updated), 50);
    let groups = harness.state.current_groups(&object(1)).expect("regrouped");
    assert_eq!((groups[0].group, groups[0].completed_units), (2, 2));
    assert_eq!(
        type_progress(&groups[1]),
        [
            ("阅读".to_owned(), 4, RequirementStatus::Satisfied),
            ("新默认".to_owned(), 0, RequirementStatus::Pending),
        ]
    );
    complete(&mut harness, 60, None);
    let groups = harness
        .state
        .current_groups(&object(1))
        .expect("new default");
    assert_eq!(
        type_progress(&groups[1])[1],
        ("新默认".to_owned(), 1, RequirementStatus::Satisfied)
    );
    assert_eq!(
        replay(&harness.events).expect("replay changed config"),
        harness.state
    );
}

#[test]
fn invalid_hierarchy_requirements_and_overflow_are_rejected() {
    assert_eq!(
        Hierarchy::new(Vec::new()),
        Err(Error::Configuration {
            source: ConfigurationError::InvalidHierarchy
        })
    );
    assert_eq!(
        Hierarchy::ternary(nonzero(41)),
        Err(Error::Event {
            source: EventError::Overflow
        })
    );
    assert_eq!(
        Hierarchy::new(vec![nonzero(u32::MAX), nonzero(u32::MAX), nonzero(2)]),
        Err(Error::Event {
            source: EventError::Overflow
        })
    );
    assert!(serde_json::from_str::<Hierarchy>(r#"{"arities":[0]}"#).is_err());
    let mut config = hierarchy(&[3]);
    config.requirements.push(LevelRequirements {
        level: nonzero(2),
        requirements: Vec::new(),
    });
    assert_eq!(
        config.validate(),
        Err(Error::Configuration {
            source: ConfigurationError::InvalidHierarchy
        })
    );
    for requirement in [
        GroupRequirement::ReservationAfterUnits {
            positions: Vec::new(),
        },
        GroupRequirement::ReservationAfterUnits {
            positions: vec![nonzero(4)],
        },
        GroupRequirement::ReservationAfterUnits {
            positions: vec![nonzero(1), nonzero(1)],
        },
        GroupRequirement::UnitTypeTarget {
            unit_type: " ".to_owned(),
            count: nonzero(1),
        },
        GroupRequirement::UnitTypeTarget {
            unit_type: "类型".to_owned(),
            count: nonzero(4),
        },
    ] {
        let mut config = hierarchy(&[3]);
        config.requirements.push(LevelRequirements {
            level: nonzero(1),
            requirements: vec![requirement],
        });
        assert_eq!(
            config.validate(),
            Err(Error::Configuration {
                source: ConfigurationError::InvalidHierarchy
            })
        );
    }
    let mut config = hierarchy(&[3]);
    config.requirements.push(LevelRequirements {
        level: nonzero(1),
        requirements: vec![
            GroupRequirement::UnitTypeTarget {
                unit_type: "类型甲".to_owned(),
                count: nonzero(2),
            },
            GroupRequirement::UnitTypeTarget {
                unit_type: "类型乙".to_owned(),
                count: nonzero(2),
            },
        ],
    });
    assert_eq!(
        config.validate(),
        Err(Error::Configuration {
            source: ConfigurationError::InvalidHierarchy
        })
    );
    let mut harness = Harness::default();
    let command = harness.command(UserAction::CreateChain(configured(config)));
    assert_eq!(
        decide(&harness.state, &command, &context(0)),
        Err(Error::Configuration {
            source: ConfigurationError::InvalidHierarchy
        })
    );
    assert_eq!(harness.state, State::default());
    assert_eq!(
        harness.state.current_groups(&object(999)),
        Err(Error::Operation {
            source: OperationError::UnknownObject
        })
    );
}

#[test]
fn random_hierarchy_sequences_preserve_apply_replay_equivalence() {
    for initial_seed in 0..8 {
        let mut seed = initial_seed;
        let mut harness = Harness::default();
        harness.single_reservation();
        harness.user(
            UserAction::UpdateChain(configured(with_requirements(
                &[3, 3],
                1,
                vec![
                    GroupRequirement::ReservationAfterUnits {
                        positions: vec![nonzero(1), nonzero(2)],
                    },
                    GroupRequirement::UnitTypeTarget {
                        unit_type: "自定义".to_owned(),
                        count: nonzero(1),
                    },
                ],
            ))),
            0,
        );
        let mut other = chain(3, TaskSpec::Open);
        other.hierarchy = Some(hierarchy(&[2, 4]));
        harness.user(UserAction::CreateChain(other), 0);
        let mut reservation = ReservationDefinition::two_stage(object(2), object(1));
        reservation.stages[0].within = Some(Duration::from_secs(2));
        harness.user(UserAction::UpdateReservation(reservation), 0);
        for step in 1..=96 {
            let value = random(&mut seed);
            let at = step * 1_000;
            if value.is_multiple_of(4)
                && matches!(harness.state.chains()[&object(1)].phase, ChainPhase::Ready)
                && matches!(
                    harness.state.reservations()[&object(2)].phase,
                    ReservationPhase::Ready
                )
            {
                harness.user(
                    UserAction::Start {
                        object: object(1),
                        goal: None,
                        unit_type: Some("自定义".to_owned()),
                    },
                    at,
                );
            } else {
                match value % 3 {
                    0 => random_main_step(&mut harness, 1, value, at),
                    1 => random_main_step(&mut harness, 3, value, at),
                    _ => random_reservation_step(&mut harness, value, at),
                }
            }
            let rebuilt = replay(&harness.events).expect("replay hierarchy sequence");
            assert_eq!(rebuilt, harness.state, "seed {initial_seed} step {step}");
            for id in [1, 3] {
                assert_eq!(
                    rebuilt.current_groups(&object(id)),
                    harness.state.current_groups(&object(id))
                );
            }
        }
        let encoded = serde_json::to_vec(&harness.events).expect("serialize hierarchy sequence");
        let events: Vec<Event> = serde_json::from_slice(&encoded).expect("load hierarchy sequence");
        assert_eq!(
            replay(events).expect("replay stored hierarchy sequence"),
            harness.state
        );
    }
}
