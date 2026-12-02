use super::super::input::InputRow;
use super::*;
use quartz_domain::{
    facts::{
        ApplicationId, ApplicationRef, Availability, CaptureLevel, ClockSegment, ClockSegmentId,
        FactId, FactSpan, Foreground, ForegroundContent, ForegroundKind, TitleId,
    },
    rules::{
        Enablement, InstalledSet, ParseContext, RuleOrigin, RuleSet,
        registry::{RegistryState, RuleRegistry, RuleSetDeletion, RuleSetState, RuleSetVersion},
    },
};

const CATEGORY: &str = "00000000-0000-0000-0000-000000000099";
fn object(n: u64) -> ObjectId {
    format!("00000000-0000-0000-0000-{n:012x}")
        .parse()
        .expect("object")
}
fn utc(value: &str) -> i64 {
    value
        .parse::<jiff::Timestamp>()
        .expect("timestamp")
        .as_millisecond()
}
fn day(offset: u8) -> Day {
    let start = utc(&format!("2025-01-02T{offset:02}:00:00Z"));
    Day::new(
        LogicalDay {
            date: "2025-01-02".to_owned(),
            start: UtcMillis::new(start),
            end: UtcMillis::new(start + 86_400_000),
        },
        TimeZone::UTC,
    )
    .expect("day")
}
fn clock(day: &Day) -> InputRow {
    InputRow::Clock(ClockSegment {
        id: ClockSegmentId(1),
        start_utc_ms: day.range.start,
        end_utc_ms: day.range.end,
        start_mono_ms: 0,
        end_mono_ms: day.range.end - day.range.start,
    })
}
fn span(id: i64, start: i64, end: i64, day: &Day) -> FactSpan {
    FactSpan {
        id: FactId(id),
        segment: ClockSegmentId(1),
        start_utc_ms: start,
        end_utc_ms: end,
        start_mono_ms: start - day.range.start,
        end_mono_ms: end - day.range.start,
    }
}
fn active(id: i64, start: i64, end: i64, day: &Day) -> InputRow {
    InputRow::Foreground(Foreground::new(
        span(id, start, end, day),
        ForegroundKind::Window,
        CaptureLevel::Full,
        ForegroundContent {
            app: Some(Arc::new(ApplicationRef {
                id: ApplicationId(1),
                identity_key: "exe:editor.exe".to_owned(),
                exe_name: Some("editor.exe".to_owned()),
                display_name: "Editor".to_owned(),
                aumid: None,
            })),
            title: Some("SECRET TITLE".to_owned()),
            title_id: Some(TitleId(1)),
            ..Default::default()
        },
    ))
}
fn inactive(id: i64, start: i64, end: i64, day: &Day) -> InputRow {
    InputRow::Foreground(Foreground::new(
        span(id, start, end, day),
        ForegroundKind::NoForeground,
        CaptureLevel::Full,
        ForegroundContent::default(),
    ))
}
fn snapshot(predicate: &str, condition: &str) -> Arc<RuleSnapshot> {
    let mut state = RegistryState::default();
    state.references.insert_category(CATEGORY, None, None);
    let condition = if condition.is_empty() && !predicate.contains("active_time") {
        "when=[{field='activity',op='equals',value='active'}]"
    } else {
        condition
    };
    let text = format!(
        "format='quartz-rules/1'\n[set]\nkey='user.check'\nkind='policy_check'\nname='Check'\n[[rule]]\nid='one'\nlabel='Check'\npredicate={predicate}\n{condition}\n"
    );
    let classification = format!(
        "format='quartz-rules/1'\n[set]\nkey='user.classification'\nkind='classification'\nname='Class'\n[[rule]]\nid='one'\nlabel='Class'\ncategory='{CATEGORY}'\nwhen=[{{field='app.exe_name',op='equals',value='editor.exe'}}]\n"
    );
    for text in [&text, &classification] {
        let set = RuleSet::parse(
            "policy.toml",
            text,
            ParseContext {
                origin: RuleOrigin::User,
                references: &state.references,
            },
        )
        .expect("rules");
        let version = RuleSetVersion {
            version: 1,
            content: set.content.clone(),
            header: Some(set.header.clone()),
            parent_version: None,
            note: None,
            created_utc_ms: Some(0),
        };
        state.sets.insert(
            set.header.key.parse().expect("key"),
            RuleSetState {
                current: InstalledSet {
                    set,
                    version: 1,
                    enabled: Enablement::Enabled,
                    sibling_order: 0,
                },
                origin: RuleOrigin::User,
                builtin_revision: None,
                deletion: RuleSetDeletion::Active,
                versions: std::collections::BTreeMap::from([(1, version)]),
            },
        );
    }
    RuleRegistry::from_state(state)
        .expect("registry")
        .snapshots()
        .load()
}
fn request() -> PolicyCheck {
    PolicyCheck {
        policy: object(1),
        configuration_version: 1,
        check: PolicyCheckRef {
            full_name: "user.check/one".to_owned(),
            version: 1,
        },
    }
}
fn categories() -> Vec<quartz_domain::categories::Category> {
    use quartz_domain::categories::*;
    vec![Category {
        id: CategoryId(1),
        uuid: CategoryUuid(CATEGORY.to_owned()),
        builtin_key: None,
        name: Some("Focus".to_owned()),
        color: "cat.1".parse().expect("color"),
        tendency: CategoryTendency::Focus,
    }]
}
fn evaluate(day: &Day, rows: Vec<InputRow>, rules: Arc<RuleSnapshot>) -> Suggestion {
    let mut pipeline = Pipeline::new(day.range, Classifier::new(rules.clone(), categories()));
    for row in rows {
        pipeline.ingest(row).expect("input");
    }
    pipeline.finish_input();
    while !pipeline.advance() {}
    let derived = pipeline.into_segments();
    let first = derived
        .segments
        .iter()
        .filter(|segment| segment.activity.is_active())
        .map(|segment| segment.span.start_utc_ms)
        .min();
    let unknown = derived
        .segments
        .iter()
        .filter_map(|segment| {
            uncertainty(segment).map(|reason| (segment.span.start_utc_ms, reason))
        })
        .min_by_key(|(at, _)| *at);
    let request = request();
    let specification = compile(&request.check, &rules).expect("compile check");
    let mut check = Accumulator::new(request, day, specification, first, unknown).expect("check");
    for segment in &derived.segments {
        check.push(segment, &derived.facts).expect("push");
    }
    check.finish(day)
}
fn covered(day: &Day, start: i64, end: i64) -> Vec<InputRow> {
    let mut rows = vec![clock(day)];
    if start > day.range.start {
        rows.push(inactive(1, day.range.start, start, day));
    }
    rows.push(active(2, start, end, day));
    if end < day.range.end {
        rows.push(inactive(3, end, day.range.end, day));
    }
    rows
}
fn fields() -> &'static str {
    "when=[{field='app.exe_name',op='equals',value='editor.exe'}]"
}
fn category() -> String {
    format!("when=[{{field='category',op='equals',value='{CATEGORY}'}}]")
}

#[test]
fn duration_limit_includes_exact_limit_and_excludes_window_end() {
    let day = day(0);
    let start = day.range.start;
    for condition in [fields().to_owned(), category()] {
        for limit in [60_000, 59_999] {
            let rule = snapshot(
                &format!(
                    "{{kind='duration_limit',start='00:00',end='00:01',max_duration_ms={limit}}}"
                ),
                &condition,
            );
            let result = evaluate(&day, covered(&day, start, start + 120_000), rule);
            assert_eq!(result.evidence.duration_ms, 60_000);
            assert_eq!(
                result.result,
                if limit == 60_000 {
                    SettlementResult::Satisfied
                } else {
                    SettlementResult::Unsatisfied
                }
            );
            assert_eq!(
                (result.evidence.first_fact, result.evidence.last_fact),
                (Some(2), Some(2))
            );
            assert!(
                !serde_json::to_string(&result)
                    .expect("evidence")
                    .contains("SECRET TITLE")
            );
        }
    }
}

#[test]
fn duration_windows_cross_midnight_and_the_logical_day_cut() {
    let day = day(4);
    let start = utc("2025-01-02T23:30:00Z");
    let end = utc("2025-01-03T00:30:00Z");
    let result = evaluate(
        &day,
        covered(&day, start, end),
        snapshot(
            "{kind='duration_limit',start='23:00',end='01:00',max_duration_ms=3600000}",
            fields(),
        ),
    );
    assert_eq!(result.result, SettlementResult::Satisfied);
    assert_eq!(result.evidence.duration_ms, 3_600_000);
    let rows = vec![clock(&day), active(1, day.range.start, day.range.end, &day)];
    let result = evaluate(
        &day,
        rows,
        snapshot(
            "{kind='duration_limit',start='02:00',end='06:00',max_duration_ms=14400000}",
            fields(),
        ),
    );
    assert_eq!(result.evidence.duration_ms, 14_400_000);
    assert_eq!(result.result, SettlementResult::Satisfied);
}

#[test]
fn first_active_anchor_uses_an_unfiltered_first_activity_and_half_open_window() {
    let day = day(4);
    let start = utc("2025-01-02T23:30:00Z");
    let end = start + 60_000;
    for condition in [fields().to_owned(), category()] {
        let rule = snapshot(
            "{kind='anchor_absence',anchor='first_active',within_minutes=60}",
            &condition,
        );
        let result = evaluate(&day, covered(&day, start, end), rule);
        assert_eq!(result.result, SettlementResult::Unsatisfied);
        assert_eq!(result.evidence.duration_ms, 60_000);
    }
    let rule = snapshot(
        "{kind='anchor_absence',anchor='first_active',within_minutes=1}",
        "when=[{field='title.raw',op='equals',value='later'}]",
    );
    for (offset, expected) in [
        (60_000, SettlementResult::Satisfied),
        (59_999, SettlementResult::Unsatisfied),
    ] {
        let mut later = active(4, start + offset, start + 61_000, &day);
        if let InputRow::Foreground(row) = &mut later {
            let content = ForegroundContent {
                title: Some("later".to_owned()),
                ..Default::default()
            };
            *row = Foreground::new(
                row.span.clone(),
                row.kind.clone(),
                CaptureLevel::Full,
                content,
            );
        }
        let rows = vec![
            clock(&day),
            inactive(1, day.range.start, start, &day),
            active(2, start, start + 1_000, &day),
            inactive(3, start + 1_000, start + offset, &day),
            later,
            inactive(5, start + 61_000, day.range.end, &day),
        ];
        assert_eq!(evaluate(&day, rows, rule.clone()).result, expected);
    }
}

#[test]
fn active_edges_use_strict_boundaries_and_logical_offset() {
    let day = day(4);
    let start = utc("2025-01-03T00:30:00Z");
    let end = utc("2025-01-03T01:00:00Z");
    for condition in [fields().to_owned(), category()] {
        for (edge, time, comparison, expected) in [
            ("first", "00:30", "before", SettlementResult::Unsatisfied),
            ("first", "00:30", "after", SettlementResult::Unsatisfied),
            ("first", "00:31", "before", SettlementResult::Satisfied),
            ("last", "01:00", "before", SettlementResult::Unsatisfied),
            ("last", "00:59", "after", SettlementResult::Satisfied),
        ] {
            let predicate = format!(
                "{{kind='active_time',edge='{edge}',comparison='{comparison}',time='{time}'}}"
            );
            assert_eq!(
                evaluate(
                    &day,
                    covered(&day, start, end),
                    snapshot(&predicate, &condition)
                )
                .result,
                expected
            );
        }
    }
}

#[test]
fn every_predicate_is_unknown_for_gaps_stopped_capture_and_deleted_facts() {
    let day = day(0);
    let start = day.range.start;
    for predicate in [
        "{kind='duration_limit',start='00:00',end='00:01',max_duration_ms=60000}",
        "{kind='anchor_absence',anchor='first_active',within_minutes=1}",
        "{kind='active_time',edge='last',comparison='before',time='01:00'}",
    ] {
        let rules = snapshot(predicate, fields());
        let missing = vec![
            clock(&day),
            active(1, start + 1_000, start + 60_000, &day),
            inactive(2, start + 60_000, day.range.end, &day),
        ];
        assert_eq!(
            evaluate(&day, missing, rules.clone()).result,
            SettlementResult::Pending
        );
        let mut stopped = covered(&day, start, start + 60_000);
        stopped.push(InputRow::Availability {
            span: span(4, start + 10_000, start + 20_000, &day),
            state: Availability::Stopped(quartz_domain::capture::StopReason::Paused),
        });
        assert_eq!(
            evaluate(&day, stopped, rules.clone()).result,
            SettlementResult::Pending
        );
        let mut gap = covered(&day, start, start + 60_000);
        gap.push(InputRow::Gap {
            span: span(4, start + 10_000, start + 20_000, &day),
            reason: quartz_domain::capture::GapReason::EventOverload,
        });
        assert_eq!(evaluate(&day, gap, rules).result, SettlementResult::Pending);
    }
}

#[test]
fn missing_rule_anchor_and_hidden_condition_never_become_satisfied() {
    let day = day(0);
    let start = day.range.start;
    let rules = snapshot(
        "{kind='anchor_absence',anchor='wake',within_minutes=1}",
        fields(),
    );
    assert_eq!(
        evaluate(&day, covered(&day, start, start + 60_000), rules).unknown,
        vec![UnknownReason::MissingAnchor]
    );
    let rules = snapshot(
        "{kind='duration_limit',start='00:00',end='00:01',max_duration_ms=60000}",
        "when=[{field='doc.profile',op='equals',value='missing'}]",
    );
    assert_eq!(
        evaluate(&day, covered(&day, start, start + 60_000), rules).result,
        SettlementResult::Pending
    );
}

fn fixture_day(
    fixture: &crate::store::query::test_support::QueryFixture,
) -> (LogicalDay, TimeZone) {
    let zone = TimeZone::try_system().expect("zone");
    let start = jiff::Timestamp::from_millisecond(fixture.start)
        .expect("start")
        .to_zoned_datetime(zone.clone());
    let end = start
        .date()
        .tomorrow()
        .expect("tomorrow")
        .to_datetime(start.time())
        .to_zoned_datetime(zone.clone())
        .expect("day end")
        .timestamp()
        .as_millisecond();
    (
        LogicalDay {
            date: start.date().to_string(),
            start: UtcMillis::new(fixture.start),
            end: UtcMillis::new(end),
        },
        zone,
    )
}
fn run_job(
    fixture: &mut crate::store::query::test_support::QueryFixture,
    rules: Arc<RuleSnapshot>,
) -> Vec<Suggestion> {
    run_job_requests(fixture, rules, vec![request()])
}
fn run_job_requests(
    fixture: &mut crate::store::query::test_support::QueryFixture,
    rules: Arc<RuleSnapshot>,
    requests: Vec<PolicyCheck>,
) -> Vec<Suggestion> {
    let (day, zone) = fixture_day(fixture);
    let mut reader = fixture.store.take_query_reader();
    let mut job = PolicyCheckJob::start(&mut reader, day, zone, rules, requests).expect("start");
    let mut turns = 0;
    let results = loop {
        turns += 1;
        if let Some(results) = job.advance().expect("advance") {
            break results;
        }
    };
    assert!(turns > 3);
    fixture
        .store
        .return_query_reader(job.finish().expect("finish"));
    results
}

#[test]
fn resumable_snapshot_evaluation_detects_deleted_facts_for_all_predicates() {
    use crate::store::query::test_support::QueryFixture;
    for predicate in [
        "{kind='duration_limit',start='00:00',end='23:59',max_duration_ms=2000}",
        "{kind='anchor_absence',anchor='first_active',within_minutes=1}",
        "{kind='active_time',edge='last',comparison='before',time='23:59'}",
    ] {
        let mut fixture = QueryFixture::new(2);
        fixture.fill_policy_inactive_tail();
        let rules = snapshot(predicate, "");
        assert_ne!(
            run_job(&mut fixture, rules.clone())[0].result,
            SettlementResult::Pending
        );
        fixture.delete_policy_fact(1);
        assert_eq!(
            run_job(&mut fixture, rules)[0].result,
            SettlementResult::Pending
        );
    }
}

#[test]
fn wal_snapshot_is_retained_while_writes_run_between_turns() {
    let mut fixture = crate::store::query::test_support::QueryFixture::new(2);
    fixture.fill_policy_inactive_tail();
    let (day, zone) = fixture_day(&fixture);
    let mut reader = fixture.store.take_query_reader();
    let rules = snapshot(
        "{kind='duration_limit',start='00:00',end='23:59',max_duration_ms=2000}",
        "",
    );
    let mut job =
        PolicyCheckJob::start(&mut reader, day, zone, rules, vec![request()]).expect("start");
    assert!(job.advance().expect("first bounded read").is_none());
    fixture.delete_policy_fact(1);
    let result = loop {
        if let Some(results) = job.advance().expect("advance") {
            break results;
        }
    };
    assert_eq!(result[0].result, SettlementResult::Satisfied);
    fixture
        .store
        .return_query_reader(job.finish().expect("finish"));
}

#[test]
fn service_evaluates_automatic_modes_without_confirming_or_extinguishing() {
    use crate::core::app::selfreg::{Command, Request, Selfreg};
    use quartz_protocols::{rsip, signal::RequestId};
    let mut fixture = crate::store::query::test_support::QueryFixture::new(2);
    fixture.fill_policy_inactive_tail();
    fixture
        .store
        .set_selfreg_enabled(crate::store::selfreg::Enablement::Enabled)
        .expect("enable");
    let mut registry = crate::rules::registry::RegistryShell::open(
        &mut fixture.store,
        quartz_domain::capture::UtcInstant::try_from(0).expect("clock"),
    )
    .expect("registry");
    let mut service = fixture
        .store
        .with_selfreg_writer(Selfreg::load)
        .expect("load");
    let (day, zone) = fixture_day(&fixture);
    let mut n = 100;
    for (index, evaluation) in [
        rsip::EvaluationMode::Manual,
        rsip::EvaluationMode::Automatic {
            check: request().check,
        },
        rsip::EvaluationMode::AutomaticSuggestion {
            check: request().check,
        },
    ]
    .into_iter()
    .enumerate()
    {
        let offset = i64::try_from(index).expect("index") - 2;
        let date = day
            .date
            .parse::<Date>()
            .expect("date")
            .checked_add(jiff::Span::new().days(offset))
            .expect("date offset");
        let start = date
            .at(0, 0, 0, 0)
            .to_zoned_datetime(zone.clone())
            .expect("start")
            .timestamp()
            .as_millisecond();
        let end = date
            .tomorrow()
            .expect("tomorrow")
            .at(0, 0, 0, 0)
            .to_zoned_datetime(zone.clone())
            .expect("end")
            .timestamp()
            .as_millisecond();
        let context = quartz_protocols::ctdp::Context {
            at: UtcMillis::new(start),
            logical_day: quartz_protocols::ctdp::LogicalDay {
                date: date.to_string(),
                start: UtcMillis::new(start),
                end: UtcMillis::new(end),
            },
        };
        let id = object(index as u64 + 1);
        for action in [
            rsip::UserAction::Create(rsip::PolicyDefinition {
                version: 1,
                id: id.clone(),
                name: "Policy".to_owned(),
                description: "Policy".to_owned(),
                kind: rsip::PolicyKind::Passive,
                evaluation,
                strengthenable: None,
            }),
            rsip::UserAction::Light {
                policy: id.clone(),
                parent: None,
            },
        ] {
            n += 1;
            let uuid: RequestId = format!("00000000-0000-0000-0000-{n:012x}")
                .parse()
                .expect("request");
            let current = service.snapshot().expect("snapshot");
            let request = Request {
                uuid: uuid.clone(),
                expected_version: current.last_event_id,
                command: Command::Rsip(rsip::Command::User(rsip::UserCommand {
                    request_uuid: uuid,
                    base_version: current.rsip.version(),
                    action,
                })),
            };
            fixture
                .store
                .with_selfreg_writer(|conn| service.handle(conn, &mut registry, request, &context))
                .expect("policy command");
        }
    }
    let before = service.snapshot().expect("before");
    let mut reader = fixture.store.take_query_reader();
    let rules = snapshot(
        "{kind='duration_limit',start='00:00',end='23:59',max_duration_ms=2000}",
        "",
    );
    let mut job = service
        .begin_policy_checks(&mut reader, day.clone(), zone, rules)
        .expect("begin policies");
    let results = loop {
        if let Some(results) = job.advance().expect("advance") {
            break results;
        }
    };
    fixture
        .store
        .return_query_reader(job.finish().expect("finish"));
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|suggestion| suggestion.result == SettlementResult::Satisfied)
    );
    assert_eq!(service.snapshot().expect("unchanged"), before);
    for status in before.rsip.settlements_on(&day).expect("daily") {
        assert_eq!(status.result, SettlementResult::Pending);
        assert_eq!(status.policy.internalized_days, 0);
        assert!(matches!(
            status.policy.placement,
            rsip::Placement::Lit { .. }
        ));
    }
}

#[test]
fn known_unclassified_activity_does_not_match_a_category_reference() {
    let day = day(0);
    let start = day.range.start;
    let mut rows = covered(&day, start, start + 60_000);
    for input in &mut rows {
        if let InputRow::Foreground(row) = input
            && matches!(row.kind, ForegroundKind::Window)
        {
            *row = Foreground::new(
                row.span.clone(),
                row.kind.clone(),
                CaptureLevel::Full,
                ForegroundContent::default(),
            );
        }
    }
    let rule = snapshot(
        "{kind='duration_limit',start='00:00',end='00:01',max_duration_ms=0}",
        &category(),
    );
    assert_eq!(
        evaluate(&day, rows, rule).result,
        SettlementResult::Satisfied
    );
}

#[test]
fn missing_rule_revision_and_anchor_beyond_day_remain_unknown() {
    let day = day(4);
    let rules = snapshot(
        "{kind='anchor_absence',anchor='first_active',within_minutes=60}",
        fields(),
    );
    let mut missing = request();
    missing.check.version = 99;
    let specification = compile(&missing.check, &rules).expect("compile missing revision");
    let result = Accumulator::new(missing, &day, specification, None, None)
        .expect("missing revision")
        .finish(&day);
    assert_eq!(result.result, SettlementResult::Pending);
    assert_eq!(result.unknown, vec![UnknownReason::MissingRule]);
    let result = evaluate(
        &day,
        covered(&day, day.range.end - 30_000, day.range.end),
        rules,
    );
    assert_eq!(result.result, SettlementResult::Pending);
    assert!(result.unknown.contains(&UnknownReason::OutsideLogicalDay));
}

fn website_job_rules(
    fixture: &mut crate::store::query::test_support::QueryFixture,
    condition: &str,
    classify_by_domain: bool,
) -> Arc<RuleSnapshot> {
    let now = quartz_domain::capture::UtcInstant::try_from(0).expect("UTC");
    let mut registry =
        crate::rules::registry::RegistryShell::open(&mut fixture.store, now).expect("registry");
    let mut sources = vec![(
        "user.check",
        format!(
            "format='quartz-rules/1'\n[set]\nkey='user.check'\nkind='policy_check'\nname='Check'\n[[rule]]\nid='one'\nlabel='Website check'\npredicate={{kind='duration_limit',start='00:00',end='23:59',max_duration_ms=0}}\nwhen=[{condition}]\n"
        ),
    )];
    if classify_by_domain {
        sources.push(("user.website", "format='quartz-rules/1'\n[set]\nkey='user.website'\nkind='classification'\nname='Website'\n[[rule]]\nid='github'\nlabel='GitHub'\ncategory='builtin:learning'\nwhen=[{field='web.domain',op='domain_suffix',value='github.com'}]\n".to_owned()));
    }
    for (key, text) in sources {
        registry
            .run(
                &mut fixture.store,
                now,
                rules::registry::RegistryCommand::Apply {
                    key: key.parse().expect("key"),
                    file: "website.toml".into(),
                    text,
                    base_version: 0,
                },
            )
            .expect("install rule");
    }
    registry.snapshots().load()
}

#[test]
fn website_policy_category_and_tendency_use_final_annotation_classification() {
    use crate::store::query::test_support::{QueryFixture, WebIntervalEnd};
    for condition in [
        "{field='category',op='equals',value='builtin:learning'}",
        "{field='category.tendency',op='equals',value='focus'}",
    ] {
        let mut fixture = QueryFixture::new(1);
        fixture.fill_policy_inactive_tail();
        fixture.insert_web_interval(
            1,
            1,
            0,
            WebIntervalEnd::Closed(600),
            Some("docs.github.com"),
        );
        fixture.insert_web_interval(
            1,
            1,
            600,
            WebIntervalEnd::Closed(1_000),
            Some("other.example"),
        );
        let rules = website_job_rules(&mut fixture, condition, true);
        let first = run_job(&mut fixture, rules.clone());
        assert_eq!(first[0].result, SettlementResult::Unsatisfied);
        assert_eq!(first[0].evidence.duration_ms, 600);
        assert!(first[0].unknown.is_empty());
        fixture.annotate(
            1,
            quartz_protocol::AnnotationKind::CategoryOverride,
            100,
            500,
            Some(quartz_protocol::BuiltinCategory::Entertainment),
        );
        let after = run_job(&mut fixture, rules);
        assert_eq!(after[0].result, SettlementResult::Unsatisfied);
        assert_eq!(after[0].evidence.duration_ms, 200);
        assert!(after[0].unknown.is_empty());
    }
}

#[test]
fn website_policy_conditions_read_web_without_classification_dependencies() {
    use crate::store::query::test_support::{QueryFixture, WebIntervalEnd};
    let mut fixture = QueryFixture::new(1);
    fixture.fill_policy_inactive_tail();
    fixture.insert_web_interval(1, 1, 0, WebIntervalEnd::Closed(600), Some("github.com"));
    fixture.insert_web_interval(
        1,
        1,
        600,
        WebIntervalEnd::Closed(1_000),
        Some("other.example"),
    );
    let rules = website_job_rules(
        &mut fixture,
        "{field='web.domain',op='domain_suffix',value='github.com'}",
        false,
    );
    assert!(
        !rules
            .classification()
            .fields()
            .any(|field| field == Field::Domain)
    );
    let mut missing = request();
    missing.check.version = 99;
    let results = run_job_requests(&mut fixture, rules, vec![missing, request()]);
    assert_eq!(results[0].result, SettlementResult::Pending);
    assert_eq!(results[0].unknown, vec![UnknownReason::MissingRule]);
    assert_eq!(results[1].result, SettlementResult::Unsatisfied);
    assert_eq!(results[1].evidence.duration_ms, 600);
    assert!(results[1].unknown.is_empty());
}

#[test]
fn website_policy_missing_web_remains_unknown() {
    use crate::store::query::test_support::QueryFixture;
    let mut fixture = QueryFixture::new(1);
    fixture.fill_policy_inactive_tail();
    let rules = website_job_rules(
        &mut fixture,
        "{field='web.domain',op='domain_suffix',value='github.com'}",
        false,
    );
    let results = run_job(&mut fixture, rules);
    assert_eq!(results[0].result, SettlementResult::Pending);
    assert_eq!(results[0].evidence.duration_ms, 0);
    assert_eq!(results[0].unknown, vec![UnknownReason::HiddenFields]);
}
