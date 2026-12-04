use super::*;
use quartz_domain::{
    capture::{OpenAvailability, RunId, SegmentId, UtcInstant},
    rules::{
        Enablement, InstalledSet, ParseContext, RuleOrigin, RuleSet,
        registry::{RegistryState, RuleRegistry, RuleSetDeletion, RuleSetState, RuleSetVersion},
    },
};
use std::time::Duration;

const CATEGORY: &str = "00000000-0000-0000-0000-000000000099";
fn object(value: u64) -> ObjectId {
    format!("00000000-0000-0000-0000-{value:012x}")
        .parse()
        .expect("object")
}
fn request(value: u64) -> RequestId {
    format!("00000000-0000-0000-0000-{value:012x}")
        .parse()
        .expect("request")
}
fn at(ms: u64) -> Timestamp {
    Timestamp {
        mono: MonoInstant::from_millis(ms),
        utc: UtcInstant::try_from(i64::try_from(ms).expect("time")).expect("utc"),
    }
}
fn barrier() -> CaptureBarrier {
    CaptureBarrier {
        run: RunId::new(1),
        sequence: 2,
    }
}
fn input(exe: &str) -> MonitoringInput {
    MonitoringInput {
        trusted: true,
        required_batch: 5,
        interval: Some(RowId::from_persisted(7)),
        foreground: Some(MonitoringForeground {
            exe_name: Some(exe.to_owned()),
            identity_key: format!("exe:{exe}"),
            display_name: exe.to_owned(),
            window_class: "TestWindow".to_owned(),
            title: Some("PRIVATE TITLE".to_owned()),
            domain: None,
            tab_title: None,
        }),
        availability: Vec::new(),
    }
}
#[test]
fn monitoring_projection_normalizes_retained_values_and_redacts_foreground_debug() {
    let mut input = input("browser.exe");
    let foreground = input.foreground.as_mut().expect("foreground");
    foreground.title = Some("Cafe\u{301}".to_owned());
    foreground.domain = Some("DOCS.GITHUB.COM.".to_owned());
    foreground.tab_title = Some("Tab Cafe\u{301}".to_owned());
    let fields = monitoring_fields(foreground);
    for (field, expected) in [
        (Field::ExeName, "browser.exe"),
        (Field::IdentityKey, "exe:browser.exe"),
        (Field::DisplayName, "browser.exe"),
        (Field::WindowClass, "TestWindow"),
        (Field::RawTitle, "Café"),
        (Field::TabTitle, "Tab Café"),
    ] {
        assert_eq!(fields.text.get(&field), Some(&NfcText::new(expected)));
    }
    assert_eq!(
        fields.domain.as_ref().map(|domain| domain.as_ascii()),
        Some("docs.github.com")
    );
    let debug = format!("{foreground:?}");
    for private in ["browser.exe", "GITHUB", "github", "Café", "TestWindow"] {
        assert!(!debug.contains(private), "debug exposed {private}");
    }
    foreground.title = None;
    foreground.tab_title = None;
    foreground.domain = Some("invalid domain".to_owned());
    let fields = monitoring_fields(foreground);
    assert!(!fields.text.contains_key(&Field::RawTitle));
    assert!(!fields.text.contains_key(&Field::TabTitle));
    assert!(fields.domain.is_none());
}

fn rules(sources: &[&str]) -> Arc<RuleSnapshot> {
    let mut references = quartz_domain::rules::ReferenceCatalog::default();
    references.insert_category(CATEGORY, None, None);
    let mut sets = BTreeMap::new();
    for source in sources {
        let set = RuleSet::parse(
            "monitor.toml",
            source,
            ParseContext {
                origin: RuleOrigin::User,
                references: &references,
            },
        )
        .expect("rule set");
        let version = RuleSetVersion {
            version: 1,
            content: set.content.clone(),
            header: Some(set.header.clone()),
            parent_version: None,
            note: None,
            created_utc_ms: Some(0),
        };
        sets.insert(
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
                versions: BTreeMap::from([(1, version)]),
            },
        );
    }
    RuleRegistry::from_state(RegistryState::new(sets, references))
        .expect("registry")
        .snapshots()
        .load()
}
fn classification() -> String {
    format!(
        "format='quartz-rules/1'\n[set]\nkey='user.distraction'\nkind='classification'\nname='Distraction'\n[[rule]]\nid='game'\nlabel='Game'\ncategory='{CATEGORY}'\nwhen=[{{field='app.exe_name',op='equals',value='game.exe'}}]\n"
    )
}
fn precedent() -> &'static str {
    "format='quartz-rules/1'\n[set]\nkey='user.allow'\nkind='precedent'\nname='Allowed'\nprecedent={chain_id=1,chain_generation=0}\n[[rule]]\nid='allow'\nlabel='Allow'\nwhen=[{field='app.exe_name',op='equals',value='game.exe'}]\n"
}
fn plan() -> Plan {
    let scope = Scope {
        object: object(1),
        session: request(10),
        generation: 0,
    };
    Plan {
        version: 2,
        rules: rules(&[&classification()]),
        metadata_version: 0,
        categories: BTreeMap::from([(
            quartz_domain::categories::CategoryUuid(CATEGORY.to_owned()),
            CategoryTendency::Distraction,
        )]),
        tasks: vec![Task {
            scope: scope.clone(),
            object_id: ChainId(1),
            settings: ctdp::MonitorSettings::default(),
            started: UtcMillis::new(0),
        }],
        sessions: BTreeMap::from([(scope, None)]),
    }
}
fn observe(
    monitor: &mut Monitor,
    input: MonitoringInput,
    ms: u64,
    deadlines: &mut AppDeadlines,
) -> Vec<ProtocolDeadline> {
    monitor
        .observe(input, at(ms), barrier(), deadlines)
        .expect("observe")
}

#[test]
fn recovery_within_grace_cancels_the_only_deadline() {
    let mut deadlines = AppDeadlines::default();
    let mut monitor = Monitor::new(plan(), &mut deadlines);
    assert!(observe(&mut monitor, input("game.exe"), 0, &mut deadlines).is_empty());
    assert_eq!(
        deadlines.next(at(0)).expect("deadline"),
        Some(MonoInstant::from_millis(15_000))
    );
    assert!(observe(&mut monitor, input("editor.exe"), 14_999, &mut deadlines).is_empty());
    assert_eq!(deadlines.next(at(14_999)).expect("cancelled"), None);
    assert!(observe(&mut monitor, input("editor.exe"), 15_000, &mut deadlines).is_empty());
}

#[test]
fn realtime_and_historical_domain_classification_agree_for_retained_fields() {
    use quartz_data::query::{
        classification::Classifier,
        input::{InputRow, QueryRange},
        pipeline::{Pipeline, TimelineProjection},
    };
    use quartz_domain::{
        categories::{Category, CategoryId, CategoryUuid},
        facts,
    };
    let source = classification().replace(
        "field='app.exe_name',op='equals',value='game.exe'",
        "field='web.domain',op='domain_suffix',value='github.com'",
    );
    for domain in [Some("DOCS.GITHUB.COM."), Some("evilgithub.com"), None] {
        for level in [facts::CaptureLevel::Full, facts::CaptureLevel::TitleHidden] {
            let mut plan = plan();
            plan.rules = rules(&[&source]);
            let rules = plan.rules.clone();
            let mut realtime = input("browser.exe");
            let foreground = realtime.foreground.as_mut().expect("retained foreground");
            if level == facts::CaptureLevel::TitleHidden {
                foreground.title = None;
            }
            foreground.domain = domain.map(str::to_owned);
            let fields = monitoring_fields(foreground);
            let realtime_category = rules
                .classification()
                .classify(&fields)
                .map(|result| result.category);
            let mut pipeline = Pipeline::new(
                QueryRange {
                    start: 0,
                    end: 1_000,
                },
                Classifier::new(
                    rules,
                    vec![Category {
                        id: CategoryId(1),
                        uuid: CategoryUuid(CATEGORY.into()),
                        builtin_key: None,
                        name: Some("Distraction".into()),
                        color: "cat.1".parse().expect("color"),
                        tendency: CategoryTendency::Distraction,
                    }],
                ),
            );
            let foreground = facts::Foreground::new(
                facts::FactSpan {
                    id: facts::FactId::from(7_i64),
                    segment: facts::ClockSegmentId(1),
                    start_utc_ms: 0,
                    end_utc_ms: 1_000,
                    start_mono_ms: 0,
                    end_mono_ms: 1_000,
                },
                facts::ForegroundKind::Window,
                level,
                facts::ForegroundContent {
                    app: Some(Arc::new(facts::ApplicationRef {
                        id: facts::ApplicationId(1),
                        identity_key: "exe:browser.exe".into(),
                        exe_name: Some("browser.exe".into()),
                        display_name: "Browser".into(),
                        aumid: None,
                    })),
                    title: Some("PRIVATE TITLE".into()),
                    ..Default::default()
                },
            );
            pipeline
                .ingest(InputRow::Clock(facts::ClockSegment {
                    id: facts::ClockSegmentId(1),
                    start_utc_ms: 0,
                    end_utc_ms: 1_000,
                    start_mono_ms: 0,
                    end_mono_ms: 1_000,
                }))
                .expect("clock");
            pipeline
                .ingest(InputRow::Foreground(foreground))
                .expect("foreground");
            if let Some(domain) = domain {
                pipeline
                    .ingest(InputRow::Web(quartz_data::store::WebInterval {
                        interval_id: facts::FactId::from(7_i64),
                        start_utc_ms: 0,
                        end_utc_ms: 1_000,
                        domain: domain.into(),
                    }))
                    .expect("web");
            }
            pipeline.finish_input();
            while !pipeline.advance() {}
            let historical = pipeline.into_segments();
            let projected = TimelineProjection::project(
                &historical.segments[0],
                &historical.facts,
                quartz_schema::query::TimelineDetail::Raw,
            );
            let historical_category = match projected.category {
                quartz_schema::query::CategoryRef::Classified { category } => {
                    Some(category.uuid.clone())
                }
                quartz_schema::query::CategoryRef::Unclassified => None,
            };
            assert_eq!(realtime_category, historical_category);
            let mut deadlines = AppDeadlines::default();
            let mut monitor = Monitor::new(plan, &mut deadlines);
            observe(&mut monitor, realtime, 0, &mut deadlines);
            assert_eq!(
                deadlines.next(at(0)).expect("deadline").is_some(),
                historical_category.is_some()
            );
        }
    }
}

#[test]
fn sustained_deviation_reports_once_with_only_fact_references() {
    let mut deadlines = AppDeadlines::default();
    let mut monitor = Monitor::new(plan(), &mut deadlines);
    observe(&mut monitor, input("game.exe"), 0, &mut deadlines);
    let due = observe(&mut monitor, input("game.exe"), 15_000, &mut deadlines);
    assert_eq!(due.len(), 1);
    let DeadlineOccurrence::Monitor(candidate) = &due[0].occurrence else {
        panic!("monitor occurrence")
    };
    assert_eq!(
        (candidate.first, candidate.last, candidate.sequence),
        (7, 7, 5)
    );
    assert_eq!(candidate.kind, CaptureFactKind::Interval);
    assert_eq!(due[0].request_uuid(), candidate.request_uuid);
    let json = serde_json::to_string(&due[0]).expect("ticket");
    assert!(!json.contains("PRIVATE TITLE"));
    assert!(!json.contains("game.exe"));
    assert!(!format!("{:?}", input("game.exe")).contains("PRIVATE TITLE"));
    assert!(observe(&mut monitor, input("game.exe"), 30_000, &mut deadlines).is_empty());
    assert_eq!(deadlines.next(at(30_000)).expect("consumed"), None);
}

#[test]
fn machine_precedents_are_scoped_to_the_chain_generation() {
    let mut plan = plan();
    plan.rules = rules(&[&classification(), precedent()]);
    let mut deadlines = AppDeadlines::default();
    let mut monitor = Monitor::new(plan.clone(), &mut deadlines);
    observe(&mut monitor, input("game.exe"), 0, &mut deadlines);
    assert_eq!(deadlines.next(at(0)).expect("allowed"), None);
    plan.tasks[0].scope.generation = 1;
    plan.sessions = BTreeMap::from([(plan.tasks[0].scope.clone(), None)]);
    monitor.configure(plan, &mut deadlines);
    observe(&mut monitor, input("game.exe"), 1, &mut deadlines);
    assert!(deadlines.next(at(1)).expect("new generation").is_some());
}

#[test]
fn refreshed_rules_recheck_and_cancel_an_existing_grace() {
    let mut plan = plan();
    let mut deadlines = AppDeadlines::default();
    let mut monitor = Monitor::new(plan.clone(), &mut deadlines);
    observe(&mut monitor, input("game.exe"), 0, &mut deadlines);
    plan.rules = rules(&[&classification(), precedent()]);
    monitor.configure(plan, &mut deadlines);
    assert!(observe(&mut monitor, input("game.exe"), 1_000, &mut deadlines).is_empty());
    assert_eq!(deadlines.next(at(1_000)).expect("cancelled"), None);
}

#[test]
fn empty_plan_and_stopped_monitor_do_not_evaluate_or_schedule() {
    let mut plan = plan();
    plan.tasks.clear();
    plan.sessions.clear();
    let mut deadlines = AppDeadlines::default();
    let mut monitor = Monitor::new(plan, &mut deadlines);
    assert!(!monitor.is_active());
    assert!(observe(&mut monitor, input("game.exe"), 0, &mut deadlines).is_empty());
    assert_eq!(deadlines.next(at(0)).expect("empty"), None);
    let mut monitor = Monitor::new(super::tests::plan(), &mut deadlines);
    observe(&mut monitor, input("game.exe"), 0, &mut deadlines);
    monitor.stop(&mut deadlines);
    assert_eq!(deadlines.next(at(0)).expect("stopped"), None);
}

#[test]
fn locked_and_idle_use_configured_threshold_then_grace_without_polling() {
    for reason in [
        AvailabilityReason::Stopped(StopReason::Locked),
        AvailabilityReason::Idle,
    ] {
        let mut plan = plan();
        plan.tasks[0].settings.grace = Duration::from_secs(2);
        plan.tasks[0].settings.conditions = vec![
            MonitorCondition::Locked {
                after: Duration::from_secs(3),
            },
            MonitorCondition::Away {
                after: Duration::from_secs(3),
            },
        ];
        let mut deadlines = AppDeadlines::default();
        let mut monitor = Monitor::new(plan, &mut deadlines);
        let availability = || MonitoringInput {
            trusted: true,
            required_batch: 9,
            interval: None,
            foreground: None,
            availability: vec![OpenAvailability {
                id: RowId::from_persisted(8),
                segment: SegmentId::from_persisted(1),
                reason,
                start: at(0),
                idle: None,
            }],
        };
        assert!(observe(&mut monitor, availability(), 1_000, &mut deadlines).is_empty());
        assert_eq!(
            deadlines.next(at(1_000)).expect("one-shot"),
            Some(MonoInstant::from_millis(5_000))
        );
        assert!(observe(&mut monitor, availability(), 4_999, &mut deadlines).is_empty());
        let due = observe(&mut monitor, availability(), 5_000, &mut deadlines);
        let DeadlineOccurrence::Monitor(candidate) = &due[0].occurrence else {
            panic!("monitor")
        };
        assert_eq!(candidate.kind, CaptureFactKind::Availability);
        assert_eq!(
            (candidate.first, candidate.last, candidate.sequence),
            (8, 8, 9)
        );
        assert!(observe(&mut monitor, availability(), 6_000, &mut deadlines).is_empty());
    }
}

#[test]
fn judgment_and_plan_refresh_preserve_episode_until_recovery() {
    let mut plan = plan();
    let mut deadlines = AppDeadlines::default();
    let mut monitor = Monitor::new(plan.clone(), &mut deadlines);
    observe(&mut monitor, input("game.exe"), 0, &mut deadlines);
    let ticket = observe(&mut monitor, input("game.exe"), 15_000, &mut deadlines).remove(0);
    plan.sessions
        .insert(plan.tasks[0].scope.clone(), Some(ticket.request_uuid()));
    monitor.configure(plan.clone(), &mut deadlines);
    assert!(observe(&mut monitor, input("game.exe"), 30_000, &mut deadlines).is_empty());
    let mut restarted = Monitor::new(plan, &mut deadlines);
    assert!(observe(&mut restarted, input("game.exe"), 30_000, &mut deadlines).is_empty());
    observe(&mut restarted, input("editor.exe"), 31_000, &mut deadlines);
    observe(&mut restarted, input("game.exe"), 32_000, &mut deadlines);
    let next = observe(&mut restarted, input("game.exe"), 47_000, &mut deadlines);
    assert_eq!(next.len(), 1);
    assert_ne!(next[0].request_uuid(), ticket.request_uuid());
}

#[test]
fn untrusted_capture_cancels_grace_without_reporting() {
    let mut deadlines = AppDeadlines::default();
    let mut monitor = Monitor::new(plan(), &mut deadlines);
    observe(&mut monitor, input("game.exe"), 0, &mut deadlines);
    let mut unknown = input("game.exe");
    unknown.trusted = false;
    assert!(observe(&mut monitor, unknown, 15_000, &mut deadlines).is_empty());
    assert_eq!(deadlines.next(at(15_000)).expect("gap"), None);
}

fn capped_plan(caps: &str) -> Plan {
    let mut plan = plan();
    plan.rules = rules(&[&classification(), &format!("{}caps={caps}\n", precedent())]);
    plan
}
#[test]
fn cap_expiry_wakes_once_then_enters_grace_and_reports() {
    for caps in [
        "{continuous_ms=60000}",
        "{cumulative_ms=60000}",
        "{continuous_ms=90000,cumulative_ms=60000}",
    ] {
        let mut deadlines = AppDeadlines::default();
        let mut monitor = Monitor::new(capped_plan(caps), &mut deadlines);
        observe(&mut monitor, input("game.exe"), 0, &mut deadlines);
        assert_eq!(
            deadlines.next(at(0)).expect("cap timer"),
            Some(MonoInstant::from_millis(60000))
        );
        assert!(observe(&mut monitor, input("game.exe"), 59999, &mut deadlines).is_empty());
        assert_eq!(
            deadlines.next(at(59999)).expect("same cap"),
            Some(MonoInstant::from_millis(60000))
        );
        assert!(observe(&mut monitor, input("game.exe"), 60000, &mut deadlines).is_empty());
        assert_eq!(
            deadlines.next(at(60000)).expect("grace"),
            Some(MonoInstant::from_millis(75000))
        );
        assert_eq!(
            observe(&mut monitor, input("game.exe"), 75000, &mut deadlines).len(),
            1
        );
        assert!(observe(&mut monitor, input("game.exe"), 76000, &mut deadlines).is_empty());
    }
}
#[test]
fn continuous_caps_reset_on_interruption_and_cumulative_caps_reset_only_at_new_session() {
    let mut deadlines = AppDeadlines::default();
    let mut plan = capped_plan("{continuous_ms=30000,cumulative_ms=50000}");
    let mut monitor = Monitor::new(plan.clone(), &mut deadlines);
    observe(&mut monitor, input("game.exe"), 0, &mut deadlines);
    observe(&mut monitor, input("editor.exe"), 20000, &mut deadlines);
    observe(&mut monitor, input("game.exe"), 25000, &mut deadlines);
    assert_eq!(
        deadlines.next(at(25000)).expect("reset continuous"),
        Some(MonoInstant::from_millis(55000))
    );
    observe(&mut monitor, input("editor.exe"), 45000, &mut deadlines);
    observe(&mut monitor, input("game.exe"), 50000, &mut deadlines);
    assert_eq!(
        deadlines.next(at(50000)).expect("total remainder"),
        Some(MonoInstant::from_millis(60000))
    );
    plan.tasks[0].scope.session = request(11);
    plan.tasks[0].started = UtcMillis::new(51000);
    plan.sessions = BTreeMap::from([(plan.tasks[0].scope.clone(), None)]);
    monitor.configure(plan, &mut deadlines);
    observe(&mut monitor, input("game.exe"), 51000, &mut deadlines);
    assert_eq!(
        deadlines.next(at(51000)).expect("new session"),
        Some(MonoInstant::from_millis(81000))
    );
}
#[test]
fn late_cap_timer_starts_grace_at_the_actual_cap_boundary() {
    let mut deadlines = AppDeadlines::default();
    let mut monitor = Monitor::new(capped_plan("{continuous_ms=10000}"), &mut deadlines);
    observe(&mut monitor, input("game.exe"), 0, &mut deadlines);
    assert_eq!(
        observe(&mut monitor, input("game.exe"), 30000, &mut deadlines).len(),
        1
    );
}
