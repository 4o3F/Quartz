use super::*;
use crate::core::app::deadlines::ProtocolDeadline;
use quartz_data::store::selfreg::test_support::SelfregTestSupport;
use quartz_data::{DataDirectory, store::Store};
use quartz_domain::{
    capture::{RunId, UtcInstant},
    selfreg::{rsip, signal::SignalSource},
};

use quartz_domain::rules::{self, ParseContext, RuleOrigin, RuleSet};
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::signal::{Evidence, ObjectId, Signal, SignalKind, UtcMillis};

fn object(id: u64) -> ObjectId {
    format!("00000000-0000-0000-0000-{id:012x}")
        .parse()
        .expect("object uuid")
}
fn uuid(id: u64) -> RequestId {
    format!("00000000-0000-0000-0000-{id:012x}")
        .parse()
        .expect("request uuid")
}
fn context(at: i64) -> common::Context {
    common::Context {
        at: UtcMillis::new(at),
        logical_day: common::LogicalDay {
            date: "2026-11-28".parse().expect("logical date"),
            start: UtcMillis::new(0),
            end: UtcMillis::new(86_400_000),
        },
    }
}
fn chain(id: u64) -> ctdp::ChainDefinition {
    ctdp::ChainDefinition {
        version: 1,
        id: object(id),
        name: format!("Chain {id}"),
        marker: "Desk".to_owned(),
        task: ctdp::TaskSpec::Open,
        observability: ctdp::Observability::OnComputer,
        default_unit_type: None,
        hierarchy: None,
        monitor: Default::default(),
    }
}

fn deadline_request(fixture: &Fixture, deadline: ProtocolDeadline) -> Request {
    Request {
        uuid: deadline.request_uuid(),
        expected_version: fixture.service.snapshot().expect("snapshot").last_event_id,
        command: Command::Deadline(deadline),
    }
}

#[test]
fn fixed_deadline_records_one_receipt_without_completing_or_resetting_the_task() {
    let mut fixture = Fixture::new();
    fixture.enable();
    let mut definition = chain(1);
    definition.task = ctdp::TaskSpec::Fixed {
        duration: std::time::Duration::from_millis(10),
    };
    fixture.send(ctdp::UserAction::CreateChain(definition), 1);
    fixture.send(
        ctdp::UserAction::Start {
            object: object(1),
            goal: None,
            unit_type: None,
        },
        2,
    );
    let deadline = fixture
        .service
        .deadlines(&mut fixture.store.selfreg())
        .expect("deadlines")
        .remove(0);
    assert_eq!(deadline.at, UtcMillis::new(12));
    let request = deadline_request(&fixture, deadline);
    assert!(matches!(
        fixture.handle(request.clone(), 11),
        Err(Error::NotDue)
    ));
    let before = fixture.service.snapshot().expect("before");
    let outcome = fixture.handle(request.clone(), 12).expect("deadline");
    assert!(outcome.receipt.event_ids.is_empty());
    assert_eq!(before, fixture.service.snapshot().expect("no transition"));
    assert_eq!(count(&mut fixture.store, "protocol_events"), 2);
    assert_eq!(count(&mut fixture.store, "protocol_requests"), 3);
    assert!(
        fixture
            .service
            .deadlines(&mut fixture.store.selfreg())
            .expect("handled")
            .is_empty()
    );
    let mut retry = request;
    retry.expected_version = 999;
    let replay = fixture.handle(retry, 20).expect("stable deadline retry");
    assert_eq!(replay.receipt, outcome.receipt);
    assert!(replay.publication.is_none());
    fixture
        .service
        .rebuild(&mut fixture.store.selfreg())
        .expect("restart");
    assert!(
        fixture
            .service
            .deadlines(&mut fixture.store.selfreg())
            .expect("handled after restart")
            .is_empty()
    );
}

#[test]
fn reservation_deadline_is_rebuilt_and_expires_once_into_pending_judgment() {
    let mut fixture = Fixture::new();
    fixture.enable();
    fixture.send(ctdp::UserAction::CreateChain(chain(1)), 1);
    fixture.send(
        ctdp::UserAction::CreateReservation(ctdp::ReservationDefinition::new(object(2), object(1))),
        2,
    );
    let signal = Signal {
        source: SignalSource::User,
        kind: SignalKind::Reserve { count: None },
        object: Some(object(2)),
        at: UtcMillis::new(3),
        request_uuid: uuid(800),
        evidence: Evidence::None,
    };
    let request = Request {
        uuid: uuid(800),
        expected_version: 2,
        command: Command::Ctdp(ctdp::Command::Signal(signal)),
    };
    fixture.handle(request, 3).expect("reserve");
    let deadlines = fixture
        .service
        .deadlines(&mut fixture.store.selfreg())
        .expect("deadlines");
    fixture
        .service
        .rebuild(&mut fixture.store.selfreg())
        .expect("restart");
    assert_eq!(
        deadlines,
        fixture
            .service
            .deadlines(&mut fixture.store.selfreg())
            .expect("rebuilt")
    );
    let deadline = deadlines[0].clone();
    let request = deadline_request(&fixture, deadline.clone());
    fixture
        .handle(request.clone(), deadline.at.get() + 1)
        .expect("overdue");
    assert_eq!(
        fixture
            .service
            .snapshot()
            .expect("snapshot")
            .ctdp
            .pending(&object(2))
            .expect("pending")
            .len(),
        1
    );
    assert_eq!(
        fixture
            .service
            .snapshot()
            .expect("snapshot")
            .ctdp
            .nodes(&object(1))
            .expect("main nodes"),
        0
    );
    assert!(
        fixture
            .service
            .deadlines(&mut fixture.store.selfreg())
            .expect("handled")
            .is_empty()
    );
    assert!(
        fixture
            .handle(request, deadline.at.get() + 2)
            .expect("retry")
            .publication
            .is_none()
    );
    assert_eq!(count(&mut fixture.store, "protocol_events"), 4);
}

#[test]
fn reset_cancels_deadlines_and_rejects_callbacks_from_an_old_generation() {
    let mut fixture = Fixture::new();
    fixture.enable();
    let mut definition = chain(1);
    definition.task = ctdp::TaskSpec::Fixed {
        duration: std::time::Duration::from_millis(10),
    };
    fixture.send(ctdp::UserAction::CreateChain(definition), 1);
    fixture.send(
        ctdp::UserAction::Start {
            object: object(1),
            goal: None,
            unit_type: None,
        },
        2,
    );
    let deadline = fixture
        .service
        .deadlines(&mut fixture.store.selfreg())
        .expect("deadline")
        .remove(0);
    let target = fixture.report(3);
    fixture.send(ctdp::UserAction::JudgeFail(target), 4);
    assert!(
        fixture
            .service
            .deadlines(&mut fixture.store.selfreg())
            .expect("reset")
            .is_empty()
    );
    let request = deadline_request(&fixture, deadline);
    let events = count(&mut fixture.store, "protocol_events");
    assert!(matches!(
        fixture.handle(request, 20),
        Err(Error::StaleDeadline)
    ));
    assert_eq!(count(&mut fixture.store, "protocol_events"), events);
}

#[test]
fn capture_barrier_is_run_scoped_and_monitor_reports_cannot_bypass_it() {
    let first = CaptureBarrier {
        run: RunId::new(1),
        sequence: 4,
    };
    assert!(!first.admits(CaptureBarrier {
        run: RunId::new(1),
        sequence: 5
    }));
    assert!(!first.admits(CaptureBarrier {
        run: RunId::new(2),
        sequence: 1
    }));
    assert!(first.admits(CaptureBarrier {
        run: RunId::new(1),
        sequence: 4
    }));
    let mut fixture = Fixture::new();
    fixture.setup_running();
    let signal = Signal {
        source: SignalSource::Monitor,
        kind: SignalKind::ReportSuspected,
        object: Some(object(1)),
        at: UtcMillis::new(3),
        request_uuid: uuid(900),
        evidence: Evidence::None,
    };
    let request = Request {
        uuid: uuid(900),
        expected_version: 2,
        command: Command::Ctdp(ctdp::Command::Signal(signal)),
    };
    assert!(matches!(
        fixture.handle(request, 3),
        Err(Error::BarrierRequired)
    ));
    assert_eq!(count(&mut fixture.store, "protocol_events"), 2);
}

#[test]
fn advancing_a_reservation_stage_replaces_the_deadline_and_rejects_the_old_callback() {
    let mut fixture = Fixture::new();
    fixture.enable();
    fixture.send(ctdp::UserAction::CreateChain(chain(1)), 1);
    let mut definition = ctdp::ReservationDefinition::two_stage(object(2), object(1));
    definition.stages[0].within = Some(std::time::Duration::from_millis(10));
    definition.stages[1].within = Some(std::time::Duration::from_millis(20));
    fixture.send(ctdp::UserAction::CreateReservation(definition), 2);
    let reserve = Request {
        uuid: uuid(800),
        expected_version: 2,
        command: Command::Ctdp(ctdp::Command::Signal(Signal {
            source: SignalSource::User,
            kind: SignalKind::Reserve { count: None },
            object: Some(object(2)),
            at: UtcMillis::new(3),
            request_uuid: uuid(800),
            evidence: Evidence::None,
        })),
    };
    fixture.handle(reserve, 3).expect("reserve");
    let old = fixture
        .service
        .deadlines(&mut fixture.store.selfreg())
        .expect("first deadline")
        .remove(0);
    let advance = Request {
        uuid: uuid(801),
        expected_version: 3,
        command: Command::Ctdp(ctdp::Command::Signal(Signal {
            source: SignalSource::User,
            kind: SignalKind::Immediate,
            object: Some(object(2)),
            at: UtcMillis::new(5),
            request_uuid: uuid(801),
            evidence: Evidence::None,
        })),
    };
    fixture.handle(advance, 5).expect("advance");
    let current = fixture
        .service
        .deadlines(&mut fixture.store.selfreg())
        .expect("new deadline")
        .remove(0);
    assert_eq!(old.at, UtcMillis::new(13));
    assert_eq!(current.at, UtcMillis::new(25));
    let request = deadline_request(&fixture, old);
    assert!(matches!(
        fixture.handle(request, 26),
        Err(Error::StaleDeadline)
    ));
}
fn machine_rule() -> Rule {
    let text = "format='quartz-rules/1'\n[set]\nkey='user.input'\nkind='precedent'\nname='Machine'\nprecedent={chain_id=1,chain_generation=0}\n[[rule]]\nid='allowed'\nlabel='Allowed'\nwhen=[{field='app.exe_name',op='equals',value='editor.exe'}]\n";
    RuleSet::parse(
        "input.toml",
        text,
        ParseContext {
            origin: RuleOrigin::User,
            references: &rules::ReferenceCatalog::default(),
        },
    )
    .expect("rule")
    .content
    .rule
    .remove(0)
}
fn count(store: &mut Store, table: &str) -> i64 {
    quartz_data::store::selfreg::test_support::count(&mut store.selfreg(), table).expect("count")
}
struct Fixture {
    _directory: tempfile::TempDir,
    store: Store,
    registry: RegistryShell,
    service: Selfreg,
    sequence: u64,
}
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("isolated database");
        let data = DataDirectory::new(directory.path());
        let mut store = Store::open(&data).expect("store");
        store.seed_categories().expect("categories");
        let registry = RegistryShell::open(&mut store, UtcInstant::try_from(0).expect("clock"))
            .expect("registry");
        let service = Selfreg::load(&mut store.selfreg()).expect("load empty");
        Self {
            _directory: directory,
            store,
            registry,
            service,
            sequence: 100,
        }
    }
    fn enable(&mut self) {
        self.store.selfreg().test_execute("INSERT INTO settings(key,value) VALUES('selfreg.enabled','true') ON CONFLICT(key) DO UPDATE SET value='true';").expect("enable");
    }
    fn request(&mut self, action: ctdp::UserAction) -> Request {
        self.sequence += 1;
        let uuid = uuid(self.sequence);
        Request {
            uuid: uuid.clone(),
            expected_version: self.service.snapshot().expect("snapshot").last_event_id,
            command: Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                request_uuid: uuid,
                action,
            })),
        }
    }
    fn handle(&mut self, request: Request, at: i64) -> Result<Outcome, Error> {
        self.service.handle(
            &mut self.store.selfreg(),
            &mut self.registry,
            request,
            &context(at),
        )
    }
    fn send(&mut self, action: ctdp::UserAction, at: i64) -> Outcome {
        let request = self.request(action);
        self.handle(request, at).expect("accepted command")
    }
    fn report(&mut self, at: i64) -> ctdp::JudgmentTarget {
        self.sequence += 1;
        let id = uuid(self.sequence);
        let request = Request {
            uuid: id.clone(),
            expected_version: self.service.snapshot().expect("snapshot").last_event_id,
            command: Command::Ctdp(ctdp::Command::Signal(Signal {
                source: SignalSource::User,
                kind: SignalKind::ReportSuspected,
                object: Some(object(1)),
                at: UtcMillis::new(at),
                request_uuid: id,
                evidence: Evidence::None,
            })),
        };
        self.handle(request, at).expect("report");
        self.service
            .snapshot()
            .expect("snapshot")
            .ctdp
            .pending(&object(1))
            .expect("pending")[0]
            .target()
    }
    fn allow(&mut self, target: ctdp::JudgmentTarget) -> Request {
        let mut request = self.request(ctdp::UserAction::JudgeAllow {
            target,
            precedent: ctdp::PrecedentChoice::New(ctdp::Precedent {
                id: ctdp::PrecedentId::new(uuid(900)),
                text: "Allowed editor use".to_owned(),
                machine_condition: None,
            }),
        });
        let Command::Ctdp(ctdp::Command::User(command)) = request.command else {
            panic!("user command");
        };
        request.command = Command::AllowWithRule {
            command,
            rule: Box::new(machine_rule()),
        };
        request
    }
    fn setup_running(&mut self) {
        self.enable();
        self.send(ctdp::UserAction::CreateChain(chain(1)), 1);
        self.send(
            ctdp::UserAction::Start {
                object: object(1),
                goal: Some("Write".to_owned()),
                unit_type: None,
            },
            2,
        );
    }
}

#[test]
fn enabled_by_default_and_disabled_does_not_create_protocol_data() {
    let mut fixture = Fixture::new();
    assert!(fixture.store.selfreg().enabled().expect("default"));
    fixture
        .store
        .selfreg()
        .test_execute("INSERT INTO settings(key,value) VALUES('selfreg.enabled','false');")
        .expect("disable");
    let request = fixture.request(ctdp::UserAction::CreateChain(chain(1)));
    let before = fixture.service.snapshot().expect("snapshot");
    assert!(matches!(
        fixture.handle(request.clone(), 1),
        Err(Error::Disabled)
    ));
    for table in [
        "protocol_objects",
        "protocol_events",
        "protocol_requests",
        "external_sources",
    ] {
        assert_eq!(count(&mut fixture.store, table), 0);
    }
    assert!(Arc::ptr_eq(
        &before,
        &fixture.service.snapshot().expect("unchanged")
    ));
    fixture.enable();
    fixture.handle(request.clone(), 1).expect("enabled");
    fixture
        .store
        .selfreg()
        .test_execute("UPDATE settings SET value='false' WHERE key='selfreg.enabled';")
        .expect("disable");
    assert!(matches!(fixture.handle(request, 2), Err(Error::Disabled)));
}

#[test]
fn retry_returns_original_receipt_without_publication_and_different_content_conflicts() {
    let mut fixture = Fixture::new();
    fixture.enable();
    let request = fixture.request(ctdp::UserAction::CreateChain(chain(1)));
    let original = fixture.handle(request.clone(), 1).expect("create");
    let publication = original.publication.expect("publication");
    assert_eq!(
        publication.snapshot.last_event_id,
        original.receipt.state_version
    );
    assert!(publication.rules.is_none());
    let retry = fixture
        .handle(request.clone(), 999)
        .expect("retry with later processing clock");
    assert_eq!(retry.receipt, original.receipt);
    assert!(retry.publication.is_none());
    let mut changed = request;
    if let Command::Ctdp(ctdp::Command::User(command)) = &mut changed.command {
        let mut definition = chain(1);
        definition.name = "Changed".to_owned();
        command.action = ctdp::UserAction::CreateChain(definition);
    }
    assert!(matches!(
        fixture.handle(changed, 1000),
        Err(Error::RequestConflict)
    ));
    assert_eq!(count(&mut fixture.store, "protocol_events"), 1);
    assert_eq!(count(&mut fixture.store, "protocol_requests"), 1);
}

#[test]
fn version_conflict_and_invalid_command_leave_cache_and_database_unchanged() {
    let mut fixture = Fixture::new();
    fixture.enable();
    fixture.send(ctdp::UserAction::CreateChain(chain(1)), 1);
    let before = fixture.service.snapshot().expect("snapshot");
    let mut stale = fixture.request(ctdp::UserAction::CreateChain(chain(2)));
    stale.expected_version = 0;
    assert!(matches!(
        fixture.handle(stale, 2),
        Err(Error::VersionConflict { .. })
    ));
    let invalid = fixture.request(ctdp::UserAction::Complete(object(1)));
    assert!(matches!(
        fixture.handle(invalid, 3),
        Err(Error::Ctdp { .. })
    ));
    assert!(Arc::ptr_eq(
        &before,
        &fixture.service.snapshot().expect("unchanged")
    ));
    assert_eq!(count(&mut fixture.store, "protocol_requests"), 1);
}

#[test]
fn transaction_failure_rolls_back_objects_events_requests_and_cache() {
    let mut fixture = Fixture::new();
    fixture.enable();
    fixture.store.selfreg().test_execute("CREATE TRIGGER reject_event BEFORE INSERT ON protocol_events BEGIN SELECT RAISE(ABORT,'injected event failure'); END;").expect("trigger");
    let before = fixture.service.snapshot().expect("snapshot");
    let request = fixture.request(ctdp::UserAction::CreateChain(chain(1)));
    assert!(matches!(
        fixture.handle(request.clone(), 1),
        Err(Error::Storage { .. })
    ));
    for table in ["protocol_objects", "protocol_events", "protocol_requests"] {
        assert_eq!(count(&mut fixture.store, table), 0);
    }
    assert!(Arc::ptr_eq(
        &before,
        &fixture.service.snapshot().expect("unchanged")
    ));
    fixture
        .store
        .selfreg()
        .test_execute("DROP TRIGGER reject_event;")
        .expect("remove trigger");
    fixture
        .handle(request, 2)
        .expect("failed request can retry");
}

#[test]
fn precedent_text_limit_applies_to_text_and_machine_writes() {
    for machine in [false, true] {
        let mut fixture = Fixture::new();
        fixture.setup_running();
        let target = fixture.report(3);
        let mut request = fixture.request(ctdp::UserAction::JudgeAllow {
            target,
            precedent: ctdp::PrecedentChoice::New(ctdp::Precedent {
                id: ctdp::PrecedentId::new(uuid(900)),
                text: "界".repeat(2001),
                machine_condition: None,
            }),
        });
        if machine {
            let Command::Ctdp(ctdp::Command::User(command)) = request.command else {
                panic!("user command");
            };
            request.command = Command::AllowWithRule {
                command,
                rule: Box::new(machine_rule()),
            };
        }
        let before = fixture.service.snapshot().expect("before");
        let tables = ["protocol_events", "protocol_requests", "rule_set_versions"];
        let counts = tables.map(|table| count(&mut fixture.store, table));
        let error = fixture
            .handle(request.clone(), 4)
            .expect_err("overlong text");
        assert_eq!(
            crate::core::app::selfreg::calls::focus::protocol_error(error),
            quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::BadRequest)
        );
        assert_eq!(before, fixture.service.snapshot().expect("unchanged"));
        assert_eq!(counts, tables.map(|table| count(&mut fixture.store, table)));
        let command = match &mut request.command {
            Command::Ctdp(ctdp::Command::User(command))
            | Command::AllowWithRule { command, .. } => command,
            _ => panic!("user judgment"),
        };
        let ctdp::UserAction::JudgeAllow {
            precedent: ctdp::PrecedentChoice::New(precedent),
            ..
        } = &mut command.action
        else {
            panic!("new precedent");
        };
        precedent.text.pop();
        fixture.handle(request, 4).expect("2000 Unicode characters");
        let after = fixture.service.snapshot().expect("after");
        assert_eq!(
            after.ctdp.precedents(&object(1)).expect("precedents")[0]
                .precedent
                .text,
            "界".repeat(2000)
        );
        fixture
            .service
            .rebuild(&mut fixture.store.selfreg())
            .expect("rebuild");
        assert_eq!(after, fixture.service.snapshot().expect("rebuilt"));
    }
}

#[test]
fn precedent_text_bytes_are_bounded_per_chain_generation() {
    let mut fixture = Fixture::new();
    fixture.setup_running();
    for index in 0..32 {
        let target = fixture.report(3 + index * 2);
        let text = char::from_u32(0x1f600 + index as u32)
            .expect("Unicode character")
            .to_string()
            .repeat(if index == 31 { 1472 } else { 2000 });
        fixture.send(
            ctdp::UserAction::JudgeAllow {
                target,
                precedent: ctdp::PrecedentChoice::New(ctdp::Precedent {
                    id: ctdp::PrecedentId::new(uuid(1000 + index as u64)),
                    text,
                    machine_condition: None,
                }),
            },
            4 + index * 2,
        );
    }
    let target = fixture.report(70);
    let before = fixture.service.snapshot().expect("snapshot");
    let bytes: usize = before
        .ctdp
        .precedents(&object(1))
        .expect("precedents")
        .iter()
        .map(|record| {
            serde_json::to_vec(&record.precedent.text)
                .expect("encoded text")
                .len()
                + 256
        })
        .sum();
    assert_eq!(bytes, 256 * 1024);
    for machine in [false, true] {
        let mut request = fixture.request(ctdp::UserAction::JudgeAllow {
            target: target.clone(),
            precedent: ctdp::PrecedentChoice::New(ctdp::Precedent {
                id: ctdp::PrecedentId::new(uuid(900)),
                text: "界".into(),
                machine_condition: None,
            }),
        });
        if machine {
            let Command::Ctdp(ctdp::Command::User(command)) = request.command else {
                panic!("user command");
            };
            request.command = Command::AllowWithRule {
                command,
                rule: Box::new(machine_rule()),
            };
        }
        let error = fixture
            .handle(request, 71)
            .expect_err("generation text limit");
        assert_eq!(
            crate::core::app::selfreg::calls::focus::protocol_error(error),
            quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::BadRequest)
        );
        assert_eq!(before, fixture.service.snapshot().expect("unchanged"));
    }
    fixture.send(
        ctdp::UserAction::JudgeAllow {
            target,
            precedent: ctdp::PrecedentChoice::Existing(ctdp::PrecedentId::new(uuid(1000))),
        },
        71,
    );
    let target = fixture.report(72);
    fixture.send(ctdp::UserAction::JudgeFail(target), 72);
    fixture.send(
        ctdp::UserAction::Start {
            object: object(1),
            goal: None,
            unit_type: None,
        },
        73,
    );
    let target = fixture.report(74);
    fixture.send(
        ctdp::UserAction::JudgeAllow {
            target,
            precedent: ctdp::PrecedentChoice::New(ctdp::Precedent {
                id: ctdp::PrecedentId::new(uuid(900)),
                text: "界".repeat(2000),
                machine_condition: None,
            }),
        },
        75,
    );
}
#[test]
fn escaped_precedent_text_is_bounded_before_one_hundred_records() {
    let mut fixture = Fixture::new();
    fixture.setup_running();
    let mut accepted = 0;
    for index in 0..100 {
        let target = fixture.report(3 + index * 2);
        let text = format!("{}{:04}", "\u{0001}".repeat(1996), index);
        let request = fixture.request(ctdp::UserAction::JudgeAllow {
            target,
            precedent: ctdp::PrecedentChoice::New(ctdp::Precedent {
                id: ctdp::PrecedentId::new(uuid(1000 + index as u64)),
                text,
                machine_condition: None,
            }),
        });
        let before = fixture.service.snapshot().expect("snapshot");
        match fixture.handle(request, 4 + index * 2) {
            Ok(_) => accepted += 1,
            Err(error) => {
                assert_eq!(
                    crate::core::app::selfreg::calls::focus::protocol_error(error),
                    quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::BadRequest)
                );
                assert_eq!(before, fixture.service.snapshot().expect("unchanged"));
                break;
            }
        }
    }
    assert!(accepted > 0 && accepted < 100);
    let snapshot = fixture.service.snapshot().expect("snapshot");
    let encoded_bytes: usize = snapshot
        .ctdp
        .precedents(&object(1))
        .expect("precedents")
        .iter()
        .map(|record| {
            serde_json::to_vec(&record.precedent.text)
                .expect("encoded text")
                .len()
                + 256
        })
        .sum();
    assert!(encoded_bytes <= 256 * 1024);
}

#[test]
fn machine_precedent_and_judgment_commit_and_rollback_together() {
    let mut fixture = Fixture::new();
    fixture.setup_running();
    let target = fixture.report(3);
    let request = fixture.allow(target);
    let before = fixture.service.snapshot().expect("snapshot");
    let snapshots = fixture.registry.snapshots();
    let rules_before = snapshots.load();
    let versions = count(&mut fixture.store, "rule_set_versions");
    let events = count(&mut fixture.store, "protocol_events");
    let requests = count(&mut fixture.store, "protocol_requests");
    fixture.store.selfreg().test_execute("CREATE TRIGGER reject_receipt BEFORE UPDATE OF receipt ON protocol_requests BEGIN SELECT RAISE(ABORT,'injected receipt failure'); END;").expect("trigger");
    assert!(matches!(
        fixture.handle(request.clone(), 4),
        Err(Error::Storage { .. })
    ));
    assert_eq!(count(&mut fixture.store, "rule_set_versions"), versions);
    assert_eq!(count(&mut fixture.store, "protocol_events"), events);
    assert_eq!(count(&mut fixture.store, "protocol_requests"), requests);
    assert!(Arc::ptr_eq(
        &before,
        &fixture.service.snapshot().expect("unchanged")
    ));
    assert!(Arc::ptr_eq(&rules_before, &snapshots.load()));
    fixture
        .store
        .selfreg()
        .test_execute("DROP TRIGGER reject_receipt;")
        .expect("remove trigger");
    let outcome = fixture.handle(request.clone(), 5).expect("commit allow");
    assert!(
        outcome
            .publication
            .expect("publication")
            .rules
            .expect("rules")
            .event
            .is_some()
    );
    assert_eq!(count(&mut fixture.store, "rule_set_versions"), versions + 1);
    let after = fixture.service.snapshot().expect("snapshot");
    let precedents = after.ctdp.precedents(&object(1)).expect("precedents");
    let reference = precedents[0]
        .precedent
        .machine_condition
        .as_ref()
        .expect("machine reference");
    assert!(reference.full_name.ends_with("/allowed"));
    assert_eq!(reference.version, 1);
    assert!(after.ctdp.pending(&object(1)).expect("pending").is_empty());
    assert!(matches!(
        after.ctdp.chains()[&object(1)].phase,
        ctdp::ChainPhase::Running(_)
    ));
    let retry = fixture.handle(request, 6).expect("idempotent allow");
    assert_eq!(retry.receipt, outcome.receipt);
    assert!(retry.publication.is_none());
    fixture
        .service
        .rebuild(&mut fixture.store.selfreg())
        .expect("rebuild");
    assert_eq!(after, fixture.service.snapshot().expect("rebuilt"));
}

#[test]
fn forged_machine_reference_cannot_bypass_rule_transaction() {
    let mut fixture = Fixture::new();
    fixture.setup_running();
    let target = fixture.report(3);
    let request = fixture.request(ctdp::UserAction::JudgeAllow {
        target,
        precedent: ctdp::PrecedentChoice::New(ctdp::Precedent {
            id: ctdp::PrecedentId::new(uuid(900)),
            text: "Allowed".to_owned(),
            machine_condition: Some(ctdp::MachineConditionRef {
                full_name: "user.fake.missing".to_owned(),
                version: 1,
            }),
        }),
    });
    assert!(matches!(
        fixture.handle(request, 4),
        Err(Error::MachineCondition)
    ));
    assert_eq!(count(&mut fixture.store, "protocol_requests"), 3);
}

#[test]
fn rebuild_matches_incremental_state_across_objects_and_definition_revisions() {
    let mut fixture = Fixture::new();
    fixture.setup_running();
    fixture.send(ctdp::UserAction::CreateChain(chain(2)), 3);
    fixture.send(ctdp::UserAction::Complete(object(1)), 4);
    let mut updated = chain(1);
    updated.name = "New name".to_owned();
    fixture.send(ctdp::UserAction::UpdateChain(updated), 5);
    fixture.send(
        ctdp::UserAction::CreateReservation(ctdp::ReservationDefinition::new(object(3), object(1))),
        6,
    );
    fixture.send(ctdp::UserAction::ArchiveReservation(object(3)), 7);
    fixture.send(ctdp::UserAction::ArchiveChain(object(2)), 8);
    let snapshot = fixture.service.snapshot().expect("snapshot");
    let rows = &mut fixture.store.selfreg().load_events().expect("events");
    assert!(
        rows.windows(2)
            .all(|pair| (pair[0].object_id, pair[0].id) < (pair[1].object_id, pair[1].id))
    );
    fixture
        .service
        .rebuild(&mut fixture.store.selfreg())
        .expect("rebuild");
    assert_eq!(snapshot, fixture.service.snapshot().expect("rebuilt"));
    assert_eq!(
        snapshot,
        Selfreg::load(&mut fixture.store.selfreg())
            .expect("restart")
            .snapshot()
            .expect("restart snapshot")
    );
    assert_eq!(snapshot.replay_version, REPLAY_VERSION);
    assert_eq!(
        snapshot.ctdp.chains()[&object(1)].definition.name,
        "New name"
    );
}

#[test]
fn unknown_payload_version_invalidates_rebuild_and_blocks_further_writes() {
    let mut fixture = Fixture::new();
    fixture.enable();
    fixture.send(ctdp::UserAction::CreateChain(chain(1)), 1);
    fixture
        .store
        .selfreg()
        .test_execute("UPDATE protocol_events SET payload=json_set(payload,'$.version',2);")
        .expect("future payload");
    assert!(matches!(
        fixture.service.rebuild(&mut fixture.store.selfreg()),
        Err(Error::Storage {
            source: storage::Error::UnsupportedVersion { version: 2 }
        })
    ));
    assert!(matches!(fixture.service.snapshot(), Err(Error::NotLoaded)));
    let request = Request {
        uuid: uuid(999),
        expected_version: 1,
        command: Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid(999),
            action: ctdp::UserAction::CreateChain(chain(2)),
        })),
    };
    assert!(matches!(fixture.handle(request, 2), Err(Error::NotLoaded)));
}

#[test]
fn rsip_events_and_backdated_settlement_replay_with_global_event_order() {
    let mut fixture = Fixture::new();
    fixture.enable();
    let actions = [
        rsip::UserAction::Create(rsip::PolicyDefinition {
            version: 1,
            id: object(7),
            name: "Walk".to_owned(),
            description: "Daily walk".to_owned(),
            kind: rsip::PolicyKind::Active,
            evaluation: rsip::EvaluationMode::Manual,
            strengthenable: None,
        }),
        rsip::UserAction::Light {
            policy: object(7),
            parent: None,
        },
    ];
    for (index, action) in actions.into_iter().enumerate() {
        let snapshot = fixture.service.snapshot().expect("snapshot");
        let id = uuid(700 + index as u64);
        let request = Request {
            uuid: id.clone(),
            expected_version: snapshot.last_event_id,
            command: Command::Rsip(rsip::Command::User(rsip::UserCommand {
                request_uuid: id,
                base_version: snapshot.rsip.version(),
                action,
            })),
        };
        fixture
            .handle(request, 10 + index as i64)
            .expect("policy command");
    }
    let snapshot = fixture.service.snapshot().expect("snapshot");
    let request = Request {
        uuid: uuid(703),
        expected_version: snapshot.last_event_id,
        command: Command::Rsip(rsip::Command::User(rsip::UserCommand {
            request_uuid: uuid(703),
            base_version: snapshot.rsip.version(),
            action: rsip::UserAction::Settle {
                policy: object(7),
                day: common::LogicalDay {
                    date: "2026-11-28".parse().expect("logical date"),
                    start: UtcMillis::new(0),
                    end: UtcMillis::new(86_400_000),
                },
                decision: rsip::SettlementDecision::Satisfied,
            },
        })),
    };
    let mut tomorrow = context(86_400_001);
    tomorrow.logical_day = common::LogicalDay {
        date: "2026-11-29".parse().expect("logical date"),
        start: UtcMillis::new(86_400_000),
        end: UtcMillis::new(172_800_000),
    };
    fixture
        .service
        .handle(
            &mut fixture.store.selfreg(),
            &mut fixture.registry,
            request,
            &tomorrow,
        )
        .expect("backdated settlement");
    let before = fixture.service.snapshot().expect("snapshot");
    assert_eq!(before.rsip.internalized_days(&object(7)).expect("days"), 1);
    fixture
        .service
        .rebuild(&mut fixture.store.selfreg())
        .expect("rebuild");
    assert_eq!(before, fixture.service.snapshot().expect("rebuilt"));
}

#[test]
fn stale_service_cannot_overwrite_committed_events() {
    let mut fixture = Fixture::new();
    fixture.enable();
    let mut stale = Selfreg::load(&mut fixture.store.selfreg()).expect("second service");
    fixture.send(ctdp::UserAction::CreateChain(chain(1)), 1);
    let request = Request {
        uuid: uuid(901),
        expected_version: 0,
        command: Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid(901),
            action: ctdp::UserAction::CreateChain(chain(2)),
        })),
    };
    assert!(matches!(
        stale.handle(
            &mut fixture.store.selfreg(),
            &mut fixture.registry,
            request,
            &context(2)
        ),
        Err(Error::VersionConflict { .. })
    ));
    assert_eq!(count(&mut fixture.store, "protocol_objects"), 1);
}

#[test]
fn commit_failure_discards_protocol_and_rule_publication() {
    let mut fixture = Fixture::new();
    fixture.setup_running();
    let target = fixture.report(3);
    let request = fixture.allow(target);
    let before = fixture.service.snapshot().expect("snapshot");
    let snapshots = fixture.registry.snapshots();
    let rules_before = snapshots.load();
    let versions = count(&mut fixture.store, "rule_set_versions");
    let events = count(&mut fixture.store, "protocol_events");
    let requests = count(&mut fixture.store, "protocol_requests");
    fixture.store.selfreg().test_execute("CREATE TRIGGER invalid_request_source AFTER UPDATE OF receipt ON protocol_requests BEGIN UPDATE protocol_requests SET external_source_id=999 WHERE uuid=NEW.uuid; END; PRAGMA defer_foreign_keys=ON;").expect("deferred failure");
    assert!(matches!(
        fixture.handle(request, 4),
        Err(Error::Storage {
            source: storage::Error::Database { .. }
        })
    ));
    assert_eq!(count(&mut fixture.store, "rule_set_versions"), versions);
    assert_eq!(count(&mut fixture.store, "protocol_events"), events);
    assert_eq!(count(&mut fixture.store, "protocol_requests"), requests);
    assert!(Arc::ptr_eq(
        &before,
        &fixture.service.snapshot().expect("unchanged")
    ));
    assert!(Arc::ptr_eq(&rules_before, &snapshots.load()));
}

#[test]
fn nested_transaction_cannot_publish_before_outer_commit() {
    let mut fixture = Fixture::new();
    fixture.enable();
    let request = fixture.request(ctdp::UserAction::CreateChain(chain(1)));
    let before = fixture.service.snapshot().expect("snapshot");
    fixture
        .store
        .selfreg()
        .test_transaction(|connection| {
            assert!(matches!(
                fixture
                    .service
                    .handle(connection, &mut fixture.registry, request, &context(1)),
                Err(Error::Storage {
                    source: storage::Error::Database { .. }
                })
            ));
        })
        .expect("outer transaction");
    assert_eq!(count(&mut fixture.store, "protocol_objects"), 0);
    assert!(Arc::ptr_eq(
        &before,
        &fixture.service.snapshot().expect("unchanged")
    ));
}

#[test]
fn object_uuid_cannot_be_reused_by_another_protocol() {
    let mut fixture = Fixture::new();
    fixture.enable();
    fixture.send(ctdp::UserAction::CreateChain(chain(1)), 1);
    let before = fixture.service.snapshot().expect("snapshot");
    let request = Request {
        uuid: uuid(999),
        expected_version: before.last_event_id,
        command: Command::Rsip(rsip::Command::User(rsip::UserCommand {
            request_uuid: uuid(999),
            base_version: 0,
            action: rsip::UserAction::Create(rsip::PolicyDefinition {
                version: 1,
                id: object(1),
                name: "Walk".to_owned(),
                description: "Daily walk".to_owned(),
                kind: rsip::PolicyKind::Active,
                evaluation: rsip::EvaluationMode::Manual,
                strengthenable: None,
            }),
        })),
    };
    assert!(matches!(
        fixture.handle(request, 2),
        Err(Error::Storage {
            source: storage::Error::InvalidRecord
        })
    ));
    assert_eq!(count(&mut fixture.store, "protocol_objects"), 1);
    assert_eq!(count(&mut fixture.store, "protocol_requests"), 1);
    assert!(Arc::ptr_eq(
        &before,
        &fixture.service.snapshot().expect("unchanged")
    ));
}

#[test]
fn tray_abandon_is_idempotent_and_stale_requests_cannot_abandon_a_new_session() {
    let mut fixture = Fixture::new();
    fixture.enable();
    fixture.send(ctdp::UserAction::CreateChain(chain(1)), 1);
    fixture.send(
        ctdp::UserAction::Start {
            object: object(1),
            goal: None,
            unit_type: None,
        },
        2,
    );
    let target = tray::Target {
        action: tray::Action::Abandon,
        object: object(1),
        generation: 0,
        version: fixture.service.snapshot().expect("snapshot").last_event_id,
    };
    let tray_request = tray::TrayRequest {
        target: target.clone(),
        uuid: uuid(900),
    };
    let snapshot = fixture.service.snapshot().expect("snapshot");
    let first = fixture
        .handle(
            tray_request
                .clone()
                .prepare(&snapshot, &context(3))
                .expect("prepare"),
            3,
        )
        .expect("abandon");
    let snapshot = fixture.service.snapshot().expect("snapshot");
    let pending = snapshot.ctdp.pending(&object(1)).expect("pending");
    assert_eq!(pending[0].metadata.source, SignalSource::Tray);
    assert!(first.publication.expect("commit").reset_notices.is_empty());
    let repeat = fixture
        .handle(
            tray_request
                .prepare(&snapshot, &context(4))
                .expect("retry prepare"),
            4,
        )
        .expect("retry");
    assert_eq!(repeat.receipt, first.receipt);
    assert!(repeat.publication.is_none());
    let stale = tray::TrayRequest {
        target: target.clone(),
        uuid: uuid(901),
    }
    .prepare(&snapshot, &context(4))
    .expect("prepare stale");
    assert!(matches!(
        fixture.handle(stale, 4),
        Err(Error::VersionConflict { .. })
    ));
    let failed = fixture.send(ctdp::UserAction::JudgeFail(pending[0].target()), 5);
    let notice = failed.publication.expect("committed fail").reset_notices;
    assert_eq!(
        notice,
        vec![toast::ResetNotice {
            object: object(1),
            name: "Chain 1".into(),
            generation: 1
        }]
    );
    fixture.send(
        ctdp::UserAction::Start {
            object: object(1),
            goal: None,
            unit_type: None,
        },
        6,
    );
    let snapshot = fixture.service.snapshot().expect("new session");
    let stale = tray::TrayRequest {
        target,
        uuid: uuid(902),
    }
    .prepare(&snapshot, &context(7))
    .expect("old menu request");
    assert!(matches!(
        fixture.handle(stale, 7),
        Err(Error::VersionConflict { .. })
    ));
    assert!(matches!(
        fixture
            .service
            .snapshot()
            .expect("unchanged session")
            .ctdp
            .chains()[&object(1)]
            .phase,
        ctdp::ChainPhase::Running(_)
    ));
    assert!(
        fixture
            .service
            .snapshot()
            .expect("snapshot")
            .ctdp
            .pending(&object(1))
            .expect("pending")
            .is_empty()
    );
}

#[test]
fn atomic_chain_save_rolls_back_invalid_booking_and_retries_one_receipt() {
    use crate::core::app::selfreg::calls::focus::WriteRequest;
    use quartz_protocol as wire;
    let mut fixture = Fixture::new();
    fixture.enable();
    let request = wire::selfreg::FocusSaveChainRequest {
        request_uuid: wire::selfreg::SelfregRequestUuid(uuid(800).into()),
        expected_version: wire::selfreg::SelfregVersion(0),
        chain: serde_json::from_value(serde_json::json!({
            "version":1,"id":object(1),"name":"Chain","marker":"Desk",
            "task":{"kind":"open"},"observability":"on_computer","default_unit_type":null,"hierarchy":null,
            "monitor":{"version":1,"grace_ms":1000,"conditions":[]}
        })).expect("chain"),
        booking: Some(wire::selfreg::FocusReservationDefinition {
            version: 1, id: wire::selfreg::ProtocolObjectId(object(2).into()),
            target_chain: wire::selfreg::ProtocolObjectId(object(1).into()),
            stages: Vec::new(), per_count_ms: None,
        }),
        archive_booking: None,
    };
    let invalid = Selfreg::wire_request(WriteRequest::Save(request.clone())).expect("wire");
    assert!(fixture.handle(invalid, 1).is_err());
    assert_eq!(count(&mut fixture.store, "protocol_events"), 0);
    assert_eq!(count(&mut fixture.store, "protocol_requests"), 0);
    assert!(
        fixture
            .service
            .snapshot()
            .expect("state")
            .ctdp
            .chains()
            .is_empty()
    );
    let mut request = request;
    request
        .booking
        .as_mut()
        .expect("booking")
        .stages
        .push(wire::selfreg::FocusReservationStage {
            signal: wire::selfreg::FocusStageSignal::StartTask,
            within_ms: None,
        });
    let request = Selfreg::wire_request(WriteRequest::Save(request)).expect("wire");
    let receipt = fixture.handle(request.clone(), 2).expect("save").receipt;
    assert_eq!(receipt.event_ids.len(), 2);
    assert_eq!(fixture.handle(request, 3).expect("retry").receipt, receipt);
    assert_eq!(count(&mut fixture.store, "protocol_events"), 2);
    assert_eq!(count(&mut fixture.store, "protocol_requests"), 1);
    fixture
        .service
        .rebuild(&mut fixture.store.selfreg())
        .expect("replay");
    let state = fixture.service.snapshot().expect("state");
    assert_eq!(state.ctdp.chains().len(), 1);
    assert_eq!(state.ctdp.reservations().len(), 1);
}

fn pure_service() -> Selfreg {
    Selfreg {
        cache: None,
        previews: Default::default(),
        policy_previews: Default::default(),
    }
}

fn pure_rules() -> Arc<quartz_domain::rules::registry::RuleSnapshot> {
    quartz_domain::rules::registry::RuleRegistry::from_state(Default::default())
        .expect("empty registry")
        .snapshots()
        .load()
}

fn pure_loaded(current: &Snapshot) -> LoadedRequest {
    LoadedRequest::Fresh(Box::new(LoadedState {
        current: Arc::new(current.clone()),
        persisted_version: current.last_event_id,
        redactions: Vec::new(),
        focus: None,
        monitor_evidence: None,
        rule_object: None,
        external_source: None,
    }))
}

fn pure_change(current: &Snapshot, command: Command, at: i64) -> Change {
    let request = Request {
        uuid: command.identity().0,
        expected_version: current.last_event_id,
        command,
    };
    match pure_service()
        .decide(
            request,
            "hash".to_owned(),
            pure_loaded(current),
            &pure_rules(),
            &context(at),
        )
        .expect("pure decision")
    {
        Decision::Apply(change) => *change,
        _ => panic!("expected a state transition"),
    }
}

#[test]
fn pure_decide_replays_receipt_before_loading_state_or_checking_version() {
    let receipt = Receipt {
        request_uuid: uuid(501),
        event_ids: vec![8, 9],
        state_version: 9,
    };
    let request = Request {
        uuid: receipt.request_uuid.clone(),
        expected_version: 999,
        command: Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid: receipt.request_uuid.clone(),
            action: ctdp::UserAction::CreateChain(chain(1)),
        })),
    };
    let stored = storage::StoredRequest {
        deleted: false,
        hash: "hash".to_owned(),
        receipt: storage::encode(&receipt).expect("encode receipt"),
    };
    for (hash, deleted) in [("hash", false), ("different", false), ("hash", true)] {
        let loaded = LoadedRequest::Replay(storage::StoredRequest {
            deleted,
            ..stored.clone()
        });
        let result = pure_service().decide(
            request.clone(),
            hash.to_owned(),
            loaded,
            &pure_rules(),
            &context(10),
        );
        match (hash, deleted, result) {
            ("hash", false, Ok(Decision::Replay(actual))) => assert_eq!(actual, receipt),
            ("different", false, Err(Error::RequestConflict))
            | ("hash", true, Err(Error::RequestDeleted)) => {}
            _ => panic!("unexpected replay decision for hash {hash}, deleted {deleted}"),
        }
    }
}

#[test]
fn pure_decide_rejects_stale_versions_and_invalid_commands_without_mutating_inputs() {
    let current = Snapshot::default();
    let request = Request {
        uuid: uuid(502),
        expected_version: 1,
        command: Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid(502),
            action: ctdp::UserAction::Start {
                object: object(1),
                goal: None,
                unit_type: None,
            },
        })),
    };
    assert!(matches!(
        pure_service().decide(
            request.clone(),
            "hash".to_owned(),
            pure_loaded(&current),
            &pure_rules(),
            &context(1)
        ),
        Err(Error::VersionConflict {
            expected: 1,
            actual: 0
        })
    ));
    let request = Request {
        expected_version: 0,
        ..request
    };
    assert!(matches!(
        pure_service().decide(
            request,
            "hash".to_owned(),
            pure_loaded(&current),
            &pure_rules(),
            &context(1)
        ),
        Err(Error::Ctdp { .. })
    ));
    assert_eq!(current, Snapshot::default());
}

#[test]
fn pure_decide_ctdp_creates_starts_and_completes_a_chain() {
    let initial = Snapshot::default();
    let created = pure_change(
        &initial,
        Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid(510),
            action: ctdp::UserAction::CreateChain(chain(1)),
        })),
        1,
    );
    assert_eq!(created.events.len(), 1);
    assert_eq!(created.receipt.request_uuid, uuid(510));
    assert!(initial.ctdp.chains().is_empty());
    let started = pure_change(
        &created.candidate,
        Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid(511),
            action: ctdp::UserAction::Start {
                object: object(1),
                goal: None,
                unit_type: None,
            },
        })),
        2,
    );
    assert!(matches!(
        started.candidate.ctdp.chains()[&object(1)].phase,
        ctdp::ChainPhase::Running(_)
    ));
    let completed = pure_change(
        &started.candidate,
        Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid(512),
            action: ctdp::UserAction::Complete(object(1)),
        })),
        3,
    );
    assert_eq!(
        completed.candidate.ctdp.nodes(&object(1)).expect("nodes"),
        1
    );
    assert!(matches!(
        completed.candidate.ctdp.chains()[&object(1)].phase,
        ctdp::ChainPhase::Ready
    ));
    assert!(completed.reset_notices.is_empty());
}

#[test]
fn pure_decide_rsip_creates_and_lights_a_policy() {
    let initial = Snapshot::default();
    let created = pure_change(
        &initial,
        Command::Rsip(rsip::Command::User(rsip::UserCommand {
            request_uuid: uuid(520),
            base_version: 0,
            action: rsip::UserAction::Create(rsip::PolicyDefinition {
                version: 1,
                id: object(7),
                name: "Walk".to_owned(),
                description: "Daily walk".to_owned(),
                kind: rsip::PolicyKind::Active,
                evaluation: rsip::EvaluationMode::Manual,
                strengthenable: None,
            }),
        })),
        1,
    );
    let lit = pure_change(
        &created.candidate,
        Command::Rsip(rsip::Command::User(rsip::UserCommand {
            request_uuid: uuid(521),
            base_version: created.candidate.rsip.version(),
            action: rsip::UserAction::Light {
                policy: object(7),
                parent: None,
            },
        })),
        2,
    );
    assert!(initial.rsip.policies().is_empty());
    assert!(matches!(
        lit.candidate.rsip.policies()[&object(7)].placement,
        rsip::Placement::Lit { .. }
    ));
    assert_eq!(lit.events.len(), 1);
    assert!(lit.reset_notices.is_empty());
}

#[test]
fn pure_decide_external_heartbeat_has_no_events_or_state_change() {
    use quartz_protocol::selfreg as wire;
    let initial = pure_change(
        &Snapshot::default(),
        Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid(530),
            action: ctdp::UserAction::CreateChain(chain(1)),
        })),
        1,
    )
    .candidate;
    let payload = wire::ExternalSignal::Heartbeat {
        source_id: wire::ExternalSourceId(uuid(900).into()),
        request_uuid: wire::SelfregRequestUuid(uuid(531).into()),
        expected_version: wire::SelfregVersion(0),
        object: None,
        at: 2,
        evidence: wire::ExternalObservation::None {},
    };
    let decision = external::decide(
        &initial,
        &payload,
        SignalSource::External(uuid(900).as_str().parse().expect("source uuid")),
        uuid(531),
        &context(2),
    )
    .expect("heartbeat decision");
    let change = DecisionState {
        current: Arc::new(initial.clone()),
        redactions: Vec::new(),
        request_uuid: uuid(531),
        hash: "heartbeat".to_owned(),
        external_source: Some(1),
        explanation: None,
        light_explanation: None,
        publish: decision.publish,
    }
    .finish(decision.events, None)
    .expect("heartbeat projection");
    assert!(change.events.is_empty());
    assert!(!change.publish);
    assert_eq!(change.candidate, initial);
    assert!(change.receipt.event_ids.is_empty());
    assert_eq!(change.receipt.state_version, initial.last_event_id);
    assert!(change.reset_notices.is_empty());
}

#[test]
fn coordinator_tray_confirmation_preserves_abandon_source() {
    use crate::core::app::selfreg::calls::focus::WriteRequest;
    use quartz_protocol as wire;
    let mut fixture = Fixture::new();
    fixture.enable();
    fixture.send(ctdp::UserAction::CreateChain(chain(1)), 1);
    fixture.send(
        ctdp::UserAction::Start {
            object: object(1),
            goal: None,
            unit_type: None,
        },
        2,
    );
    let snapshot = fixture.service.snapshot().expect("snapshot");
    let state = &snapshot.ctdp.chains()[&object(1)];
    let ctdp::ChainPhase::Running(session) = &state.phase else {
        panic!("running task");
    };
    let request = wire::selfreg::FocusAbandonRequest {
        request_uuid: wire::selfreg::SelfregRequestUuid(uuid(950).into()),
        expected_version: wire::selfreg::SelfregVersion(
            u64::try_from(snapshot.last_event_id).expect("version"),
        ),
        target: wire::selfreg::FocusActivityRef::Task {
            object: wire::selfreg::ProtocolObjectId(object(1).into()),
            generation: wire::selfreg::ChainGeneration(state.generation),
            session_uuid: wire::selfreg::SelfregRequestUuid(session.request_uuid.clone().into()),
        },
        tray_confirmation: true,
    };
    let request = Selfreg::wire_request(WriteRequest::Abandon(request)).expect("confirmed request");
    fixture.handle(request, 3).expect("abandon");
    let snapshot = fixture.service.snapshot().expect("snapshot");
    assert_eq!(
        snapshot.ctdp.pending(&object(1)).expect("pending")[0]
            .metadata
            .source,
        SignalSource::Tray
    );
}
