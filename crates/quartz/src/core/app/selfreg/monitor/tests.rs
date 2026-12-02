use super::*;
use quartz_domain::{
    capture::{OpenAvailability, RunId, SegmentId, UtcInstant},
    rules::{
        Enablement, FieldSnapshot, InstalledSet, ParseContext, RuleOrigin, RuleSet,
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
        fields: Some(FieldSnapshot {
            text: BTreeMap::from([
                (Field::ExeName, NfcText::new(exe)),
                (Field::RawTitle, NfcText::new("PRIVATE TITLE")),
            ]),
            domain: None,
        }),
        availability: Vec::new(),
    }
}
fn rules(sources: &[&str]) -> Arc<RuleSnapshot> {
    let mut state = RegistryState::default();
    state.references.insert_category(CATEGORY, None, None);
    for source in sources {
        let set = RuleSet::parse(
            "monitor.toml",
            source,
            ParseContext {
                origin: RuleOrigin::User,
                references: &state.references,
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
                versions: BTreeMap::from([(1, version)]),
            },
        );
    }
    RuleRegistry::from_state(state)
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
            object_id: 1,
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
    use crate::query::{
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
            let fields = realtime.fields.as_mut().expect("retained fields");
            if level == facts::CaptureLevel::TitleHidden {
                fields.text.remove(&Field::RawTitle);
            }
            fields.domain = domain
                .map(|value| quartz_domain::domain_name::DomainName::parse(value).expect("domain"));
            let realtime_category = rules
                .classification()
                .classify(fields)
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
                    id: facts::FactId(7),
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
                    .ingest(InputRow::Web(crate::store::query::WebInterval {
                        interval_id: facts::FactId(7),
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
                quartz_protocol::query::TimelineDetail::Raw,
            );
            let historical_category = match projected.category {
                quartz_protocol::query::CategoryRef::Classified { category } => {
                    Some(CategoryUuid(category.uuid.0.clone()))
                }
                quartz_protocol::query::CategoryRef::Unclassified => None,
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
            fields: None,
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

fn running_fixture(
    observability: ctdp::Observability,
) -> (
    crate::store::capture::test_support::Fixture,
    crate::rules::registry::RegistryShell,
    super::super::Selfreg,
) {
    use super::super::{Command, Request, Selfreg};
    let mut fixture = crate::store::capture::test_support::Fixture::new(at(0));
    fixture.store.seed_categories().expect("categories");
    fixture
        .store
        .set_selfreg_enabled(crate::store::selfreg::Enablement::Enabled)
        .expect("enable");
    let mut registry = crate::rules::registry::RegistryShell::open(&mut fixture.store, at(0).utc)
        .expect("registry");
    let mut service = fixture
        .store
        .with_selfreg_writer(Selfreg::load)
        .expect("service");
    let definition = ctdp::ChainDefinition {
        version: 1,
        id: object(1),
        name: "Desk".to_owned(),
        marker: "Desk".to_owned(),
        task: ctdp::TaskSpec::Open,
        observability,
        default_unit_type: None,
        hierarchy: None,
        monitor: ctdp::MonitorSettings::default(),
    };
    for (uuid, action) in [
        (request(11), ctdp::UserAction::CreateChain(definition)),
        (
            request(10),
            ctdp::UserAction::Start {
                object: object(1),
                goal: None,
                unit_type: None,
            },
        ),
    ] {
        let command = Request {
            uuid: uuid.clone(),
            expected_version: service.snapshot().expect("snapshot").last_event_id,
            command: Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                request_uuid: uuid,
                action,
            })),
        };
        fixture
            .store
            .with_selfreg_writer(|connection| {
                service.handle(connection, &mut registry, command, &context(0))
            })
            .expect("start task");
    }
    (fixture, registry, service)
}
fn context(ms: i64) -> ctdp::Context {
    ctdp::Context {
        at: UtcMillis::new(ms),
        logical_day: ctdp::LogicalDay {
            date: "1970-01-01".to_owned(),
            start: UtcMillis::new(0),
            end: UtcMillis::new(86_400_000),
        },
    }
}

#[test]
fn plan_builder_ignores_off_computer_and_awaiting_judgment_tasks() {
    use super::super::{Command, Request};
    for observability in [
        ctdp::Observability::OffComputer,
        ctdp::Observability::OnComputer,
    ] {
        let (mut fixture, mut registry, mut service) = running_fixture(observability);
        let snapshot = service.snapshot().expect("snapshot");
        let plan =
            Plan::build(&mut fixture.store, &snapshot, registry.snapshots().load()).expect("plan");
        assert_eq!(
            plan.is_active(),
            observability == ctdp::Observability::OnComputer
        );
        let report = quartz_domain::selfreg::signal::Signal {
            source: quartz_domain::selfreg::signal::SignalSource::User,
            kind: quartz_domain::selfreg::signal::SignalKind::ReportSuspected,
            object: Some(object(1)),
            at: UtcMillis::new(1),
            request_uuid: request(12),
            evidence: quartz_domain::selfreg::signal::Evidence::None,
        };
        fixture
            .store
            .with_selfreg_writer(|connection| {
                service.handle(
                    connection,
                    &mut registry,
                    Request {
                        uuid: request(12),
                        expected_version: snapshot.last_event_id,
                        command: Command::Ctdp(ctdp::Command::Signal(report)),
                    },
                    &context(1),
                )
            })
            .expect("report");
        assert!(
            !Plan::build(
                &mut fixture.store,
                &service.snapshot().expect("pending"),
                registry.snapshots().load()
            )
            .expect("plan")
            .is_active()
        );
    }
}

#[test]
fn availability_evidence_survives_close_and_is_stored_as_fact_ids() {
    use super::super::{Command, MonitorCandidate, Request};
    use quartz_domain::capture::{CaptureEvent, SessionStatus, StopChange};
    use quartz_domain::selfreg::signal::{Evidence, Signal, SignalKind, SignalSource};
    let (mut fixture, mut registry, mut service) = running_fixture(ctdp::Observability::OnComputer);
    fixture.shell.enable_monitor_evidence();
    fixture.persist(
        at(0),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    fixture.persist(
        at(1),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    let row = fixture
        .core
        .monitoring_input()
        .availability
        .into_iter()
        .find(|row| row.reason == AvailabilityReason::Stopped(StopReason::Locked))
        .expect("locked row")
        .id;
    let run = RunId::new(1);
    let ids = fixture
        .shell
        .availability_evidence(run, row, row)
        .expect("committed mapping");
    fixture.persist(
        at(2),
        CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
    );
    assert_eq!(
        fixture.shell.availability_evidence(run, row, row),
        Some(ids)
    );
    assert!(
        fixture
            .store
            .with_selfreg_writer(|connection| storage::availability_evidence(
                connection,
                RunId::new(99),
                ids.0,
                ids.1
            ))
            .expect("wrong run")
            .is_none()
    );
    let candidate = MonitorCandidate {
        kind: CaptureFactKind::Availability,
        task: None,
        committed_ids: Some(ids),
        barrier: CaptureBarrier { run, sequence: 1 },
        first: row,
        last: row,
        signal: Signal {
            source: SignalSource::Monitor,
            kind: SignalKind::ReportSuspected,
            object: Some(object(1)),
            at: UtcMillis::new(1),
            request_uuid: request(20),
            evidence: Evidence::None,
        },
        expected_version: 2,
    };
    fixture
        .store
        .with_selfreg_writer(|connection| {
            service.handle(
                connection,
                &mut registry,
                Request {
                    uuid: request(20),
                    expected_version: 2,
                    command: Command::Monitor(Box::new(candidate)),
                },
                &context(2),
            )
        })
        .expect("monitor report");
    let snapshot = service.snapshot().expect("reported");
    let evidence = &snapshot.ctdp.pending(&object(1)).expect("pending")[0].evidence;
    assert_eq!(
        evidence,
        &Evidence::AvailabilityRange {
            first: quartz_domain::selfreg::signal::FactId::new(ids.0),
            last: quartz_domain::selfreg::signal::FactId::new(ids.1)
        }
    );
    let plan = Plan::build(&mut fixture.store, &snapshot, registry.snapshots().load())
        .expect("restart plan");
    assert!(!plan.is_active());
    assert_eq!(plan.sessions.values().next(), Some(&Some(request(20))));
    fixture.shell.disable_monitor_evidence();
    assert!(fixture.shell.availability_evidence(run, row, row).is_none());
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
