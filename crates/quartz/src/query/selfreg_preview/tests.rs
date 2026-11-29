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
        response: wire::FocusPreviewAllowResponse {
            token: wire::SelfregPreviewToken("token".to_owned()),
            version: wire::SelfregVersion(1),
            generation: wire::ChainGeneration(0),
            text: "Allowed".to_owned(),
            scope: wire::PrecedentScope::Application,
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
fn run(fixture: &mut QueryFixture, input: Input) -> wire::FocusPreviewAllowResponse {
    let mut reader = fixture.store.take_query_reader();
    let mut job = Job::start(&mut reader, input).expect("start");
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
    assert!(
        response
            .samples
            .iter()
            .all(|sample| matches!(sample.evidence, wire::SelfregEvidenceView::Facts { .. }))
    );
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
