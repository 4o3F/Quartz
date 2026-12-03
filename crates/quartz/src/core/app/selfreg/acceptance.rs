use super::*;
use crate::{
    ipc::selfreg::ReadRequest,
    store::{Store, query::test_support::QueryFixture, selfreg::Enablement},
};
use diesel::{QueryableByName, RunQueryDsl, connection::SimpleConnection, sql_types::BigInt};
use quartz_domain::capture::{CaptureCore, CaptureEvent, CaptureInput, MonoInstant, Timestamp};
use quartz_domain::selfreg::signal::{ObjectId, Signal, UtcMillis};
use quartz_protocol as wire;
use serde_json::json;
use std::{num::NonZeroU32, sync::atomic::Ordering, time::Duration};

fn object(n: u64) -> ObjectId {
    format!("00000000-0000-4000-8000-{n:012x}")
        .parse()
        .expect("object")
}
fn request(n: u64) -> RequestId {
    format!("10000000-0000-4000-8000-{n:012x}")
        .parse()
        .expect("request")
}
fn ctx(at: i64) -> ctdp::Context {
    let stamp = UtcInstant::try_from(at).expect("UTC");
    let start = at.div_euclid(86_400_000) * 86_400_000;
    ctdp::Context {
        at: UtcMillis::new(at),
        logical_day: ctdp::LogicalDay {
            date: stamp
                .get()
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .date()
                .to_string(),
            start: UtcMillis::new(start),
            end: UtcMillis::new(start + 86_400_000),
        },
    }
}
fn chain(n: u64) -> ctdp::ChainDefinition {
    ctdp::ChainDefinition {
        version: 1,
        id: object(n),
        name: format!("Chain {n}"),
        marker: "Desk".into(),
        task: ctdp::TaskSpec::Open,
        observability: ctdp::Observability::OnComputer,
        default_unit_type: Some("突击".into()),
        hierarchy: Some(
            ctdp::Hierarchy::ternary(NonZeroU32::new(2).expect("levels")).expect("hierarchy"),
        ),
        monitor: Default::default(),
    }
}
struct Harness {
    data: QueryFixture,
    registry: RegistryShell,
    service: Selfreg,
    seq: u64,
    at: i64,
}
impl Harness {
    fn new(mode: Enablement) -> Self {
        let mut data = QueryFixture::new(8);
        data.store.set_selfreg_enabled(mode).expect("setting");
        let registry = RegistryShell::open(
            &mut data.store,
            UtcInstant::try_from(data.start).expect("UTC"),
        )
        .expect("rules");
        let service = data.store.with_selfreg_writer(Selfreg::load).expect("load");
        let at = data.start;
        Self {
            data,
            registry,
            service,
            seq: 100,
            at,
        }
    }
    fn version(&self) -> i64 {
        self.service.snapshot().expect("snapshot").last_event_id
    }
    fn next(&mut self) -> RequestId {
        self.seq += 1;
        request(self.seq)
    }
    fn handle(&mut self, request: Request) -> Result<Outcome, Error> {
        self.data.store.with_selfreg_writer(|conn| {
            self.service
                .handle(conn, &mut self.registry, request, &ctx(self.at))
        })
    }
    fn commit(&mut self, uuid: RequestId, command: Command) -> Outcome {
        let request = Request {
            uuid,
            expected_version: self.version(),
            command,
        };
        let outcome = self.handle(request).expect("accepted operation");
        self.check();
        outcome
    }
    fn user(&mut self, action: ctdp::UserAction) -> Outcome {
        self.at += 1;
        let uuid = self.next();
        self.commit(
            uuid.clone(),
            Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                request_uuid: uuid,
                action,
            })),
        )
    }
    fn signal(&mut self, object: u64, kind: SignalKind, evidence: Evidence) -> Outcome {
        self.at += 1;
        let uuid = self.next();
        self.commit(
            uuid.clone(),
            Command::Ctdp(ctdp::Command::Signal(Signal {
                source: SignalSource::User,
                kind,
                object: Some(self::object(object)),
                at: UtcMillis::new(self.at),
                request_uuid: uuid,
                evidence,
            })),
        )
    }
    fn policy(&mut self, action: rsip::UserAction) -> Outcome {
        self.at += 1;
        let uuid = self.next();
        let version = self.service.snapshot().expect("snapshot").rsip.version();
        self.commit(
            uuid.clone(),
            Command::Rsip(rsip::Command::User(rsip::UserCommand {
                request_uuid: uuid,
                base_version: version,
                action,
            })),
        )
    }
    fn start(&mut self, n: u64) {
        self.user(ctdp::UserAction::Start {
            object: object(n),
            goal: Some("明确目标".into()),
            unit_type: None,
        });
    }
    fn pending(&self, n: u64) -> ctdp::JudgmentTarget {
        self.service
            .snapshot()
            .expect("snapshot")
            .ctdp
            .pending(&object(n))
            .expect("pending")[0]
            .target()
    }
    fn read(&mut self, request: ReadRequest) -> serde_json::Value {
        request
            .execute(
                &mut self.data.store,
                Some(self.service.snapshot().expect("snapshot")),
                &ctx(self.at),
            )
            .expect("IPC view")
    }
    fn views(&mut self) -> Vec<serde_json::Value> {
        vec![
            self.read(ReadRequest::Chains(wire::selfreg::FocusChainsRequest {
                archived: Some(wire::selfreg::FocusArchiveFilter::All),
                after: None,
                limit: None,
            })),
            self.read(ReadRequest::Tree(wire::selfreg::PolicyTreeRequest {})),
            self.read(ReadRequest::Library(wire::selfreg::PolicyLibraryRequest {
                archived: None,
                after: None,
                limit: None,
            })),
        ]
    }
    fn check(&mut self) {
        let incremental = self.service.snapshot().expect("incremental");
        let mut stored = self
            .data
            .store
            .with_selfreg_writer(storage::load_events)
            .expect("events");
        stored.sort_by_key(|e| e.id);
        let ctdp = ctdp::replay(stored.iter().filter_map(|e| match &e.event {
            Event::Ctdp(e) => Some(e),
            _ => None,
        }))
        .expect("pure ctdp replay");
        let rsip = rsip::replay(stored.iter().filter_map(|e| match &e.event {
            Event::Rsip(e) => Some(e),
            _ => None,
        }))
        .expect("pure rsip replay");
        assert_eq!(incremental.ctdp, ctdp);
        assert_eq!(incremental.rsip, rsip);
        let views = self.views();
        let chains: wire::selfreg::FocusChainsResponse =
            serde_json::from_value(views[0].clone()).expect("chains");
        for row in chains.chains {
            let id: ObjectId = match row.definition {
                wire::selfreg::FocusDefinitionView::Chain { definition } => {
                    definition.id.to_string()
                }
                wire::selfreg::FocusDefinitionView::Reservation { definition } => {
                    definition.id.to_string()
                }
            }
            .parse()
            .expect("object");
            assert_eq!(row.node_number, incremental.ctdp.nodes(&id).expect("nodes"));
            assert_eq!(
                row.generation.0,
                incremental.ctdp.generation(&id).expect("generation")
            );
            assert_eq!(
                row.pending.len(),
                incremental.ctdp.pending(&id).expect("pending").len()
            );
            assert_eq!(
                row.precedents.len(),
                incremental.ctdp.precedents(&id).expect("precedents").len()
            );
        }
        let tree: wire::selfreg::PolicyTreeResponse =
            serde_json::from_value(views[1].clone()).expect("tree");
        assert_eq!(
            tree.nodes
                .iter()
                .map(|r| (
                    r.policy.definition.id.to_string(),
                    r.depth as usize,
                    r.policy.internalized_days
                ))
                .collect::<Vec<_>>(),
            incremental
                .rsip
                .tree()
                .iter()
                .map(|r| (
                    r.policy.definition.id.to_string(),
                    r.depth,
                    r.policy.internalized_days
                ))
                .collect::<Vec<_>>()
        );
        self.data
            .store
            .with_selfreg_writer(|conn| self.service.rebuild(conn))
            .expect("cache discarded and rebuilt");
        let rebuilt = self.service.snapshot().expect("rebuilt");
        assert_eq!(incremental, rebuilt);
        assert!(!Arc::ptr_eq(&incremental, &rebuilt));
        assert_eq!(views, self.views());
    }
    fn monitor_report(&mut self, n: u64) {
        self.at += 1;
        let uuid = self.next();
        let signal = Signal {
            source: SignalSource::Monitor,
            kind: SignalKind::ReportSuspected,
            object: Some(object(n)),
            at: UtcMillis::new(self.at),
            request_uuid: uuid.clone(),
            evidence: Evidence::None,
        };
        self.commit(
            uuid,
            Command::Monitor(Box::new(MonitorCandidate {
                kind: CaptureFactKind::Interval,
                task: None,
                committed_ids: None,
                barrier: CaptureBarrier {
                    run: RunId::new(1),
                    sequence: 8,
                },
                first: RowId::from_persisted(1),
                last: RowId::from_persisted(2),
                signal,
                expected_version: self.version(),
            })),
        );
    }
    fn allow_text(&mut self, n: u64, precedent: ctdp::PrecedentChoice) {
        self.user(ctdp::UserAction::JudgeAllow {
            target: self.pending(n),
            precedent,
        });
    }
    fn machine_allow(&mut self, n: u64) {
        let suspect = self.pending(n);
        let id = self
            .data
            .store
            .with_selfreg_writer(|conn| {
                storage::suspect_event_id(conn, &suspect.object, suspect.suspect.as_str())
            })
            .expect("event id");
        let request: wire::selfreg::FocusPreviewAllowRequest = serde_json::from_value(json!({"expected_version":self.version(),"suspect":{"object":object(n),"generation":suspect.generation,"event_id":id},"scope":"application","precedent":{"kind":"new","id":object(901),"text":"资料核对","machine_condition":{"id":"lookup","label":"Lookup","mode":"all","when":[{"field":"app.exe_name","op":"equals","value":"app-1.exe"}],"caps":{"continuous_ms":60000,"cumulative_ms":120000}}}})).expect("preview request");
        let input = self
            .service
            .preview_focus(
                &mut self.data.store,
                &self.registry,
                request.clone(),
                &ctx(self.at),
            )
            .expect("prepare preview");
        let mut reader = self.data.store.take_query_reader();
        let mut job =
            crate::query::selfreg_preview::Job::start(&mut reader, input).expect("preview");
        let ready = job.ready();
        let response = loop {
            if let Some(response) = job.advance().expect("batch") {
                break response;
            }
        };
        self.data
            .store
            .return_query_reader(job.finish().expect("finish"));
        ready.store(true, Ordering::Release);
        self.at += 1;
        let uuid = self.next();
        let allow = wire::selfreg::FocusJudgeAllowRequest {
            request_uuid: wire::selfreg::SelfregRequestUuid(uuid.clone().into()),
            expected_version: request.expected_version,
            suspect: request.suspect,
            precedent: request.precedent,
            scope: request.scope,
            preview_token: Some(response.token),
        };
        self.commit(
            uuid,
            Command::Focus(Box::new(
                crate::ipc::selfreg::focus::WriteRequest::JudgeAllow(allow),
            )),
        );
    }
}
fn text_precedent(n: u64) -> ctdp::PrecedentChoice {
    ctdp::PrecedentChoice::New(ctdp::Precedent {
        id: ctdp::PrecedentId::new(request(n)),
        text: "一次允许".into(),
        machine_condition: None,
    })
}
fn definition(n: u64) -> rsip::PolicyDefinition {
    rsip::PolicyDefinition {
        version: 1,
        id: object(n),
        name: format!("Policy {n}"),
        description: "每日要求".into(),
        kind: rsip::PolicyKind::Passive,
        evaluation: rsip::EvaluationMode::Manual,
        strengthenable: None,
    }
}
fn logical_day(context: &ctdp::Context) -> rsip::LogicalDay {
    rsip::LogicalDay {
        date: context.logical_day.date.clone(),
        start: context.logical_day.start,
        end: context.logical_day.end,
    }
}

#[test]
fn scripted_ctdp_rsip_views_match_incremental_replay_and_discarded_cache_after_each_write() {
    let mut h = Harness::new(Enablement::Enabled);
    let mut definition = chain(1);
    definition
        .hierarchy
        .as_mut()
        .expect("hierarchy")
        .requirements = vec![ctdp::LevelRequirements {
        level: NonZeroU32::new(1).expect("level"),
        requirements: vec![ctdp::GroupRequirement::UnitTypeTarget {
            unit_type: "突击".into(),
            count: NonZeroU32::new(1).expect("count"),
        }],
    }];
    h.user(ctdp::UserAction::CreateChain(definition));
    let mut off_computer = chain(2);
    off_computer.observability = ctdp::Observability::OffComputer;
    h.user(ctdp::UserAction::CreateChain(off_computer));
    let mut reservation = ctdp::ReservationDefinition::two_stage(object(3), object(1));
    reservation.stages[0].within = Some(Duration::from_millis(50));
    reservation.per_count = Some(Duration::from_millis(5));
    h.user(ctdp::UserAction::CreateReservation(reservation));
    h.start(2);
    h.signal(
        3,
        SignalKind::Reserve {
            count: NonZeroU32::new(2),
        },
        Evidence::None,
    );
    h.signal(3, SignalKind::Immediate, Evidence::None);
    h.signal(
        1,
        SignalKind::Start {
            goal: Some("参数化目标".into()),
        },
        Evidence::None,
    );
    let snapshot = h.service.snapshot().expect("running");
    let ctdp::ChainPhase::Running(session) = &snapshot.ctdp.chains()[&object(1)].phase else {
        panic!("running");
    };
    assert_eq!(
        session.task,
        ctdp::TaskSpec::Fixed {
            duration: Duration::from_millis(10)
        }
    );
    assert_eq!(session.unit_type.as_deref(), Some("突击"));
    h.at += 10;
    h.user(ctdp::UserAction::Complete(object(1)));
    h.user(ctdp::UserAction::Complete(object(2)));
    assert_eq!(
        h.service
            .snapshot()
            .expect("snapshot")
            .ctdp
            .nodes(&object(3))
            .expect("reservation nodes"),
        1
    );
    h.start(1);
    h.monitor_report(1);
    h.allow_text(1, text_precedent(900));
    let mut external = External::new(&mut h);
    external.report(&mut h);
    h.allow_text(
        1,
        ctdp::PrecedentChoice::Existing(ctdp::PrecedentId::new(request(900))),
    );
    assert_eq!(
        h.service
            .snapshot()
            .expect("snapshot")
            .ctdp
            .precedents(&object(1))
            .expect("precedents")[0]
            .reuse_count,
        1
    );
    h.signal(1, SignalKind::ReportSuspected, Evidence::None);
    h.machine_allow(1);
    h.user(ctdp::UserAction::Abandon(object(1)));
    h.user(ctdp::UserAction::JudgeFail(h.pending(1)));
    let snapshot = h.service.snapshot().expect("reset");
    assert_eq!(snapshot.ctdp.generation(&object(1)).expect("generation"), 1);
    assert!(
        snapshot
            .ctdp
            .precedents(&object(1))
            .expect("new precedents")
            .is_empty()
    );
    assert_eq!(snapshot.ctdp.nodes(&object(2)).expect("other chain"), 1);
    h.start(1);
    h.user(ctdp::UserAction::Complete(object(1)));
    let snapshot = h.service.snapshot().expect("nodes");
    let groups = snapshot.ctdp.current_groups(&object(1)).expect("groups");
    assert!(matches!(
        &groups[0].requirements[0],
        ctdp::RequirementProgress::UnitTypeTarget { completed: 1, .. }
    ));
    h.policy(rsip::UserAction::Create(self::definition(10)));
    h.policy(rsip::UserAction::Create(self::definition(11)));
    h.policy(rsip::UserAction::Light {
        policy: object(10),
        parent: None,
    });
    let first_day = logical_day(&ctx(h.at));
    h.at += 86_400_000;
    h.policy(rsip::UserAction::Settle {
        policy: object(10),
        day: first_day,
        decision: rsip::SettlementDecision::Satisfied,
    });
    h.policy(rsip::UserAction::Light {
        policy: object(11),
        parent: Some(object(10)),
    });
    let preview = h
        .service
        .snapshot()
        .expect("tree")
        .rsip
        .preview_extinguish(&object(10))
        .expect("preview");
    assert_eq!(preview.policies, vec![object(10), object(11)]);
    h.policy(rsip::UserAction::Extinguish(preview));
    h.at += 86_400_000;
    h.policy(rsip::UserAction::Light {
        policy: object(10),
        parent: None,
    });
    assert_eq!(
        h.service
            .snapshot()
            .expect("tree")
            .rsip
            .internalized_days(&object(10))
            .expect("days"),
        1
    );
}

#[derive(Default)]
struct Secrets;
impl crate::selfreg_external::crypto::SecretProvider for Secrets {
    fn generate(
        &mut self,
    ) -> Result<
        crate::selfreg_external::crypto::SecretKey,
        crate::selfreg_external::crypto::CryptoError,
    > {
        let mut key = crate::selfreg_external::crypto::SecretKey::empty();
        key.bytes_mut().fill(0x42);
        Ok(key)
    }
    fn protect(
        &self,
        key: &crate::selfreg_external::crypto::SecretKey,
    ) -> Result<Vec<u8>, crate::selfreg_external::crypto::CryptoError> {
        Ok(key.bytes().iter().map(|b| b ^ 0xa5).collect())
    }
    fn unprotect(
        &self,
        bytes: &[u8],
    ) -> Result<
        crate::selfreg_external::crypto::SecretKey,
        crate::selfreg_external::crypto::CryptoError,
    > {
        if bytes.len() != 32 {
            return Err(crate::selfreg_external::crypto::CryptoError);
        }
        let mut key = crate::selfreg_external::crypto::SecretKey::empty();
        for (out, input) in key.bytes_mut().iter_mut().zip(bytes) {
            *out = input ^ 0xa5;
        }
        Ok(key)
    }
}
struct External {
    registry: crate::selfreg_external::Registry<Secrets>,
    source: wire::selfreg::ExternalSourceId,
}
impl External {
    fn new(h: &mut Harness) -> Self {
        let mut registry = crate::selfreg_external::Registry::new(Secrets).expect("registry");
        let uuid = h.next();
        let create = wire::selfreg::SignalSourcesCreateRequest {
            request_uuid: wire::selfreg::SelfregRequestUuid(uuid.into()),
            expected_version: wire::selfreg::SELFREG_CREATE_VERSION,
            name: "Acceptance detector".into(),
            scopes: wire::selfreg::ExternalSourceScope {
                kinds: vec![wire::selfreg::ExternalSignalKind::Report],
                objects: vec![wire::selfreg::ProtocolObjectId(object(1).into())],
            },
            rate: wire::selfreg::ExternalSourceRate {
                max_requests: NonZeroU32::new(100).expect("rate"),
                window_seconds: NonZeroU32::new(60).expect("window"),
            },
        };
        let source = h
            .data
            .store
            .with_selfreg_writer(|conn| registry.create(conn, &create, h.at))
            .expect("source")
            .receipt
            .source_id;
        Self { registry, source }
    }
    fn signed(&self, h: &Harness, uuid: &RequestId, kind: &str) -> wire::selfreg::SignedSignal {
        use hmac::{KeyInit, Mac};
        let snapshot = h.service.snapshot().expect("snapshot");
        let session = match &snapshot.ctdp.chains()[&object(1)].phase {
            ctdp::ChainPhase::Running(s) | ctdp::ChainPhase::AwaitingJudgment(s) => s,
            _ => panic!("session"),
        };
        let body = json!({"source_id":self.source,"request_uuid":uuid,"kind":kind,"expected_version":h.version(),"object":object(1),"at":h.at,"evidence":{"kind":"present"},"target":{"kind":"task","object":object(1),"generation":snapshot.ctdp.generation(&object(1)).expect("generation"),"session_uuid":session.request_uuid}}).to_string();
        let timestamp = (h.at / 1000).to_string();
        let frame = format!("POST\n/signal/report\n{timestamp}\n{body}");
        let mut mac = hmac::Hmac::<Sha256>::new_from_slice(&[0x42; 32]).expect("key");
        mac.update(frame.as_bytes());
        wire::selfreg::SignedSignal {
            source_id: self.source.clone(),
            request_uuid: wire::selfreg::SelfregRequestUuid(uuid.clone().into()),
            timestamp: wire::selfreg::SignalTimestamp::try_from(timestamp).expect("timestamp"),
            body,
            signature: wire::selfreg::SignalSignature::try_from(quartz_domain::text::encode_hex(
                &mac.finalize().into_bytes(),
            ))
            .expect("signature"),
        }
    }
    fn verify(
        &mut self,
        h: &mut Harness,
        signed: &wire::selfreg::SignedSignal,
    ) -> Result<crate::selfreg_external::VerifiedSignal, crate::selfreg_external::Error> {
        h.data.store.with_selfreg_writer(|conn| {
            self.registry.verify(
                conn,
                wire::Op::SignalReport,
                signed,
                crate::selfreg_external::AuthTime {
                    utc_ms: h.at,
                    mono: MonoInstant::from_millis(h.at.saturating_sub(h.data.start) as u64),
                },
            )
        })
    }
    fn report(&mut self, h: &mut Harness) -> (wire::selfreg::SignedSignal, Receipt) {
        h.at += 1;
        let uuid = h.next();
        let signed = self.signed(h, &uuid, "report");
        let verified = self.verify(h, &signed).expect("verified");
        let receipt = h
            .commit(uuid, Command::External(Box::new(verified)))
            .receipt;
        (signed, receipt)
    }
}
#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    count: i64,
}
fn count(store: &mut Store, table: &str) -> i64 {
    store.with_selfreg_writer(|conn| {
        diesel::sql_query(format!("SELECT count(*) AS count FROM {table}"))
            .get_result::<Count>(conn)
            .expect("count")
            .count
    })
}

#[test]
fn disabled_simulated_capture_has_no_protocol_data_deadlines_or_notification_intent() {
    let mut h = Harness::new(Enablement::Disabled);
    let base = h.data.start;
    let at = |delta| Timestamp {
        mono: MonoInstant::from_millis(delta),
        utc: UtcInstant::try_from(base + delta as i64).expect("UTC"),
    };
    let mut core = CaptureCore::start(RunId::new(2), at(0))
        .expect("capture")
        .core;
    let rules = h.registry.snapshots().load();
    for delta in [1, 1000, 3000, 30000, 60000] {
        let _ = core
            .step(CaptureInput {
                at: at(delta),
                event: CaptureEvent::Wake,
                rules: rules.clone(),
            })
            .expect("simulated capture step");
    }
    let uuid = h.next();
    assert!(matches!(
        h.handle(Request {
            uuid: uuid.clone(),
            expected_version: 0,
            command: Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                request_uuid: uuid,
                action: ctdp::UserAction::CreateChain(chain(1))
            }))
        }),
        Err(Error::Disabled)
    ));
    for table in [
        "protocol_objects",
        "protocol_events",
        "protocol_requests",
        "external_sources",
    ] {
        assert_eq!(count(&mut h.data.store, table), 0, "{table}");
    }
    assert!(
        h.data
            .store
            .with_selfreg_writer(|conn| h.service.deadlines(conn))
            .expect("deadlines")
            .is_empty()
    );
    let mut deadlines = crate::core::app::deadlines::AppDeadlines::default();
    deadlines.replace_protocol(Vec::new()).expect("deadlines");
    assert_eq!(deadlines.next(at(60000)).expect("empty"), None);
    let publication = crate::core::app::SelfregPublication::disabled(0);
    assert_eq!(
        publication.settings.enabled,
        wire::settings::SelfregEnabled::Disabled
    );
    assert!(publication.snapshot.is_none());
    assert_eq!(
        publication.intent,
        crate::core::app::SelfregIntent::Snapshot
    );
}

#[test]
fn running_task_and_monitor_grace_only_schedule_one_shot_deadlines() {
    use crate::core::app::deadlines::AppDeadlines;
    use quartz_domain::capture::{AvailabilityReason, OpenAvailability, SegmentId, StopReason};
    let mut h = Harness::new(Enablement::Enabled);
    let mut definition = chain(1);
    definition.task = ctdp::TaskSpec::Fixed {
        duration: Duration::from_secs(60),
    };
    definition.monitor.conditions = vec![ctdp::MonitorCondition::Locked {
        after: Duration::from_millis(1),
    }];
    h.user(ctdp::UserAction::CreateChain(definition));
    h.start(1);
    let original = h
        .data
        .store
        .with_selfreg_writer(|conn| h.service.deadlines(conn))
        .expect("deadline");
    assert_eq!(original.len(), 1);
    let base = h.data.start;
    let now = |delta| Timestamp {
        mono: MonoInstant::from_millis(delta),
        utc: UtcInstant::try_from(base + delta as i64).expect("UTC"),
    };
    let mut deadlines = AppDeadlines::default();
    for _ in 0..10 {
        deadlines
            .replace_protocol(original.clone())
            .expect("replace");
        assert_eq!(
            deadlines.next(now(2)).expect("next"),
            Some(MonoInstant::from_millis(60002))
        );
    }
    let plan = monitor::Plan::build(
        &mut h.data.store,
        &h.service.snapshot().expect("snapshot"),
        h.registry.snapshots().load(),
    )
    .expect("plan");
    let mut monitor = monitor::Monitor::new(plan, &mut deadlines);
    let input = || quartz_domain::capture::MonitoringInput {
        trusted: true,
        required_batch: 8,
        interval: None,
        fields: None,
        availability: vec![OpenAvailability {
            id: RowId::from_persisted(1),
            segment: SegmentId::from_persisted(1),
            idle: None,
            reason: AvailabilityReason::Stopped(StopReason::Locked),
            start: now(2),
        }],
    };
    for delta in [2, 100, 1000, 10000, 15002] {
        assert!(
            monitor
                .observe(
                    input(),
                    now(delta),
                    CaptureBarrier {
                        run: RunId::new(1),
                        sequence: 8
                    },
                    &mut deadlines
                )
                .expect("monitor")
                .is_empty()
        );
        assert_eq!(
            deadlines.next(now(delta)).expect("grace"),
            Some(MonoInstant::from_millis(15003))
        );
    }
    assert_eq!(
        monitor
            .observe(
                input(),
                now(15003),
                CaptureBarrier {
                    run: RunId::new(1),
                    sequence: 8
                },
                &mut deadlines
            )
            .expect("due")
            .len(),
        1
    );
    assert!(
        monitor
            .observe(
                input(),
                now(15004),
                CaptureBarrier {
                    run: RunId::new(1),
                    sequence: 8
                },
                &mut deadlines
            )
            .expect("one episode")
            .is_empty()
    );
    assert_eq!(
        deadlines.next(now(15004)).expect("task only"),
        Some(MonoInstant::from_millis(60002))
    );
    assert_eq!(deadlines.protocol_due(now(60002)).len(), 1);
    assert!(deadlines.protocol_due(now(60003)).is_empty());
}

#[test]
fn authenticated_external_replay_is_idempotent_and_cannot_confirm_a_judgment() {
    let mut h = Harness::new(Enablement::Enabled);
    h.user(ctdp::UserAction::CreateChain(chain(1)));
    h.start(1);
    let mut source = External::new(&mut h);
    let (signed, receipt) = source.report(&mut h);
    let events = count(&mut h.data.store, "protocol_events");
    let verified = source.verify(&mut h, &signed).expect("repeat signature");
    let prepared = external::request(verified).expect("request");
    let repeated = h.handle(prepared).expect("idempotent");
    assert_eq!(receipt, repeated.receipt);
    assert!(repeated.publication.is_none());
    assert_eq!(count(&mut h.data.store, "protocol_events"), events);
    let snapshot = h.service.snapshot().expect("snapshot");
    let pending = snapshot.ctdp.pending(&object(1)).expect("pending");
    assert_eq!(pending.len(), 1);
    assert!(matches!(
        pending[0].metadata.source,
        SignalSource::External(_)
    ));
    assert_eq!(snapshot.ctdp.generation(&object(1)).expect("generation"), 0);
    for kind in ["judge_fail", "judge_allow", "extinguish", "settle"] {
        let uuid = h.next();
        let rejected = source.signed(&h, &uuid, kind);
        assert!(matches!(
            source.verify(&mut h, &rejected),
            Err(crate::selfreg_external::Error::Rejected)
        ));
    }
    assert_eq!(count(&mut h.data.store, "protocol_events"), events);
    h.allow_text(1, text_precedent(900));
    assert!(
        h.service
            .snapshot()
            .expect("judged")
            .ctdp
            .pending(&object(1))
            .expect("pending")
            .is_empty()
    );
}

#[test]
fn deleting_or_clipping_evidence_keeps_judgments_and_marks_ipc_evidence_deleted() {
    for (start, end) in [(0, 1000), (250, 750)] {
        let mut h = Harness::new(Enablement::Enabled);
        h.at += 10000;
        h.user(ctdp::UserAction::CreateChain(chain(1)));
        h.start(1);
        h.monitor_report(1);
        h.allow_text(1, text_precedent(900));
        h.monitor_report(1);
        let before = h.service.snapshot().expect("snapshot");
        let events = count(&mut h.data.store, "protocol_events");
        h.data
            .store
            .delete_range(
                quartz_domain::facts::QueryRange {
                    start: h.data.start + start,
                    end: h.data.start + end,
                },
                UtcInstant::try_from(h.at + 86400000).expect("now"),
            )
            .expect("delete facts");
        h.data
            .store
            .with_selfreg_writer(|conn| h.service.rebuild(conn))
            .expect("rebuild");
        let after = h.service.snapshot().expect("snapshot");
        assert_eq!(before.ctdp, after.ctdp);
        assert_eq!(before.rsip, after.rsip);
        assert!(after.incomplete.is_empty());
        assert!(count(&mut h.data.store, "protocol_events") >= events);
        let view = h.read(ReadRequest::Get(wire::selfreg::FocusGetRequest {
            object: wire::selfreg::ProtocolObjectId(object(1).into()),
        }));
        assert_eq!(view["state"]["pending"][0]["evidence"]["kind"], "deleted");
        assert_eq!(view["state"]["precedents"][0]["text"], "一次允许");
        let history = h.read(ReadRequest::FocusHistory(
            wire::selfreg::FocusHistoryRequest {
                object: Some(wire::selfreg::ProtocolObjectId(object(1).into())),
                after: None,
                limit: None,
            },
        ));
        assert!(
            history["events"]
                .as_array()
                .expect("events")
                .iter()
                .any(|e| e["kind"] == "judged_allow")
        );
        assert!(
            history["events"]
                .as_array()
                .expect("events")
                .iter()
                .any(|e| e["kind"] == "violation_suspected" && e["evidence"]["kind"] == "deleted")
        );
        assert_eq!(history["history_complete"], true);
    }
}

#[test]
fn protocol_event_deletion_keeps_definitions_tombstones_receipts_and_rebuilds_partial_history() {
    let mut h = Harness::new(Enablement::Enabled);
    h.at += 10000;
    h.user(ctdp::UserAction::CreateChain(chain(1)));
    h.at += 1;
    let start_at = h.at;
    let uuid = h.next();
    let start = Request {
        uuid: uuid.clone(),
        expected_version: h.version(),
        command: Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid,
            action: ctdp::UserAction::Start {
                object: object(1),
                goal: None,
                unit_type: None,
            },
        })),
    };
    h.handle(start.clone()).expect("start");
    h.monitor_report(1);
    h.data
        .store
        .delete_range(
            quartz_domain::facts::QueryRange {
                start: start_at,
                end: start_at + 1,
            },
            UtcInstant::try_from(h.at + 86400000).expect("now"),
        )
        .expect("delete event");
    h.data
        .store
        .with_selfreg_writer(|conn| h.service.rebuild(conn))
        .expect("partial rebuild");
    let snapshot = h.service.snapshot().expect("snapshot");
    assert!(snapshot.incomplete.contains(&object(1)));
    assert_eq!(count(&mut h.data.store, "protocol_objects"), 1);
    assert!(matches!(h.handle(start), Err(Error::RequestDeleted)));
    let view = h.read(ReadRequest::Get(wire::selfreg::FocusGetRequest {
        object: wire::selfreg::ProtocolObjectId(object(1).into()),
    }));
    assert_eq!(view["state"]["history_complete"], false);
    assert_eq!(view["state"]["node_number"], 0);
    let uuid = h.next();
    let command = Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
        request_uuid: uuid.clone(),
        action: ctdp::UserAction::Start {
            object: object(1),
            goal: None,
            unit_type: None,
        },
    }));
    assert!(matches!(
        h.handle(Request {
            uuid,
            expected_version: h.version(),
            command
        }),
        Err(Error::HistoryIncomplete)
    ));
    let before = h.service.snapshot().expect("before");
    h.data
        .store
        .with_selfreg_writer(|conn| h.service.rebuild(conn))
        .expect("again");
    assert_eq!(before, h.service.snapshot().expect("same"));
}

#[test]
fn deletion_failure_rolls_back_facts_protocol_receipts_and_redaction_markers() {
    let mut h = Harness::new(Enablement::Enabled);
    h.user(ctdp::UserAction::CreateChain(chain(1)));
    h.start(1);
    h.monitor_report(1);
    let before = h.service.snapshot().expect("before");
    let counts = [
        count(&mut h.data.store, "intervals"),
        count(&mut h.data.store, "protocol_events"),
        count(&mut h.data.store, "protocol_requests"),
    ];
    h.data.store.with_selfreg_writer(|conn| conn.batch_execute("CREATE TRIGGER fail_redaction BEFORE INSERT ON protocol_events WHEN NEW.kind=25 BEGIN SELECT RAISE(ABORT,'acceptance rollback'); END;")).expect("trigger");
    assert!(
        h.data
            .store
            .delete_range(
                quartz_domain::facts::QueryRange {
                    start: h.data.start,
                    end: h.at + 1
                },
                UtcInstant::try_from(h.at + 86400000).expect("now")
            )
            .is_err()
    );
    assert_eq!(
        counts,
        [
            count(&mut h.data.store, "intervals"),
            count(&mut h.data.store, "protocol_events"),
            count(&mut h.data.store, "protocol_requests")
        ]
    );
    h.data
        .store
        .with_selfreg_writer(|conn| h.service.rebuild(conn))
        .expect("unchanged");
    assert_eq!(before, h.service.snapshot().expect("snapshot"));
}

#[test]
fn missing_creation_and_definition_events_keep_latest_configuration_and_archived_status() {
    let mut h = Harness::new(Enablement::Enabled);
    h.at += 10000;
    h.user(ctdp::UserAction::CreateChain(chain(1)));
    let created = h.at;
    let mut latest = chain(1);
    latest.name = "Retained definition".into();
    h.user(ctdp::UserAction::UpdateChain(latest));
    h.user(ctdp::UserAction::ArchiveChain(object(1)));
    h.data
        .store
        .delete_range(
            quartz_domain::facts::QueryRange {
                start: created,
                end: created + 2,
            },
            UtcInstant::try_from(h.at + 86400000).expect("now"),
        )
        .expect("delete creation and update");
    h.data
        .store
        .with_selfreg_writer(|conn| h.service.rebuild(conn))
        .expect("retained config rebuild");
    let snapshot = h.service.snapshot().expect("snapshot");
    assert_eq!(
        snapshot.ctdp.chains()[&object(1)].definition.name,
        "Retained definition"
    );
    assert_eq!(
        snapshot.ctdp.chains()[&object(1)].status,
        ctdp::DefinitionStatus::Archived
    );
    assert_eq!(snapshot.ctdp.chains()[&object(1)].configuration_version, 3);
    assert!(snapshot.incomplete.contains(&object(1)));
}

#[test]
fn deleted_reservation_creation_recovers_under_an_archived_chain() {
    let mut h = Harness::new(Enablement::Enabled);
    h.user(ctdp::UserAction::CreateChain(chain(1)));
    h.at += 86_400_000;
    h.user(ctdp::UserAction::CreateReservation(
        ctdp::ReservationDefinition::new(object(2), object(1)),
    ));
    let day = ctx(h.at).logical_day;
    h.at += 86_400_000;
    h.user(ctdp::UserAction::ArchiveChain(object(1)));
    let before = h.service.snapshot().expect("before deletion");
    h.data
        .store
        .delete_range(
            quartz_domain::facts::QueryRange {
                start: day.start.get(),
                end: day.end.get(),
            },
            UtcInstant::try_from(h.at).expect("now"),
        )
        .expect("delete reservation creation day");
    h.data
        .store
        .with_selfreg_writer(|conn| h.service.rebuild(conn))
        .expect("rebuild under archived parent");
    let rebuilt = h.service.snapshot().expect("rebuilt");
    assert_eq!(rebuilt.ctdp, before.ctdp);
    assert_eq!(
        rebuilt.ctdp.chains()[&object(1)].status,
        ctdp::DefinitionStatus::Archived
    );
    assert!(rebuilt.incomplete.contains(&object(2)));
    let reloaded = h
        .data
        .store
        .with_selfreg_writer(Selfreg::load)
        .expect("startup load");
    assert_eq!(rebuilt, reloaded.snapshot().expect("reloaded"));
}

#[test]
fn deleted_extinguish_events_mark_all_descendants_history_incomplete() {
    for settlement in [false, true] {
        let mut h = Harness::new(Enablement::Enabled);
        for n in 10..=13 {
            h.policy(rsip::UserAction::Create(definition(n)));
        }
        for (n, parent) in [(10, None), (11, Some(10)), (12, Some(11))] {
            h.at += 86_400_000;
            h.policy(rsip::UserAction::Light {
                policy: object(n),
                parent: parent.map(object),
            });
        }
        let settled_day = logical_day(&ctx(h.at));
        h.at += 86_400_000;
        if settlement {
            h.policy(rsip::UserAction::Settle {
                policy: object(10),
                day: settled_day,
                decision: rsip::SettlementDecision::Unsatisfied {
                    action: rsip::UnmetAction::Extinguish,
                },
            });
        } else {
            let preview = h
                .service
                .snapshot()
                .expect("snapshot")
                .rsip
                .preview_extinguish(&object(10))
                .expect("preview");
            h.policy(rsip::UserAction::Extinguish(preview));
        }
        assert!(
            h.service
                .snapshot()
                .expect("extinguished")
                .rsip
                .tree()
                .is_empty()
        );
        let day = ctx(h.at).logical_day;
        h.data
            .store
            .delete_range(
                quartz_domain::facts::QueryRange {
                    start: day.start.get(),
                    end: day.end.get(),
                },
                UtcInstant::try_from(day.end.get()).expect("now"),
            )
            .expect("delete extinguish day");
        h.data
            .store
            .with_selfreg_writer(|conn| h.service.rebuild(conn))
            .expect("rebuild");
        let snapshot = h.service.snapshot().expect("snapshot");
        assert_eq!(
            snapshot.incomplete,
            std::collections::BTreeSet::from([object(10), object(11), object(12)]),
            "settlement: {settlement}"
        );
        for n in 10..=12 {
            assert!(
                !snapshot.operable(&object(n)),
                "policy {n}, settlement: {settlement}"
            );
        }
        assert!(snapshot.operable(&object(13)));
        h.data
            .store
            .with_selfreg_writer(|conn| h.service.rebuild(conn))
            .expect("repeat rebuild");
        assert_eq!(snapshot, h.service.snapshot().expect("same snapshot"));
    }
}

#[test]
fn deleted_policy_activation_is_unknown_while_other_policy_definitions_survive() {
    let mut h = Harness::new(Enablement::Enabled);
    h.at += 10000;
    h.policy(rsip::UserAction::Create(definition(10)));
    h.policy(rsip::UserAction::Create(definition(11)));
    h.policy(rsip::UserAction::Light {
        policy: object(10),
        parent: None,
    });
    let light_at = h.at;
    h.data
        .store
        .delete_range(
            quartz_domain::facts::QueryRange {
                start: light_at,
                end: light_at + 1,
            },
            UtcInstant::try_from(h.at + 86400000).expect("now"),
        )
        .expect("delete activation");
    h.data
        .store
        .with_selfreg_writer(|conn| h.service.rebuild(conn))
        .expect("rebuild");
    let snapshot = h.service.snapshot().expect("snapshot");
    assert_eq!(snapshot.rsip.policies().len(), 2);
    assert!(snapshot.incomplete.contains(&object(10)));
    let day: wire::selfreg::SelfregLogicalDay = serde_json::from_value(json!({"date":ctx(h.at).logical_day.date,"start_utc_ms":ctx(h.at).logical_day.start.get(),"end_utc_ms":ctx(h.at).logical_day.end.get()})).expect("day");
    let review = h.read(ReadRequest::Review(wire::selfreg::PolicyReviewRequest {
        logical_day: day,
    }));
    assert_eq!(review["history_complete"], false);
    assert!(review["policies"].as_array().expect("policies").iter().any(
        |p| p["policy"]["definition"]["id"] == object(10).as_str() && p["result"] == "unknown"
    ));
    let before = h.service.snapshot().expect("before");
    h.data
        .store
        .with_selfreg_writer(|conn| h.service.rebuild(conn))
        .expect("repeat");
    assert_eq!(before, h.service.snapshot().expect("after"));
}

#[test]
fn deleting_a_referenced_suspect_nulls_foreign_keys_and_rejects_late_signals() {
    let mut h = Harness::new(Enablement::Enabled);
    h.user(ctdp::UserAction::CreateChain(chain(1)));
    h.start(1);
    h.monitor_report(1);
    let report_at = h.at;
    h.user(ctdp::UserAction::JudgeFail(h.pending(1)));
    h.data
        .store
        .delete_range(
            quartz_domain::facts::QueryRange {
                start: report_at,
                end: report_at + 1,
            },
            UtcInstant::try_from(h.at + 86400000).expect("now"),
        )
        .expect("delete report");
    let refs = h.data.store.with_selfreg_writer(|conn| diesel::sql_query("SELECT count(*) AS count FROM protocol_events WHERE kind IN (15,17) AND ref_event_id IS NOT NULL").get_result::<Count>(conn)).expect("refs");
    assert_eq!(refs.count, 0);
    h.data
        .store
        .with_selfreg_writer(|conn| h.service.rebuild(conn))
        .expect("replay without target");
    let uuid = h.next();
    let signal = Signal {
        source: SignalSource::User,
        kind: SignalKind::ReportSuspected,
        object: Some(object(1)),
        at: UtcMillis::new(report_at),
        request_uuid: uuid.clone(),
        evidence: Evidence::None,
    };
    assert!(
        h.handle(Request {
            uuid,
            expected_version: h.version(),
            command: Command::Ctdp(ctdp::Command::Signal(signal))
        })
        .is_err()
    );
}

#[test]
fn policy_group_migration_preserves_event_foreign_keys_and_the_autoincrement_high_water_mark() {
    use diesel::Connection;
    let mut conn = SqliteConnection::establish(":memory:").expect("legacy database");
    conn.batch_execute("PRAGMA foreign_keys=ON;")
        .expect("foreign keys");
    for sql in [
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../quartz-data/migrations/20261116000000_schema_v1/up.sql"
        )),
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../quartz-data/migrations/20261123000000_annotation_label_preset/up.sql"
        )),
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../quartz-data/migrations/20261128000000_selfreg/up.sql"
        )),
    ] {
        conn.batch_execute(sql).expect("released migration");
    }
    conn.batch_execute("INSERT INTO protocol_objects(id,uuid,kind,name,config,created_utc_ms) VALUES(1,'00000000-0000-4000-8000-000000000001',1,'Chain','{\"version\":1}',0);
        INSERT INTO protocol_requests(uuid,request_hash,receipt,created_utc_ms) VALUES('10000000-0000-4000-8000-000000000001','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','{\"version\":1}',0);
        INSERT INTO protocol_events(id,uuid,request_uuid,object_id,kind,at_utc_ms,created_utc_ms,source,payload) VALUES(1,'20000000-0000-4000-8000-000000000001','10000000-0000-4000-8000-000000000001',1,14,0,0,1,'{\"version\":1}');
        INSERT INTO protocol_events(id,uuid,request_uuid,object_id,kind,at_utc_ms,created_utc_ms,source,ref_event_id,payload) VALUES(2,'20000000-0000-4000-8000-000000000002','10000000-0000-4000-8000-000000000001',1,16,1,1,1,1,'{\"version\":1}');
        INSERT INTO protocol_events(id,uuid,request_uuid,object_id,kind,at_utc_ms,created_utc_ms,source,payload) VALUES(9,'20000000-0000-4000-8000-000000000009','10000000-0000-4000-8000-000000000001',1,14,2,2,1,'{\"version\":1}'); DELETE FROM protocol_events WHERE id=9;").expect("legacy events");
    conn.batch_execute(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../quartz-data/migrations/20261129000000_selfreg_redaction/up.sql"
    )))
    .expect("redaction migration");
    conn.batch_execute(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../quartz-data/migrations/20261130000000_policy_protection/up.sql"
    )))
    .expect("protection migration");
    conn.batch_execute(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../quartz-data/migrations/20261130010000_policy_groups/up.sql"
    )))
    .expect("group migration");
    let refs = diesel::sql_query(
        "SELECT count(*) AS count FROM protocol_events WHERE id=2 AND ref_event_id=1",
    )
    .get_result::<Count>(&mut conn)
    .expect("reference");
    assert_eq!(refs.count, 1);
    conn.batch_execute("INSERT INTO protocol_events(uuid,request_uuid,object_id,kind,at_utc_ms,created_utc_ms,source,payload) VALUES('20000000-0000-4000-8000-000000000010','10000000-0000-4000-8000-000000000001',1,25,3,3,1,'{\"version\":1}');").expect("history redaction kind");
    let max = diesel::sql_query("SELECT max(id) AS count FROM protocol_events")
        .get_result::<Count>(&mut conn)
        .expect("high water mark");
    assert!(max.count > 9);
    conn.batch_execute("DELETE FROM protocol_events WHERE id=1;")
        .expect("delete old suspect");
    let refs = diesel::sql_query(
        "SELECT count(*) AS count FROM protocol_events WHERE id=2 AND ref_event_id IS NULL",
    )
    .get_result::<Count>(&mut conn)
    .expect("null reference");
    assert_eq!(refs.count, 1);
}

#[test]
fn deleting_a_reset_keeps_the_generation_floor_and_does_not_reuse_old_precedents() {
    let mut h = Harness::new(Enablement::Enabled);
    h.user(ctdp::UserAction::CreateChain(chain(1)));
    h.start(1);
    h.monitor_report(1);
    h.allow_text(1, text_precedent(900));
    h.monitor_report(1);
    h.user(ctdp::UserAction::JudgeFail(h.pending(1)));
    let reset_at = h.at;
    h.data
        .store
        .delete_range(
            quartz_domain::facts::QueryRange {
                start: reset_at,
                end: reset_at + 1,
            },
            UtcInstant::try_from(reset_at + 86400000).expect("now"),
        )
        .expect("delete reset");
    h.data
        .store
        .with_selfreg_writer(|conn| h.service.rebuild(conn))
        .expect("rebuild");
    let snapshot = h.service.snapshot().expect("snapshot");
    assert_eq!(
        snapshot
            .ctdp
            .generation(&object(1))
            .expect("generation floor"),
        1
    );
    assert_eq!(snapshot.ctdp.nodes(&object(1)).expect("unknown nodes"), 0);
    assert!(
        snapshot
            .ctdp
            .precedents(&object(1))
            .expect("new generation")
            .is_empty()
    );
    assert!(!snapshot.operable(&object(1)));
    h.at += 2;
    let uuid = h.next();
    h.handle(Request {
        uuid: uuid.clone(),
        expected_version: h.version(),
        command: Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid,
            action: ctdp::UserAction::UpdateChain(chain(1)),
        })),
    })
    .expect("explicit definition edit");
    let history = h.read(ReadRequest::FocusHistory(
        wire::selfreg::FocusHistoryRequest {
            object: Some(wire::selfreg::ProtocolObjectId(object(1).into())),
            after: None,
            limit: None,
        },
    ));
    assert_eq!(
        history["events"]
            .as_array()
            .expect("events")
            .last()
            .expect("edit")["generation"],
        1
    );
    let snapshot = h.service.snapshot().expect("edited snapshot");
    h.data
        .store
        .with_selfreg_writer(|conn| h.service.rebuild(conn))
        .expect("repeat rebuild");
    assert_eq!(snapshot, h.service.snapshot().expect("same"));
}
