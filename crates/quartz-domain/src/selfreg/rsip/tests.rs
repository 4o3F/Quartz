use super::*;
use crate::selfreg::common::{Context, LogicalDay};
use crate::selfreg::signal::{Observation, PolicySuggestion, SignalKind, SourceId, UtcMillis};

fn object(value: u64) -> ObjectId {
    format!("30000000-0000-0000-0000-{value:012x}")
        .parse()
        .expect("policy uuid")
}

fn request(value: u64) -> RequestId {
    format!("40000000-0000-0000-0000-{value:012x}")
        .parse()
        .expect("request uuid")
}

fn context(day: i64, offset: i64) -> Context {
    Context {
        at: UtcMillis::new(day * 86_400_000 + offset),
        logical_day: LogicalDay {
            date: format!("1970-01-{:02}", day + 1).parse().expect("date"),
            start: UtcMillis::new(day * 86_400_000),
            end: UtcMillis::new((day + 1) * 86_400_000),
        },
    }
}

fn definition(id: u64) -> PolicyDefinition {
    PolicyDefinition {
        version: 1,
        id: object(id),
        name: format!("国策 {id}"),
        description: "完成约定的生活行为".to_owned(),
        kind: PolicyKind::SemiPassive,
        evaluation: EvaluationMode::Manual,
        strengthenable: None,
    }
}

#[derive(Default)]
struct Harness {
    state: State,
    events: Vec<Event>,
    requests: u64,
}

impl Harness {
    fn command(&mut self, action: UserAction) -> Command {
        self.requests += 1;
        Command::User(UserCommand {
            request_uuid: request(self.requests),
            base_version: self.state.version(),
            action,
        })
    }

    fn execute(&mut self, command: Command, context: &Context) -> Vec<Event> {
        let events = decide(&self.state, &command, context).expect("valid test command");
        for event in &events {
            self.state = apply(&self.state, event).expect("apply decided event");
        }
        self.events.extend(events.clone());
        events
    }

    fn user(&mut self, action: UserAction, context: &Context) -> Vec<Event> {
        let command = self.command(action);
        self.execute(command, context)
    }

    fn create(&mut self, id: u64) {
        self.user(UserAction::Create(definition(id)), &context(0, 0));
    }

    fn light(&mut self, id: u64, parent: Option<u64>, day: i64) {
        self.user(
            UserAction::Light {
                policy: object(id),
                parent: parent.map(object),
            },
            &context(day, 10),
        );
    }

    fn settle(
        &mut self,
        id: u64,
        day: i64,
        decision: SettlementDecision,
        now: &Context,
    ) -> Vec<Event> {
        self.user(
            UserAction::Settle {
                policy: object(id),
                day: context(day, 0).logical_day,
                decision,
            },
            now,
        )
    }

    fn evidence(
        &mut self,
        id: u64,
        source: SignalSource,
        result: PolicySuggestion,
        now: &Context,
    ) -> Command {
        self.requests += 1;
        Command::Signal(Signal {
            source,
            kind: SignalKind::PolicyEvidence { suggestion: result },
            object: Some(object(id)),
            at: now.at,
            request_uuid: request(self.requests),
            evidence: Evidence::External {
                observation: Observation::Present,
            },
        })
    }
}

fn tree_rows(state: &State) -> Vec<(ObjectId, usize)> {
    state
        .tree()
        .iter()
        .map(|row| (row.policy.definition.id.clone(), row.depth))
        .collect()
}

fn external() -> SignalSource {
    SignalSource::External(
        "50000000-0000-0000-0000-000000000001"
            .parse::<SourceId>()
            .expect("source uuid"),
    )
}

#[test]
fn policy_definitions_round_trip_and_validate_opaque_rule_references() {
    for (index, kind) in [
        PolicyKind::Passive,
        PolicyKind::SemiPassive,
        PolicyKind::Active,
    ]
    .into_iter()
    .enumerate()
    {
        let mut policy = definition(index as u64 + 1);
        policy.kind = kind;
        policy.evaluation = match index {
            0 => EvaluationMode::Manual,
            1 => EvaluationMode::Automatic {
                check: PolicyCheckRef {
                    full_name: "policy/check-one".to_owned(),
                    version: 2,
                },
            },
            _ => EvaluationMode::AutomaticSuggestion {
                check: PolicyCheckRef {
                    full_name: "opaque reference".to_owned(),
                    version: 3,
                },
            },
        };
        policy.validate().expect("valid policy");
        let bytes = serde_json::to_vec(&policy).expect("serialize definition");
        assert_eq!(
            serde_json::from_slice::<PolicyDefinition>(&bytes).expect("deserialize definition"),
            policy
        );
    }
    let mut policy = definition(1);
    policy.description = " ".to_owned();
    assert_eq!(policy.validate(), Err(Error::InvalidDefinition));
    policy.description = "规则说明".to_owned();
    policy.version = 99;
    assert_eq!(
        policy.validate(),
        Err(Error::UnsupportedVersion { version: 99 })
    );
    policy.version = 1;
    policy.evaluation = EvaluationMode::Automatic {
        check: PolicyCheckRef {
            full_name: " ".to_owned(),
            version: 1,
        },
    };
    assert_eq!(policy.validate(), Err(Error::InvalidPolicyCheck));
    policy.evaluation = EvaluationMode::AutomaticSuggestion {
        check: PolicyCheckRef {
            full_name: "policy/check".to_owned(),
            version: 0,
        },
    };
    assert_eq!(policy.validate(), Err(Error::InvalidPolicyCheck));
}

#[test]
fn daily_light_limit_uses_context_logical_days_and_survives_extinguishing() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.create(2);
    let first = Context {
        at: UtcMillis::new(9_000),
        logical_day: LogicalDay {
            date: "1970-01-01".parse().expect("logical date"),
            start: UtcMillis::new(1_000),
            end: UtcMillis::new(10_000),
        },
    };
    harness.user(
        UserAction::Light {
            policy: object(1),
            parent: None,
        },
        &first,
    );
    assert_eq!(harness.state.lit_today(&first), Ok(true));
    let command = harness.command(UserAction::Light {
        policy: object(2),
        parent: None,
    });
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &command, &first),
        Err(Error::DailyLightLimit)
    );
    assert_eq!(harness.state, before);
    let preview = harness
        .state
        .preview_extinguish(&object(1))
        .expect("preview");
    harness.user(UserAction::Extinguish(preview), &first);
    let command = harness.command(UserAction::Light {
        policy: object(1),
        parent: None,
    });
    assert_eq!(
        decide(&harness.state, &command, &first),
        Err(Error::DailyLightLimit)
    );
    let second = Context {
        at: UtcMillis::new(10_000),
        logical_day: LogicalDay {
            date: "1970-01-02".parse().expect("logical date"),
            start: UtcMillis::new(10_000),
            end: UtcMillis::new(19_000),
        },
    };
    assert_eq!(harness.state.lit_today(&second), Ok(false));
    harness.user(
        UserAction::Light {
            policy: object(2),
            parent: None,
        },
        &second,
    );
    assert_eq!(harness.state.lit_today(&second), Ok(true));
}

#[test]
fn tree_depth_cascade_preview_and_relighting_as_a_leaf_are_consistent() {
    let mut harness = Harness::default();
    for id in 1..=5 {
        harness.create(id);
    }
    harness.light(1, None, 0);
    harness.light(2, Some(1), 1);
    harness.light(3, Some(2), 2);
    harness.light(4, Some(1), 3);
    harness.light(5, None, 4);
    assert_eq!(
        tree_rows(&harness.state),
        [
            (object(1), 0),
            (object(2), 1),
            (object(3), 2),
            (object(4), 1),
            (object(5), 0)
        ]
    );
    let preview = harness
        .state
        .preview_extinguish(&object(2))
        .expect("preview");
    assert_eq!(preview.policies, [object(2), object(3)]);
    let events = harness.user(UserAction::Extinguish(preview.clone()), &context(4, 20));
    let Event::PoliciesExtinguished { policies, .. } = &events[0] else {
        panic!("extinguish event")
    };
    assert_eq!(*policies, preview.policies);
    assert_eq!(
        tree_rows(&harness.state),
        [(object(1), 0), (object(4), 1), (object(5), 0)]
    );
    assert_eq!(
        harness
            .state
            .library()
            .iter()
            .map(|policy| policy.definition.id.clone())
            .collect::<Vec<_>>(),
        [object(2), object(3)]
    );
    harness.light(2, Some(5), 5);
    assert_eq!(
        tree_rows(&harness.state),
        [
            (object(1), 0),
            (object(4), 1),
            (object(5), 0),
            (object(2), 1)
        ]
    );
    assert!(matches!(
        harness
            .state
            .policy(&object(3))
            .expect("library policy")
            .placement,
        Placement::Library
    ));
    assert_eq!(
        harness
            .state
            .policy(&object(2))
            .expect("relit policy")
            .generation,
        2
    );
}

#[test]
fn internalized_days_survive_extinguishing_and_relighting() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.light(1, None, 0);
    harness.settle(1, 0, SettlementDecision::Satisfied, &context(0, 20));
    harness.settle(1, 1, SettlementDecision::Satisfied, &context(1, 20));
    assert_eq!(harness.state.internalized_days(&object(1)), Ok(2));
    let preview = harness
        .state
        .preview_extinguish(&object(1))
        .expect("preview");
    harness.user(UserAction::Extinguish(preview), &context(1, 30));
    assert_eq!(harness.state.internalized_days(&object(1)), Ok(2));
    harness.light(1, None, 2);
    harness.settle(1, 2, SettlementDecision::Satisfied, &context(2, 20));
    assert_eq!(harness.state.internalized_days(&object(1)), Ok(3));
    assert_eq!(
        harness
            .state
            .settlement(&object(1), &context(0, 0).logical_day),
        Ok(SettlementResult::Satisfied)
    );
}

#[test]
fn pending_result_can_be_confirmed_once_without_double_counting() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.light(1, None, 0);
    harness.settle(1, 0, SettlementDecision::Pending, &context(0, 20));
    assert_eq!(
        harness
            .state
            .settlement(&object(1), &context(0, 0).logical_day),
        Ok(SettlementResult::Pending)
    );
    assert_eq!(harness.state.internalized_days(&object(1)), Ok(0));
    let again = harness.command(UserAction::Settle {
        policy: object(1),
        day: context(0, 0).logical_day,
        decision: SettlementDecision::Pending,
    });
    assert_eq!(
        decide(&harness.state, &again, &context(0, 30)),
        Err(Error::AlreadyPending)
    );
    let command = harness.command(UserAction::Settle {
        policy: object(1),
        day: context(0, 0).logical_day,
        decision: SettlementDecision::Satisfied,
    });
    harness.execute(command.clone(), &context(0, 40));
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &command, &context(0, 50)),
        Err(Error::DuplicateRequest)
    );
    let duplicate = harness.command(UserAction::Settle {
        policy: object(1),
        day: context(0, 0).logical_day,
        decision: SettlementDecision::Satisfied,
    });
    assert_eq!(
        decide(&harness.state, &duplicate, &context(0, 50)),
        Err(Error::AlreadySettled)
    );
    assert_eq!(harness.state, before);
    assert_eq!(harness.state.internalized_days(&object(1)), Ok(1));
}

#[test]
fn automatic_and_external_suggestions_leave_tree_and_final_result_pending() {
    let mut harness = Harness::default();
    for id in 1..=2 {
        let mut policy = definition(id);
        let check = PolicyCheckRef {
            full_name: "checks/daily".to_owned(),
            version: 4,
        };
        policy.evaluation = if id == 1 {
            EvaluationMode::Automatic { check }
        } else {
            EvaluationMode::AutomaticSuggestion { check }
        };
        harness.user(UserAction::Create(policy), &context(0, 0));
    }
    harness.light(1, None, 0);
    harness.light(2, Some(1), 1);
    let before = tree_rows(&harness.state);
    let command = harness.evidence(
        1,
        SignalSource::Monitor,
        PolicySuggestion::Satisfied,
        &context(1, 20),
    );
    harness.execute(command, &context(1, 20));
    let command = harness.evidence(
        2,
        external(),
        PolicySuggestion::Unsatisfied,
        &context(1, 30),
    );
    harness.execute(command, &context(1, 30));
    assert_eq!(tree_rows(&harness.state), before);
    for id in 1..=2 {
        assert_eq!(
            harness
                .state
                .settlement(&object(id), &context(1, 0).logical_day),
            Ok(SettlementResult::Pending)
        );
        assert_eq!(harness.state.internalized_days(&object(id)), Ok(0));
    }
    let suggestions = harness
        .state
        .suggestions(&object(2), &context(1, 0).logical_day)
        .expect("suggestions");
    assert_eq!(suggestions.len(), 1);
    assert_eq!(suggestions[0].metadata.common.source, external());
    harness.settle(1, 1, SettlementDecision::Satisfied, &context(1, 40));
    harness.settle(
        2,
        1,
        SettlementDecision::Unsatisfied {
            action: UnmetAction::Keep,
        },
        &context(1, 50),
    );
    assert_eq!(harness.state.internalized_days(&object(1)), Ok(1));
    assert_eq!(tree_rows(&harness.state), before);
    assert_eq!(
        harness
            .state
            .settlement(&object(2), &context(1, 0).logical_day),
        Ok(SettlementResult::Unsatisfied)
    );
}

#[test]
fn user_can_confirm_unsatisfied_and_extinguish_the_previewed_subtree_atomically() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.create(2);
    harness.light(1, None, 0);
    harness.light(2, Some(1), 1);
    let preview = harness
        .state
        .preview_extinguish(&object(1))
        .expect("preview");
    let events = harness.settle(
        1,
        1,
        SettlementDecision::Unsatisfied {
            action: UnmetAction::Extinguish,
        },
        &context(1, 20),
    );
    assert_eq!(events.len(), 1);
    let Event::PolicySettled { extinguished, .. } = &events[0] else {
        panic!("combined settlement")
    };
    assert_eq!(*extinguished, preview.policies);
    assert!(harness.state.tree().is_empty());
    assert_eq!(harness.state.library().len(), 2);
    let daily = harness
        .state
        .settlements_on(&context(1, 0).logical_day)
        .expect("daily states");
    assert_eq!(daily.len(), 2);
    assert_eq!(daily[0].result, SettlementResult::Unsatisfied);
    assert_eq!(daily[1].result, SettlementResult::Pending);
}

#[test]
fn external_signal_types_and_event_sources_cannot_extinguish_or_confirm() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.light(1, None, 0);
    let command = harness.evidence(
        1,
        external(),
        PolicySuggestion::Unsatisfied,
        &context(0, 20),
    );
    harness.execute(command, &context(0, 20));
    for name in ["extinguish", "settle", "light"] {
        assert!(serde_json::from_str::<SignalKind>(&format!(r#"{{"kind":"{name}"}}"#)).is_err());
    }
    let preview = harness
        .state
        .preview_extinguish(&object(1))
        .expect("preview");
    let user = harness.command(UserAction::Extinguish(preview));
    let mut events = decide(&harness.state, &user, &context(0, 30)).expect("user extinguish");
    let Event::PoliciesExtinguished { metadata, .. } = &mut events[0] else {
        panic!("extinguish event")
    };
    metadata.common.source = external();
    let before = harness.state.clone();
    assert_eq!(apply(&harness.state, &events[0]), Err(Error::InvalidEvent));
    assert_eq!(harness.state, before);
    let user = harness.command(UserAction::Settle {
        policy: object(1),
        day: context(0, 0).logical_day,
        decision: SettlementDecision::Satisfied,
    });
    let mut events = decide(&harness.state, &user, &context(0, 40)).expect("user settlement");
    let Event::PolicySettled { metadata, .. } = &mut events[0] else {
        panic!("settlement event")
    };
    metadata.common.source = external();
    assert_eq!(apply(&harness.state, &events[0]), Err(Error::InvalidEvent));
    assert_eq!(harness.state, before);
}

#[test]
fn stale_commands_previews_and_duplicate_evidence_have_explicit_errors() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.create(2);
    harness.light(1, None, 0);
    let preview = harness
        .state
        .preview_extinguish(&object(1))
        .expect("preview");
    let old = harness.command(UserAction::Extinguish(preview.clone()));
    harness.light(2, Some(1), 1);
    let before = harness.state.clone();
    assert!(matches!(
        decide(&harness.state, &old, &context(1, 20)),
        Err(Error::StaleVersion { .. })
    ));
    let command = harness.command(UserAction::Extinguish(preview));
    assert_eq!(
        decide(&harness.state, &command, &context(1, 20)),
        Err(Error::StalePreview)
    );
    assert_eq!(harness.state, before);
    let evidence = harness.evidence(1, external(), PolicySuggestion::Satisfied, &context(1, 30));
    harness.execute(evidence.clone(), &context(1, 30));
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &evidence, &context(1, 40)),
        Err(Error::DuplicateRequest)
    );
    assert_eq!(harness.state, before);
}

#[test]
fn invalid_parent_and_modified_preview_do_not_change_the_tree() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.create(2);
    let command = harness.command(UserAction::Light {
        policy: object(2),
        parent: Some(object(2)),
    });
    assert_eq!(
        decide(&harness.state, &command, &context(0, 10)),
        Err(Error::InvalidParent)
    );
    let command = harness.command(UserAction::Light {
        policy: object(2),
        parent: Some(object(1)),
    });
    assert_eq!(
        decide(&harness.state, &command, &context(0, 10)),
        Err(Error::InvalidParent)
    );
    harness.light(1, None, 0);
    harness.light(2, Some(1), 1);
    let mut preview = harness
        .state
        .preview_extinguish(&object(1))
        .expect("preview");
    preview.policies.pop();
    let command = harness.command(UserAction::Extinguish(preview));
    let before = harness.state.clone();
    assert_eq!(
        decide(&harness.state, &command, &context(1, 20)),
        Err(Error::InvalidPreview)
    );
    assert_eq!(harness.state, before);
}

#[test]
fn historical_confirmation_preserves_days_but_cannot_extinguish_a_new_activation() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.light(1, None, 0);
    let preview = harness
        .state
        .preview_extinguish(&object(1))
        .expect("preview");
    harness.user(UserAction::Extinguish(preview), &context(0, 20));
    harness.light(1, None, 1);
    let command = harness.command(UserAction::Settle {
        policy: object(1),
        day: context(0, 0).logical_day,
        decision: SettlementDecision::Unsatisfied {
            action: UnmetAction::Extinguish,
        },
    });
    assert_eq!(
        decide(&harness.state, &command, &context(1, 20)),
        Err(Error::StaleActivation)
    );
    harness.settle(1, 0, SettlementDecision::Satisfied, &context(1, 30));
    assert_eq!(harness.state.internalized_days(&object(1)), Ok(1));
    assert!(matches!(
        harness
            .state
            .policy(&object(1))
            .expect("active policy")
            .placement,
        Placement::Lit { .. }
    ));
    let mut stale = harness.evidence(
        1,
        external(),
        PolicySuggestion::Unsatisfied,
        &context(1, 40),
    );
    let Command::Signal(signal) = &mut stale else {
        panic!("signal")
    };
    signal.at = context(0, 15).at;
    assert_eq!(
        decide(&harness.state, &stale, &context(1, 40)),
        Err(Error::StaleSignal)
    );
}

#[test]
fn zero_elapsed_activation_still_has_a_daily_result() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.light(1, None, 0);
    harness.settle(
        1,
        0,
        SettlementDecision::Unsatisfied {
            action: UnmetAction::Extinguish,
        },
        &context(0, 10),
    );
    assert_eq!(
        harness
            .state
            .settlement(&object(1), &context(0, 0).logical_day),
        Ok(SettlementResult::Unsatisfied)
    );
}

#[test]
fn invalid_dates_future_days_and_changed_boundaries_are_rejected() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.create(2);
    harness.light(1, None, 0);
    let command = harness.command(UserAction::Settle {
        policy: object(1),
        day: context(1, 0).logical_day,
        decision: SettlementDecision::Satisfied,
    });
    assert_eq!(
        decide(&harness.state, &command, &context(0, 20)),
        Err(Error::FutureDay)
    );
    let mut changed = context(0, 0).logical_day;
    changed.start = UtcMillis::new(1);
    assert_eq!(
        harness.state.settlement(&object(1), &changed),
        Err(Error::DayMismatch)
    );
    assert_eq!(
        harness
            .state
            .settlement(&object(2), &context(0, 0).logical_day),
        Err(Error::NotLitOnDay)
    );
    let mut invalid = context(0, 20);
    invalid.logical_day.end = invalid.logical_day.start;
    let command = harness.command(UserAction::Update(definition(1)));
    assert_eq!(
        decide(&harness.state, &command, &invalid),
        Err(Error::InvalidLogicalDay)
    );
    invalid = context(0, 20);
    invalid.at = invalid.logical_day.end;
    assert_eq!(
        decide(&harness.state, &command, &invalid),
        Err(Error::InvalidContext)
    );
    assert_eq!(
        harness.state.internalized_days(&object(999)),
        Err(Error::UnknownPolicy)
    );
}

#[test]
fn definition_revisions_and_settlement_history_replay_without_current_settings() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.light(1, None, 0);
    harness.settle(1, 0, SettlementDecision::Satisfied, &context(0, 20));
    let mut definition = definition(1);
    definition.name = "修改后的名称".to_owned();
    definition.evaluation = EvaluationMode::AutomaticSuggestion {
        check: PolicyCheckRef {
            full_name: "checks/revised".to_owned(),
            version: 9,
        },
    };
    harness.user(UserAction::Update(definition), &context(1, 10));
    let command = harness.evidence(
        1,
        SignalSource::Monitor,
        PolicySuggestion::Satisfied,
        &context(1, 20),
    );
    harness.execute(command, &context(1, 20));
    harness.settle(1, 1, SettlementDecision::Satisfied, &context(1, 30));
    assert_eq!(
        harness
            .state
            .policy(&object(1))
            .expect("policy")
            .configuration_version,
        2
    );
    let bytes = serde_json::to_vec(&harness.events).expect("serialize events");
    let events: Vec<Event> = serde_json::from_slice(&bytes).expect("deserialize events");
    assert_eq!(replay(events).expect("replay saved events"), harness.state);
    assert_eq!(
        replay(&harness.events).expect("replay references"),
        harness.state
    );
}

fn random(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    *seed
}

#[test]
fn deterministic_random_sequences_replay_and_failures_preserve_state() {
    for initial_seed in 0..8 {
        let mut seed = initial_seed;
        let mut harness = Harness::default();
        for id in 1..=6 {
            harness.create(id);
        }
        for step in 1..=96 {
            let value = random(&mut seed);
            let now = context(step / 8, (step % 8) * 100 + 100);
            let id = value / 7 % 6 + 1;
            let command = match value % 7 {
                0 => {
                    let parent = if value.is_multiple_of(2) {
                        harness
                            .state
                            .tree()
                            .first()
                            .map(|row| row.policy.definition.id.clone())
                    } else {
                        None
                    };
                    harness.command(UserAction::Light {
                        policy: object(id),
                        parent,
                    })
                }
                1 if matches!(
                    harness.state.policy(&object(id)).expect("policy").placement,
                    Placement::Lit { .. }
                ) =>
                {
                    let preview = harness
                        .state
                        .preview_extinguish(&object(id))
                        .expect("preview");
                    harness.command(UserAction::Extinguish(preview))
                }
                2 => harness.command(UserAction::Settle {
                    policy: object(id),
                    day: now.logical_day.clone(),
                    decision: SettlementDecision::Satisfied,
                }),
                3 => harness.command(UserAction::Settle {
                    policy: object(id),
                    day: now.logical_day.clone(),
                    decision: SettlementDecision::Unsatisfied {
                        action: if value.is_multiple_of(2) {
                            UnmetAction::Keep
                        } else {
                            UnmetAction::Extinguish
                        },
                    },
                }),
                4 => harness.evidence(id, external(), PolicySuggestion::Unsatisfied, &now),
                5 => harness.command(UserAction::Settle {
                    policy: object(id),
                    day: now.logical_day.clone(),
                    decision: SettlementDecision::Pending,
                }),
                _ => {
                    let mut definition = harness
                        .state
                        .policy(&object(id))
                        .expect("policy")
                        .definition
                        .clone();
                    definition.name = format!("名称 {step}");
                    harness.command(UserAction::Update(definition))
                }
            };
            let before = harness.state.clone();
            match decide(&harness.state, &command, &now) {
                Ok(events) => {
                    for event in &events {
                        harness.state = apply(&harness.state, event).expect("apply legal event");
                    }
                    harness.events.extend(events);
                }
                Err(_) => assert_eq!(harness.state, before, "seed {initial_seed} step {step}"),
            }
            assert_eq!(
                replay(&harness.events).expect("replay random events"),
                harness.state,
                "seed {initial_seed} step {step}"
            );
        }
        let encoded = serde_json::to_vec(&harness.events).expect("serialize sequence");
        let stored: Vec<Event> = serde_json::from_slice(&encoded).expect("load sequence");
        assert_eq!(
            replay(stored).expect("replay stored sequence"),
            harness.state
        );
    }
}

#[test]
fn archive_is_replayable_and_prevents_update_and_light() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.user(UserAction::Archive(object(1)), &context(0, 1));
    assert_eq!(
        harness.state.policy(&object(1)).expect("policy").status,
        PolicyStatus::Archived
    );
    assert_eq!(replay(&harness.events).expect("replay"), harness.state);
    for action in [
        UserAction::Update(definition(1)),
        UserAction::Light {
            policy: object(1),
            parent: None,
        },
        UserAction::Archive(object(1)),
    ] {
        let command = harness.command(action);
        assert_eq!(
            decide(&harness.state, &command, &context(0, 2)),
            Err(Error::Archived)
        );
    }
}

#[test]
fn archive_requires_explicit_extinguish_and_old_events_remain_readable() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.user(UserAction::Update(definition(1)), &context(0, 1));
    harness.light(1, None, 0);
    let command = harness.command(UserAction::Archive(object(1)));
    assert_eq!(
        decide(&harness.state, &command, &context(0, 11)),
        Err(Error::AlreadyLit)
    );
    for event in &harness.events {
        let mut value = serde_json::to_value(event).expect("encode");
        value.as_object_mut().expect("object").remove("status");
        value.as_object_mut().expect("object").remove("explanation");
        assert_eq!(
            serde_json::from_value::<Event>(value).expect("old payload"),
            *event
        );
    }
    let preview = harness
        .state
        .preview_extinguish(&object(1))
        .expect("preview");
    harness.user(UserAction::Extinguish(preview), &context(0, 12));
    harness.user(UserAction::Archive(object(1)), &context(0, 13));
    assert_eq!(replay(&harness.events).expect("replay"), harness.state);
}

#[test]
fn external_evidence_can_replay_an_explicit_logical_day_and_anchor() {
    let mut harness = Harness::default();
    harness.create(1);
    harness.light(1, None, 0);
    harness.settle(1, 1, SettlementDecision::Satisfied, &context(1, 30));
    let Command::Signal(signal) = harness.evidence(
        1,
        external(),
        PolicySuggestion::Unsatisfied,
        &context(0, 20),
    ) else {
        panic!("signal");
    };
    let command = Command::Evidence {
        signal,
        day: Some(context(0, 0).logical_day.clone()),
        anchor: Some("first_active".into()),
    };
    let event = decide(&harness.state, &command, &context(1, 40))
        .expect("backdated evidence after today's settlement")
        .remove(0);
    let state = apply(&harness.state, &event).expect("explicit evidence day");
    let suggestions = state
        .suggestions(&object(1), &context(0, 0).logical_day)
        .expect("suggestions");
    assert_eq!(suggestions.len(), 1);
    assert_eq!(
        state
            .settlement(&object(1), &context(0, 0).logical_day)
            .expect("result"),
        SettlementResult::Pending
    );
    harness.events.push(event);
    assert_eq!(replay(&harness.events).expect("replay"), state);
    let mut old =
        serde_json::to_value(harness.events.last().expect("evidence event")).expect("json");
    old.as_object_mut().expect("object").remove("day");
    old.as_object_mut().expect("object").remove("anchor");
    assert!(matches!(
        serde_json::from_value::<Event>(old).expect("legacy evidence"),
        Event::EvidenceRecorded {
            day: None,
            anchor: None,
            ..
        }
    ));
}

fn strength_harness() -> Harness {
    let mut h = Harness::default();
    let mut d = definition(1);
    d.strengthenable = Some("每级提前 15 分钟".into());
    h.user(UserAction::Create(d), &context(0, 0));
    h.light(1, None, 0);
    h
}

#[test]
fn strength_limits_reset_and_zero_level_extinguish_replay() {
    let mut h = strength_harness();
    let command = h.command(UserAction::Strengthen(object(1)));
    assert_eq!(
        decide(&h.state, &command, &context(0, 11)),
        Err(Error::StrengthRequiresSatisfied)
    );
    h.settle(1, 0, SettlementDecision::Satisfied, &context(0, 20));
    h.user(UserAction::Strengthen(object(1)), &context(0, 21));
    let command = h.command(UserAction::Strengthen(object(1)));
    assert_eq!(
        decide(&h.state, &command, &context(0, 22)),
        Err(Error::DailyStrengthLimit)
    );
    h.user(UserAction::Strengthen(object(1)), &context(1, 0));
    assert_eq!(
        h.state
            .policy(&object(1))
            .expect("valid test state")
            .strength,
        2
    );
    let events = h.settle(
        1,
        1,
        SettlementDecision::Unsatisfied {
            action: UnmetAction::Extinguish,
        },
        &context(1, 20),
    );
    assert!(matches!(events[0], Event::PolicyStrengthReset { .. }));
    assert_eq!(
        h.state
            .policy(&object(1))
            .expect("valid test state")
            .strength,
        0
    );
    assert_eq!(h.state.internalized_days(&object(1)), Ok(1));
    assert!(matches!(
        h.state
            .policy(&object(1))
            .expect("valid test state")
            .placement,
        Placement::Lit { .. }
    ));
    assert!(
        h.state
            .strength_reset_on(&object(1), &context(1, 0).logical_day.date)
    );
    h.settle(
        1,
        2,
        SettlementDecision::Unsatisfied {
            action: UnmetAction::Extinguish,
        },
        &context(2, 20),
    );
    assert_eq!(
        h.state
            .policy(&object(1))
            .expect("valid test state")
            .placement,
        Placement::Library
    );
    assert_eq!(replay(&h.events).expect("valid test state"), h.state);
}

#[test]
fn freeze_inclusive_boundary_children_and_thaw_failure() {
    let mut h = strength_harness();
    h.create(2);
    h.settle(1, 0, SettlementDecision::Satisfied, &context(0, 20));
    h.user(UserAction::Strengthen(object(1)), &context(0, 21));
    h.light(2, Some(1), 1);
    h.user(
        UserAction::Freeze {
            policy: object(1),
            from: "1970-01-02".into(),
            until: "1970-01-03".into(),
            reason: "出差".into(),
        },
        &context(1, 86_399_999),
    );
    for day in [1, 2] {
        let command = h.command(UserAction::Settle {
            policy: object(1),
            day: context(day, 0).logical_day,
            decision: SettlementDecision::Satisfied,
        });
        assert_eq!(
            decide(&h.state, &command, &context(day, 86_399_999)),
            Err(Error::Frozen)
        );
    }
    let command = h.command(UserAction::Strengthen(object(1)));
    assert_eq!(
        decide(&h.state, &command, &context(2, 0)),
        Err(Error::Frozen)
    );
    h.settle(2, 2, SettlementDecision::Satisfied, &context(2, 20));
    assert_eq!(h.state.internalized_days(&object(1)), Ok(1));
    assert_eq!(h.state.internalized_days(&object(2)), Ok(1));
    assert!(
        h.state
            .policy(&object(1))
            .expect("valid test state")
            .thaw_on(&"1970-01-04".parse().expect("date"))
    );
    let events = h.settle(
        1,
        3,
        SettlementDecision::Unsatisfied {
            action: UnmetAction::Extinguish,
        },
        &context(3, 20),
    );
    assert!(
        matches!(&events[0], Event::PolicySettled { extinguished, .. } if extinguished.len() == 2)
    );
    assert_eq!(replay(&h.events).expect("valid test state"), h.state);
}

#[test]
fn early_unfreeze_range_validation_and_daily_join() {
    let mut h = strength_harness();
    for (from, until, reason, error) in [
        (
            "1970-01-01",
            "1970-01-05",
            "出差",
            Error::InvalidFreezeRange,
        ),
        (
            "1970-01-02",
            "1970-01-01",
            "出差",
            Error::InvalidFreezeRange,
        ),
        (
            "1970-01-02",
            "1970-02-30",
            "出差",
            Error::InvalidFreezeRange,
        ),
        ("1970-01-02", "1970-01-05", " ", Error::InvalidFreezeReason),
    ] {
        let command = h.command(UserAction::Freeze {
            policy: object(1),
            from: from.into(),
            until: until.into(),
            reason: reason.into(),
        });
        assert_eq!(decide(&h.state, &command, &context(1, 0)), Err(error));
    }
    h.user(
        UserAction::Freeze {
            policy: object(1),
            from: "1970-01-02".into(),
            until: "1970-01-10".into(),
            reason: "出差".into(),
        },
        &context(1, 0),
    );
    assert!(!h.state.lit_today(&context(1, 0)).expect("valid test state"));
    h.user(UserAction::Unfreeze(object(1)), &context(2, 0));
    let p = h.state.policy(&object(1)).expect("valid test state");
    assert!(p.frozen_on(&"1970-01-03".parse().expect("date")));
    assert!(p.thaw_on(&"1970-01-04".parse().expect("date")));
    assert!(!p.frozen_on(&"1970-01-04".parse().expect("date")));
    let command = h.command(UserAction::Unfreeze(object(1)));
    assert_eq!(
        decide(&h.state, &command, &context(2, 1)),
        Err(Error::NotFrozen)
    );
    h.settle(1, 3, SettlementDecision::Satisfied, &context(3, 20));
    assert_eq!(replay(&h.events).expect("valid test state"), h.state);
}

#[test]
fn frozen_activation_ends_when_extinguished_and_relighting_starts_at_zero() {
    let mut h = strength_harness();
    h.settle(1, 0, SettlementDecision::Satisfied, &context(0, 20));
    h.user(UserAction::Strengthen(object(1)), &context(0, 21));
    h.user(UserAction::Strengthen(object(1)), &context(1, 0));
    let duplicate = h.command(UserAction::Strengthen(object(1)));
    assert_eq!(
        decide(&h.state, &duplicate, &context(0, 22)),
        Err(Error::DailyStrengthLimit)
    );
    h.user(
        UserAction::Freeze {
            policy: object(1),
            from: "1970-01-03".into(),
            until: "1970-01-10".into(),
            reason: "Leave".into(),
        },
        &context(2, 0),
    );
    let preview = h
        .state
        .preview_extinguish(&object(1))
        .expect("valid test state");
    h.user(UserAction::Extinguish(preview), &context(2, 1));
    h.light(1, None, 3);
    let policy = h.state.policy(&object(1)).expect("valid test state");
    assert_eq!(policy.strength, 0);
    assert!(!policy.frozen_on(&"1970-01-04".parse().expect("date")));
    assert!(!policy.thaw_on(&"1970-01-04".parse().expect("date")));
    assert_eq!(replay(&h.events).expect("valid test state"), h.state);
}

#[test]
fn strength_definition_validation_and_non_strengthenable_rejection() {
    let mut d = definition(1);
    d.strengthenable = Some(" ".into());
    assert_eq!(d.validate(), Err(Error::InvalidStrengthDescription));
    d.strengthenable = Some("早".repeat(201));
    assert_eq!(d.validate(), Err(Error::InvalidStrengthDescription));
    let legacy = serde_json::to_value(definition(1)).expect("legacy definition");
    assert!(legacy.get("strengthenable").is_none());
    assert_eq!(
        serde_json::from_value::<PolicyDefinition>(legacy)
            .expect("legacy decode")
            .strengthenable,
        None
    );
    let mut h = Harness::default();
    h.create(1);
    h.light(1, None, 0);
    h.settle(1, 0, SettlementDecision::Satisfied, &context(0, 20));
    let command = h.command(UserAction::Strengthen(object(1)));
    assert_eq!(
        decide(&h.state, &command, &context(0, 21)),
        Err(Error::NotStrengthenable)
    );
}

fn grouped(tolerance: u64) -> Harness {
    let mut h = Harness::default();
    h.create(1);
    h.create(2);
    h.user(
        UserAction::GroupCreate {
            definition: definition(10),
            members: vec![object(1), object(2)],
            tolerance,
            parent: None,
        },
        &context(0, 10),
    );
    h
}

#[test]
fn group_tolerance_boundary_and_extinguish_preserve_member_days() {
    let mut h = grouped(1);
    h.user(
        UserAction::Settle {
            policy: object(2),
            day: context(0, 0).logical_day,
            decision: SettlementDecision::Satisfied,
        },
        &context(0, 20),
    );
    let events = h.user(
        UserAction::Settle {
            policy: object(1),
            day: context(0, 0).logical_day,
            decision: SettlementDecision::Unsatisfied {
                action: UnmetAction::Keep,
            },
        },
        &context(0, 30),
    );
    assert!(matches!(events[0], Event::PolicyGroupMemberFailed { .. }));
    assert_eq!(
        h.state
            .group_result(&object(10), &context(0, 0).logical_day),
        Ok(SettlementResult::Satisfied)
    );
    h.user(
        UserAction::Settle {
            policy: object(10),
            day: context(0, 0).logical_day,
            decision: SettlementDecision::Satisfied,
        },
        &context(0, 40),
    );
    assert_eq!(
        h.state
            .policy(&object(10))
            .expect("valid group state")
            .internalized_days,
        1
    );
    h.user(
        UserAction::Settle {
            policy: object(2),
            day: context(1, 0).logical_day,
            decision: SettlementDecision::Unsatisfied {
                action: UnmetAction::Keep,
            },
        },
        &context(1, 20),
    );
    assert_eq!(
        h.state
            .group_result(&object(10), &context(1, 0).logical_day),
        Ok(SettlementResult::Unsatisfied)
    );
    assert_eq!(
        h.state
            .preview_extinguish(&object(10))
            .expect("valid group state")
            .policies,
        vec![object(10)]
    );
    h.user(
        UserAction::Settle {
            policy: object(10),
            day: context(1, 0).logical_day,
            decision: SettlementDecision::Unsatisfied {
                action: UnmetAction::Extinguish,
            },
        },
        &context(1, 40),
    );
    assert_eq!(
        h.state
            .policy(&object(10))
            .expect("valid group state")
            .status,
        PolicyStatus::Archived
    );
    assert_eq!(
        h.state
            .policy(&object(2))
            .expect("valid group state")
            .internalized_days,
        1
    );
    assert!(
        h.state
            .policy(&object(2))
            .expect("valid group state")
            .member_of
            .is_none()
    );
    assert_eq!(replay(&h.events).expect("valid group state"), h.state);
}

#[test]
fn group_relight_consumes_daily_join_and_failed_members_gain_no_days() {
    let mut h = grouped(0);
    assert_eq!(h.state.tree().len(), 1);
    assert!(h.state.library().is_empty());
    h.user(
        UserAction::Settle {
            policy: object(1),
            day: context(0, 0).logical_day,
            decision: SettlementDecision::Unsatisfied {
                action: UnmetAction::Keep,
            },
        },
        &context(0, 20),
    );
    let command = h.command(UserAction::GroupRelightMember {
        group: object(10),
        member: object(1),
    });
    assert_eq!(
        decide(&h.state, &command, &context(0, 30)),
        Err(Error::DailyLightLimit)
    );
    let command = h.command(UserAction::Settle {
        policy: object(1),
        day: context(1, 0).logical_day,
        decision: SettlementDecision::Satisfied,
    });
    assert_eq!(
        decide(&h.state, &command, &context(1, 20)),
        Err(Error::GroupMemberFailed)
    );
    h.user(
        UserAction::GroupRelightMember {
            group: object(10),
            member: object(1),
        },
        &context(1, 30),
    );
    assert!(
        h.state
            .lit_today(&context(1, 30))
            .expect("valid group state")
    );
    assert!(
        !h.state
            .policy(&object(1))
            .expect("valid group state")
            .failed
    );
    assert_eq!(replay(&h.events).expect("valid group state"), h.state);
}

#[test]
fn group_validates_members_and_tolerance() {
    let mut h = Harness::default();
    h.create(1);
    h.create(2);
    for (members, tolerance, expected) in [
        (vec![object(1)], 0, Error::InvalidGroupMembers),
        (vec![object(1), object(1)], 0, Error::InvalidGroupMembers),
        (vec![object(1), object(2)], 2, Error::InvalidGroupTolerance),
    ] {
        let command = h.command(UserAction::GroupCreate {
            definition: definition(10),
            members,
            tolerance,
            parent: None,
        });
        assert_eq!(decide(&h.state, &command, &context(0, 20)), Err(expected));
    }
}

#[test]
fn group_frozen_and_strengthened_members_keep_existing_protection() {
    let mut h = Harness::default();
    let mut policy = definition(1);
    policy.strengthenable = Some("每级提前十分钟".into());
    h.user(UserAction::Create(policy), &context(0, 0));
    h.create(2);
    h.user(
        UserAction::GroupCreate {
            definition: definition(10),
            members: vec![object(1), object(2)],
            tolerance: 0,
            parent: None,
        },
        &context(0, 10),
    );
    h.user(
        UserAction::Settle {
            policy: object(1),
            day: context(0, 0).logical_day,
            decision: SettlementDecision::Satisfied,
        },
        &context(0, 20),
    );
    h.user(UserAction::Strengthen(object(1)), &context(1, 10));
    h.user(
        UserAction::Freeze {
            policy: object(2),
            from: context(1, 0).logical_day.date.to_string(),
            until: context(1, 0).logical_day.date.to_string(),
            reason: "出差".into(),
        },
        &context(1, 20),
    );
    let events = h.user(
        UserAction::Settle {
            policy: object(1),
            day: context(1, 0).logical_day,
            decision: SettlementDecision::Unsatisfied {
                action: UnmetAction::Keep,
            },
        },
        &context(1, 30),
    );
    assert!(matches!(events[0], Event::PolicyStrengthReset { .. }));
    assert!(
        !h.state
            .policy(&object(1))
            .expect("valid group state")
            .failed
    );
    assert_eq!(
        h.state
            .group_result(&object(10), &context(1, 0).logical_day),
        Ok(SettlementResult::Satisfied)
    );
    assert_eq!(replay(&h.events).expect("valid group state"), h.state);
}

#[test]
fn group_keeps_children_at_tolerance_and_archives_on_subtree_extinguish() {
    let mut h = grouped(1);
    h.create(3);
    h.light(3, Some(10), 1);
    h.user(
        UserAction::Settle {
            policy: object(1),
            day: context(1, 0).logical_day,
            decision: SettlementDecision::Unsatisfied {
                action: UnmetAction::Keep,
            },
        },
        &context(1, 20),
    );
    assert!(matches!(
        h.state.policy(&object(3)).expect("child").placement,
        Placement::Lit { .. }
    ));
    assert_eq!(
        h.state
            .preview_extinguish(&object(10))
            .expect("preview")
            .policies,
        vec![object(10), object(3)]
    );
    let preview = h.state.preview_extinguish(&object(10)).expect("preview");
    h.user(UserAction::Extinguish(preview), &context(1, 30));
    for id in [1, 2, 3] {
        assert_eq!(
            h.state
                .policy(&object(id))
                .expect("returned policy")
                .placement,
            Placement::Library
        );
    }
    assert_eq!(replay(&h.events).expect("replay"), h.state);
}

#[test]
fn relighting_does_not_allow_backfilling_failed_days() {
    let mut h = grouped(1);
    h.user(
        UserAction::Settle {
            policy: object(1),
            day: context(0, 0).logical_day,
            decision: SettlementDecision::Unsatisfied {
                action: UnmetAction::Keep,
            },
        },
        &context(0, 20),
    );
    h.user(
        UserAction::GroupRelightMember {
            group: object(10),
            member: object(1),
        },
        &context(2, 20),
    );
    let command = h.command(UserAction::Settle {
        policy: object(1),
        day: context(1, 0).logical_day,
        decision: SettlementDecision::Satisfied,
    });
    assert_eq!(
        decide(&h.state, &command, &context(2, 30)),
        Err(Error::GroupMemberFailed)
    );
    h.user(
        UserAction::Settle {
            policy: object(1),
            day: context(2, 0).logical_day,
            decision: SettlementDecision::Satisfied,
        },
        &context(2, 40),
    );
    assert_eq!(h.state.internalized_days(&object(1)), Ok(1));
    assert_eq!(replay(&h.events).expect("replay"), h.state);
}
