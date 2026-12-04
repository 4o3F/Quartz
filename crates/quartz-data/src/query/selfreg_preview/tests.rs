use super::*;
use crate::store::query::test_support::{QueryFixture, WebIntervalEnd};
use std::sync::atomic::AtomicBool;

fn input(
    fixture: &mut QueryFixture,
    conditions: Vec<rules::Condition>,
    windows: Vec<TaskWindow>,
) -> Input {
    Input {
        rule: Some(Rule {
            id: "candidate".to_owned(),
            label: Some("Candidate".to_owned()),
            priority: 500,
            builtin: None,
            body: RuleBody::Precedent {
                caps: None,
                mode: rules::MatchMode::All,
                when: conditions,
            },
        }),
        rules: fixture.rules(),
        range: QueryRange {
            start: fixture.start,
            end: fixture.start + 30 * 86_400_000,
        },
        windows,
        ready: Arc::new(AtomicBool::new(false)),
        response: wire::selfreg::FocusPreviewAllowResponse {
            token: wire::selfreg::SelfregPreviewToken("token".to_owned()),
            version: wire::selfreg::SelfregVersion(1),
            generation: wire::selfreg::ChainGeneration(0),
            text: "Allowed".to_owned(),
            scope: wire::selfreg::PrecedentScope::Application,
            days: 30,
            matched_duration_ms: 0,
            capped_duration_ms: 0,
            matched_tasks: 0,
            matched_segments: 0,
            missing_facts: 0,
            applications: vec![],
            domains: vec![],
            application_summaries: vec![],
            domain_summaries: vec![],
            samples: vec![],
            truncated: false,
        },
    }
}
fn run(fixture: &mut QueryFixture, input: Input) -> wire::selfreg::FocusPreviewAllowResponse {
    let mut reader = fixture.store.take_query_reader();
    let mut job =
        Job::start(crate::store::test_support::QUERY_LIMITS, &mut reader, input).expect("start");
    let mut steps = 0;
    let result = loop {
        steps += 1;
        assert!(steps < 10_000);
        if let Some(response) = job.advance().expect("batch") {
            break response;
        }
    };
    assert!(steps > 1);
    fixture
        .store
        .return_query_reader(job.finish().expect("finish"));
    result
}
fn condition(field: Field, op: Operator, value: &str) -> rules::Condition {
    rules::Condition {
        field,
        op,
        value: value.to_owned(),
        case: rules::CaseSensitivity::Folded,
        negate: false,
    }
}
fn install_website_classification(fixture: &mut QueryFixture) {
    let now = quartz_domain::capture::UtcInstant::try_from(0).expect("UTC");
    let mut registry =
        crate::rules::registry::RegistryShell::open(&mut fixture.store, now).expect("registry");
    registry.run(&mut fixture.store, now, rules::registry::RegistryCommand::Apply {
        key: "user.website".parse().expect("key"), file: "website.toml".into(), base_version: 0,
        text: "format='quartz-rules/1'\n[set]\nkey='user.website'\nkind='classification'\nname='Website'\n[[rule]]\nid='allowed'\nlabel='Allowed site'\ncategory='builtin:learning'\nwhen=[{field='web.domain',op='domain_suffix',value='allowed.example'}]\n".into(),
    }).expect("website classification");
}
#[test]
fn preview_clips_to_task_windows_and_never_returns_titles() {
    let mut fixture = QueryFixture::new(8);
    let start = fixture.start;
    let windows = vec![
        TaskWindow {
            start: start + 1000,
            end: start + 3000,
            task: "first".to_owned(),
        },
        TaskWindow {
            start: start + 5000,
            end: start + 6000,
            task: "second".to_owned(),
        },
    ];
    let prepared = input(
        &mut fixture,
        vec![condition(Field::ExeName, Operator::Regex, ".*")],
        windows,
    );
    let response = run(&mut fixture, prepared);
    assert_eq!(response.matched_duration_ms, 3000);
    assert_eq!(response.matched_tasks, 2);
    assert!(response.matched_segments >= 2);
    assert!(
        response
            .application_summaries
            .iter()
            .all(|e| !e.explicitly_mentioned)
    );
    assert!(
        !serde_json::to_string(&response)
            .expect("response")
            .contains("private title fixture")
    );
    assert!(response.samples.iter().all(|sample| matches!(
        sample.evidence,
        wire::selfreg::SelfregEvidenceView::Facts { .. }
    )));
}
#[test]
fn domain_conditions_use_linked_web_pieces_and_mark_unmentioned_applications() {
    let mut fixture = QueryFixture::new(4);
    let start = fixture.start;
    fixture.insert_web_interval(
        1,
        1,
        0,
        WebIntervalEnd::Closed(500),
        Some("allowed.example"),
    );
    fixture.insert_web_interval(
        1,
        1,
        500,
        WebIntervalEnd::Closed(1000),
        Some("other.example"),
    );
    let prepared = input(
        &mut fixture,
        vec![condition(
            Field::Domain,
            Operator::DomainSuffix,
            "allowed.example",
        )],
        vec![TaskWindow {
            start,
            end: start + 4000,
            task: "task".to_owned(),
        }],
    );
    let response = run(&mut fixture, prepared);
    assert_eq!(response.matched_duration_ms, 500);
    assert_eq!(response.domains, vec!["allowed.example"]);
    assert!(response.domain_summaries[0].explicitly_mentioned);
    assert!(
        response
            .application_summaries
            .iter()
            .all(|e| !e.explicitly_mentioned)
    );
    install_website_classification(&mut fixture);
    let conditions = vec![condition(
        Field::Category,
        Operator::Equals,
        &quartz_domain::categories::builtin_uuid(
            quartz_domain::categories::BuiltinCategory::Learning,
        )
        .0,
    )];
    let prepared = input(
        &mut fixture,
        conditions.clone(),
        vec![TaskWindow {
            start: start + 100,
            end: start + 900,
            task: "task".into(),
        }],
    );
    let response = run(&mut fixture, prepared);
    assert_eq!(response.matched_duration_ms, 400);
    assert_eq!(response.domains, vec!["allowed.example"]);
    assert!(!response.domain_summaries[0].explicitly_mentioned);
    fixture.annotate(
        1,
        wire::annotations::AnnotationKind::CategoryOverride,
        200,
        400,
        Some(wire::BuiltinCategory::Entertainment),
    );
    let prepared = input(
        &mut fixture,
        conditions,
        vec![TaskWindow {
            start: start + 100,
            end: start + 900,
            task: "task".into(),
        }],
    );
    assert_eq!(run(&mut fixture, prepared).matched_duration_ms, 200);
}
#[test]
fn deleted_or_private_facts_are_counted_as_missing() {
    let mut fixture = QueryFixture::new(4);
    fixture.delete_policy_fact(2);
    let start = fixture.start;
    let prepared = input(
        &mut fixture,
        vec![condition(Field::ExeName, Operator::Regex, ".*")],
        vec![TaskWindow {
            start,
            end: start + 4000,
            task: "task".to_owned(),
        }],
    );
    let response = run(&mut fixture, prepared);
    assert_eq!(response.matched_duration_ms, 3000);
    assert!(response.missing_facts > 0);
}

#[test]
fn application_identity_conditions_are_explicit_in_entity_summaries() {
    let mut fixture = QueryFixture::new(4);
    let start = fixture.start;
    let prepared = input(
        &mut fixture,
        vec![condition(
            Field::IdentityKey,
            Operator::Equals,
            "exe:c:/fixture/app-1.exe",
        )],
        vec![TaskWindow {
            start,
            end: start + 4000,
            task: "task".to_owned(),
        }],
    );
    let response = run(&mut fixture, prepared);
    assert_eq!(response.matched_duration_ms, 1000);
    assert_eq!(response.application_summaries[0].name, "app-1.exe");
    assert!(response.application_summaries[0].explicitly_mentioned);
}

#[test]
fn continuous_cumulative_and_combined_caps_clip_each_task_independently() {
    for (continuous, cumulative, expected) in [
        (Some(1500), None, 3000),
        (None, Some(2000), 4000),
        (Some(2500), Some(1000), 2000),
    ] {
        let mut fixture = QueryFixture::new(8);
        let start = fixture.start;
        let mut prepared = input(
            &mut fixture,
            vec![condition(Field::ExeName, Operator::Regex, ".*")],
            vec![
                TaskWindow {
                    start,
                    end: start + 4000,
                    task: "first".into(),
                },
                TaskWindow {
                    start: start + 4000,
                    end: start + 8000,
                    task: "second".into(),
                },
            ],
        );
        if let RuleBody::Precedent { caps, .. } = &mut prepared.rule.as_mut().expect("rule").body {
            *caps = Some(rules::PrecedentCaps {
                continuous_ms: continuous.and_then(std::num::NonZeroU64::new),
                cumulative_ms: cumulative.and_then(std::num::NonZeroU64::new),
            });
        }
        let result = run(&mut fixture, prepared);
        assert_eq!(result.matched_duration_ms, expected);
        assert_eq!(result.capped_duration_ms, 8000 - expected);
        assert_eq!(result.matched_tasks, 2);
        assert_eq!(
            result.samples.iter().map(|s| s.duration_ms).sum::<u64>(),
            expected
        );
    }
}

#[test]
fn caps_resume_continuous_budget_after_a_nonmatching_piece_but_retain_total() {
    let mut fixture = QueryFixture::new(6);
    let start = fixture.start;
    let mut prepared = input(
        &mut fixture,
        vec![condition(
            Field::ExeName,
            Operator::Regex,
            "app-[1245]\\.exe",
        )],
        vec![TaskWindow {
            start,
            end: start + 6000,
            task: "one".into(),
        }],
    );
    if let RuleBody::Precedent { caps, .. } = &mut prepared.rule.as_mut().expect("rule").body {
        *caps = Some(rules::PrecedentCaps {
            continuous_ms: std::num::NonZeroU64::new(1500),
            cumulative_ms: std::num::NonZeroU64::new(3000),
        });
    }
    let result = run(&mut fixture, prepared);
    assert_eq!(result.matched_duration_ms, 2500);
    assert_eq!(result.capped_duration_ms, 1500);
}

#[test]
fn preview_counts_session_usage_before_the_visible_preview_start() {
    let mut fixture = QueryFixture::new(8);
    let start = fixture.start;
    let mut prepared = input(
        &mut fixture,
        vec![condition(Field::ExeName, Operator::Regex, ".*")],
        vec![TaskWindow {
            start,
            end: start + 8000,
            task: "one".into(),
        }],
    );
    prepared.range.start = start + 4000;
    if let RuleBody::Precedent { caps, .. } = &mut prepared.rule.as_mut().expect("rule").body {
        *caps = Some(rules::PrecedentCaps {
            continuous_ms: None,
            cumulative_ms: std::num::NonZeroU64::new(5000),
        });
    }
    let result = run(&mut fixture, prepared);
    assert_eq!(result.matched_duration_ms, 1000);
    assert_eq!(result.capped_duration_ms, 3000);
}

#[test]
fn adjacent_web_pieces_preserve_caps_task_windows_and_visible_range() {
    for (continuous, cumulative, visible, expected, capped) in [
        (Some(500), None, 0, 500, 300),
        (None, Some(700), 0, 700, 100),
        (Some(500), Some(700), 0, 500, 300),
        (None, Some(700), 600, 200, 100),
        (Some(500), None, 600, 0, 300),
    ] {
        for split in [false, true] {
            let mut fixture = QueryFixture::new(1);
            let start = fixture.start;
            let pieces = if split {
                vec![(0, 400), (400, 800), (800, 1_000)]
            } else {
                vec![(0, 1_000)]
            };
            for (a, b) in pieces {
                fixture.insert_web_interval(
                    1,
                    1,
                    a,
                    WebIntervalEnd::Closed(b),
                    Some("allowed.example"),
                );
            }
            let mut prepared = input(
                &mut fixture,
                vec![condition(
                    Field::Domain,
                    Operator::DomainSuffix,
                    "allowed.example",
                )],
                vec![TaskWindow {
                    start: start + 100,
                    end: start + 900,
                    task: "one".into(),
                }],
            );
            prepared.range.start = start + visible;
            if let RuleBody::Precedent { caps, .. } =
                &mut prepared.rule.as_mut().expect("rule").body
            {
                *caps = Some(rules::PrecedentCaps {
                    continuous_ms: continuous.and_then(std::num::NonZeroU64::new),
                    cumulative_ms: cumulative.and_then(std::num::NonZeroU64::new),
                });
            }
            let result = run(&mut fixture, prepared);
            assert_eq!(result.matched_duration_ms, expected);
            assert_eq!(result.capped_duration_ms, capped);
            assert_eq!(
                result
                    .samples
                    .iter()
                    .map(|sample| sample.duration_ms)
                    .sum::<u64>(),
                expected
            );
        }
    }
}

#[test]
fn conflicting_missing_and_special_web_pieces_have_no_domain_match() {
    for kind in ["conflict", "gap", "special", "missing"] {
        let mut fixture = QueryFixture::new(1);
        let start = fixture.start;
        match kind {
            "conflict" => {
                fixture.insert_web_interval(
                    1,
                    1,
                    0,
                    WebIntervalEnd::Closed(1_000),
                    Some("allowed.example"),
                );
                fixture.insert_web_interval(
                    1,
                    1,
                    400,
                    WebIntervalEnd::Closed(600),
                    Some("allowed.example"),
                );
            }
            "gap" => {
                fixture.insert_web_interval(
                    1,
                    1,
                    0,
                    WebIntervalEnd::Closed(400),
                    Some("allowed.example"),
                );
                fixture.insert_web_interval(
                    1,
                    1,
                    600,
                    WebIntervalEnd::Closed(1_000),
                    Some("allowed.example"),
                );
            }
            "special" => fixture.insert_web_interval(
                1,
                1,
                0,
                WebIntervalEnd::Closed(1_000),
                Some("(internal)"),
            ),
            _ => {}
        }
        let prepared = input(
            &mut fixture,
            vec![condition(
                Field::Domain,
                Operator::DomainSuffix,
                "allowed.example",
            )],
            vec![TaskWindow {
                start,
                end: start + 1_000,
                task: "one".into(),
            }],
        );
        let response = run(&mut fixture, prepared);
        assert_eq!(
            response.matched_duration_ms,
            if matches!(kind, "conflict" | "gap") {
                800
            } else {
                0
            }
        );
        assert!(response.missing_facts > 0);
        assert!(
            response
                .domains
                .iter()
                .all(|domain| domain == "allowed.example")
        );
    }
}

#[test]
fn focus_preview_rejects_output_exceeding_the_supplied_budget() {
    let mut fixture = QueryFixture::new(0);
    let mut input = input(&mut fixture, Vec::new(), Vec::new());
    input.rule = None;
    input.range.end = input.range.start + 1000;
    let mut limits = crate::store::test_support::QUERY_LIMITS;
    limits.max_response_bytes = 1;
    let mut reader = fixture.store.take_query_reader();
    let mut job = Job::start(limits, &mut reader, input).expect("preview start");
    let error = loop {
        match job.advance() {
            Ok(None) => {}
            Ok(Some(_)) => panic!("oversized preview was accepted"),
            Err(error) => break error,
        }
    };
    fixture
        .store
        .return_query_reader(job.finish().expect("preview reader"));
    assert!(matches!(error, RunQueryError::PageTooLarge));
}
