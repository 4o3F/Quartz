use crate::core::app;
use crate::core::app::database::{DatabaseLoop, error::RunDatabaseLoopError};

impl DatabaseLoop {
    fn execute_selfreg(
        &mut self,
        action: app::AdmittedSelfregAction,
    ) -> Result<(app::SelfregResponse, Option<app::SelfregPublication>), app::selfreg::Error> {
        let (selfreg, mut database) = self.selfreg_parts();
        selfreg.execute_selfreg(action, &mut database)
    }
    fn selfreg_context(
        &mut self,
    ) -> Result<quartz_domain::selfreg::ctdp::Context, app::selfreg::Error> {
        let (selfreg, mut database) = self.selfreg_parts();
        selfreg.selfreg_context(&mut database)
    }
    fn release_monitors(&mut self) -> Result<(), RunDatabaseLoopError> {
        let (selfreg, mut database) = self.selfreg_parts();
        selfreg.release_monitors(&mut database)
    }
}

mod snapshots {
    use crate::core::app::{self, database::tests::Fixture, selfreg::calls};

    #[test]
    fn selfreg_wire_snapshots_pin_patched_read_response() {
        use calls::{ReadCall, ReadRequest};
        use quartz_protocol::{
            selfreg::ToastFeedback,
            settings::{HotkeyAction, HotkeyBinding, HotkeyRegistration, HotkeyRegistrationResult},
        };

        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../../../../quartz-protocol/tests/fixtures/selfreg-read.json"
        ))
        .expect("selfreg read snapshots");
        let mut cases = cases.into_iter();
        for enabled in [false, true] {
            for feedback in [
                None,
                Some(ToastFeedback::Handled),
                Some(ToastFeedback::Expired),
            ] {
                let mut fixture = Fixture::new();
                let db = &mut fixture.database;
                if enabled {
                    db.store
                        .set_selfreg_enabled(crate::store::selfreg::Enablement::Enabled)
                        .expect("enable selfreg");
                    db.sync_selfreg().expect("load selfreg");
                }
                let hotkeys = if feedback.is_some() {
                    vec![
                        HotkeyRegistration {
                            action: HotkeyAction::Start,
                            binding: HotkeyBinding {
                                modifiers: 2,
                                key: 65,
                            },
                            result: HotkeyRegistrationResult::Registered,
                        },
                        HotkeyRegistration {
                            action: HotkeyAction::Report,
                            binding: HotkeyBinding {
                                modifiers: 3,
                                key: 82,
                            },
                            result: HotkeyRegistrationResult::Failed { code: 1409 },
                        },
                    ]
                } else {
                    Vec::new()
                };
                *db.selfreg.hotkey_status.lock().expect("hotkey status") = hotkeys;
                db.selfreg.toast_feedback = feedback;
                let context = db.selfreg_context().expect("logical day");
                let (reply, mut received) = tokio::sync::oneshot::channel();
                db.execute_selfreg(app::AdmittedSelfregAction::Read(Box::new(ReadCall {
                    request: ReadRequest::Snapshot(quartz_protocol::InstanceId(
                        "snapshot-test".into(),
                    )),
                    reply,
                })))
                .expect("execute snapshot read");
                let mut actual = received
                    .try_recv()
                    .expect("snapshot reply")
                    .expect("snapshot response");
                let mut expected = cases.next().expect("snapshot case");
                expected["logical_day"] = serde_json::json!({
                    "date": context.logical_day.date,
                    "start_utc_ms": context.logical_day.start.get(),
                    "end_utc_ms": context.logical_day.end.get(),
                });
                actual.sort_all_objects();
                expected.sort_all_objects();
                assert_eq!(actual, expected, "enabled={enabled}, feedback={feedback:?}");
                assert_eq!(
                    actual
                        .as_object()
                        .expect("snapshot object")
                        .keys()
                        .collect::<std::collections::BTreeSet<_>>(),
                    expected
                        .as_object()
                        .expect("fixture object")
                        .keys()
                        .collect::<std::collections::BTreeSet<_>>()
                );
                assert_eq!(
                    serde_json::to_vec(&actual).expect("canonical response"),
                    serde_json::to_vec(&expected).expect("canonical fixture")
                );
            }
        }
        assert!(cases.next().is_none(), "all read snapshots exercised");
    }
}

mod monitors {
    use crate::core::app::{
        self, AdmittedSelfregAction,
        database::tests::{Fixture, TestClock},
    };
    use crossbeam_channel::bounded;
    use quartz_domain::capture::{MonoInstant, Timestamp, UtcInstant};
    use std::sync::Arc;

    #[test]
    fn monitor_barrier_defers_until_committed_and_resolves_database_fact_ids() {
        use app::{SelfregAction, SelfregRequest, selfreg};
        use diesel::connection::SimpleConnection;
        use quartz_domain::capture::{RowId, RunId};
        use quartz_domain::selfreg::{
            ctdp,
            signal::{Evidence, FactId, Signal, SignalKind, SignalSource, UtcMillis},
        };
        let mut fixture = Fixture::new();
        let db = &mut fixture.database;
        db.store
            .set_selfreg_enabled(crate::store::selfreg::Enablement::Enabled)
            .expect("enable");
        db.sync_selfreg().expect("load");
        let object: quartz_domain::selfreg::signal::ObjectId =
            "00000000-0000-0000-0000-000000000001"
                .parse()
                .expect("object");
        let actions = [
            ctdp::UserAction::CreateChain(ctdp::ChainDefinition {
                version: 1,
                id: object.clone(),
                name: "Desk".to_owned(),
                marker: "Desk".to_owned(),
                task: ctdp::TaskSpec::Open,
                observability: ctdp::Observability::OnComputer,
                default_unit_type: None,
                hierarchy: None,
                monitor: Default::default(),
            }),
            ctdp::UserAction::Start {
                object: object.clone(),
                goal: None,
                unit_type: None,
            },
        ];
        for (index, action) in actions.into_iter().enumerate() {
            let uuid = format!("00000000-0000-0000-0000-{:012x}", index + 10)
                .parse::<quartz_domain::selfreg::signal::RequestId>()
                .expect("request");
            db.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(selfreg::Request {
                uuid: uuid.clone(),
                expected_version: index as i64,
                command: selfreg::Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                    request_uuid: uuid,
                    action,
                })),
            })))
            .expect("protocol command");
        }
        let request_uuid = "00000000-0000-0000-0000-000000000020"
            .parse()
            .expect("request");
        let candidate = selfreg::MonitorCandidate {
            kind: selfreg::CaptureFactKind::Interval,
            task: None,
            committed_ids: None,
            barrier: selfreg::CaptureBarrier {
                run: RunId::new(1),
                sequence: 2,
            },
            first: RowId::from_persisted(7),
            last: RowId::from_persisted(7),
            expected_version: 2,
            signal: Signal {
                source: SignalSource::Monitor,
                kind: SignalKind::ReportSuspected,
                object: Some(object.clone()),
                at: UtcMillis::new(0),
                request_uuid,
                evidence: Evidence::None,
            },
        };
        let (reply, response) = bounded(1);
        db.selfreg_command(SelfregRequest {
            action: SelfregAction::Monitor(Box::new(candidate)),
            reply,
        })
        .expect("defer");
        assert_eq!(db.selfreg.deferred_monitors.len(), 1);
        assert!(matches!(
            response.try_recv(),
            Err(crossbeam_channel::TryRecvError::Empty)
        ));
        db.store.with_selfreg_writer(|connection| connection.batch_execute(
            "INSERT INTO capture_runs(id,device_id,win_session_id,app_version,started_utc_ms,confirmed_utc_ms) VALUES(1,'test',7,'test',0,0);
             INSERT INTO clock_segments(id,run_id,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(1,1,0,0,0,0);
             INSERT INTO intervals(id,run_id,sequence,clock_segment_id,kind,no_foreground_reason,title_status,capture_level,session_key,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(41,1,7,1,2,1,2,1,7,0,0,0,0);"
        )).expect("committed evidence");
        db.selfreg.capture_committed.sequence = 1;
        db.release_monitors().expect("still below barrier");
        assert_eq!(db.selfreg.deferred_monitors.len(), 1);
        assert!(response.try_recv().is_err());
        db.selfreg.capture_committed.sequence = 2;
        db.release_monitors().expect("release");
        response.try_recv().expect("reply").expect("reported");
        assert!(db.selfreg.deferred_monitors.is_empty());
        let snapshot = db
            .selfreg
            .selfreg
            .as_ref()
            .expect("service")
            .snapshot()
            .expect("snapshot");
        assert_eq!(
            snapshot.ctdp.pending(&object).expect("pending")[0].evidence,
            Evidence::FactRange {
                first: FactId::new(41),
                last: FactId::new(41)
            }
        );
    }

    #[test]
    fn selfreg_reservation_deadline_is_dropped_after_history_deletion() {
        use app::selfreg;
        use quartz_domain::selfreg::{
            ctdp,
            signal::{Evidence, ObjectId, RequestId, Signal, SignalKind, SignalSource, UtcMillis},
        };

        let mut fixture = Fixture::new();
        let db = &mut fixture.database;
        db.store
            .set_selfreg_enabled(crate::store::selfreg::Enablement::Enabled)
            .expect("enable");
        db.sync_selfreg().expect("load");
        let chain: ObjectId = "00000000-0000-0000-0000-000000000001"
            .parse()
            .expect("chain");
        let reservation: ObjectId = "00000000-0000-0000-0000-000000000002"
            .parse()
            .expect("reservation");
        for (index, action) in [
            ctdp::UserAction::CreateChain(ctdp::ChainDefinition {
                version: 1,
                id: chain.clone(),
                name: "Desk".to_owned(),
                marker: "Desk".to_owned(),
                task: ctdp::TaskSpec::Open,
                observability: ctdp::Observability::OnComputer,
                default_unit_type: None,
                hierarchy: None,
                monitor: Default::default(),
            }),
            ctdp::UserAction::CreateReservation(ctdp::ReservationDefinition::new(
                reservation.clone(),
                chain.clone(),
            )),
        ]
        .into_iter()
        .enumerate()
        {
            let at = index as i64 * 86_400_000;
            db.clock = Arc::new(TestClock(Timestamp {
                utc: UtcInstant::try_from(at).expect("UTC"),
                mono: MonoInstant::from_millis(at as u64),
            }));
            let uuid: RequestId = format!("00000000-0000-0000-0000-{:012x}", index + 10)
                .parse()
                .expect("request");
            db.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(selfreg::Request {
                uuid: uuid.clone(),
                expected_version: index as i64,
                command: selfreg::Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                    request_uuid: uuid,
                    action,
                })),
            })))
            .expect("definition");
        }
        let at = 2 * 86_400_000;
        db.clock = Arc::new(TestClock(Timestamp {
            utc: UtcInstant::try_from(at).expect("UTC"),
            mono: MonoInstant::from_millis(at as u64),
        }));
        let uuid: RequestId = "00000000-0000-0000-0000-000000000020"
            .parse()
            .expect("request");
        db.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(selfreg::Request {
            uuid: uuid.clone(),
            expected_version: 2,
            command: selfreg::Command::Ctdp(ctdp::Command::Signal(Signal {
                source: SignalSource::User,
                kind: SignalKind::Reserve { count: None },
                object: Some(reservation.clone()),
                at: UtcMillis::new(at),
                request_uuid: uuid,
                evidence: Evidence::None,
            })),
        })))
        .expect("reserve");
        let service = db.selfreg.selfreg.as_ref().expect("service");
        let queued = db
            .store
            .with_selfreg_writer(|connection| service.deadlines(connection))
            .expect("queued deadlines");
        assert_eq!(queued.len(), 1);
        let expiry = queued[0].clone();
        let now = UtcInstant::try_from(expiry.at.get() + 1).expect("now");
        db.store
            .delete_range(
                quartz_domain::facts::QueryRange {
                    start: 86_400_000,
                    end: 2 * 86_400_000,
                },
                now,
            )
            .expect("delete reservation creation day");
        let service = db.selfreg.selfreg.as_mut().expect("service");
        db.store
            .with_selfreg_writer(|connection| service.rebuild(connection))
            .expect("rebuild");
        let before = service.snapshot().expect("before callback");
        assert!(expiry.is_current(&before.ctdp));
        assert!(!before.operable(&reservation));
        db.clock = Arc::new(TestClock(Timestamp {
            utc: now,
            mono: MonoInstant::from_millis(now.get().as_millisecond() as u64),
        }));
        db.deadline_commands(queued)
            .expect("discard expired callback without stopping database worker");
        let after = db
            .selfreg
            .selfreg
            .as_ref()
            .expect("service")
            .snapshot()
            .expect("after callback");
        assert_eq!(after, before);
        assert!(
            after
                .ctdp
                .pending(&reservation)
                .expect("pending")
                .is_empty()
        );
        assert!(
            db.store
                .with_selfreg_writer(|connection| crate::store::selfreg::request(
                    connection,
                    &expiry.request_uuid()
                ))
                .expect("receipt lookup")
                .is_none()
        );
        db.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(selfreg::Request {
            uuid: "00000000-0000-0000-0000-000000000030"
                .parse()
                .expect("request"),
            expected_version: after.last_event_id,
            command: selfreg::Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                request_uuid: "00000000-0000-0000-0000-000000000030"
                    .parse()
                    .expect("request"),
                action: ctdp::UserAction::CreateReservation(ctdp::ReservationDefinition::new(
                    "00000000-0000-0000-0000-000000000003"
                        .parse()
                        .expect("new reservation"),
                    chain,
                )),
            })),
        })))
        .expect("database accepts the next command");
    }

    #[test]
    fn automatic_monitor_deadlines_use_the_barrier_and_reject_old_rule_plans() {
        use app::{
            deadlines::{DeadlineOccurrence, ProtocolDeadline},
            selfreg,
        };
        use diesel::connection::SimpleConnection;
        use quartz_domain::selfreg::{
            ctdp,
            signal::{Evidence, FactId, ObjectId, RequestId, UtcMillis},
        };
        let mut fixture = Fixture::new();
        let db = &mut fixture.database;
        db.store
            .set_selfreg_enabled(crate::store::selfreg::Enablement::Enabled)
            .expect("enable");
        db.sync_selfreg().expect("load");
        let object: ObjectId = "00000000-0000-0000-0000-000000000001"
            .parse()
            .expect("object");
        let session: RequestId = "00000000-0000-0000-0000-000000000011"
            .parse()
            .expect("session");
        for (index, action) in [
            ctdp::UserAction::CreateChain(ctdp::ChainDefinition {
                version: 1,
                id: object.clone(),
                name: "Desk".to_owned(),
                marker: "Desk".to_owned(),
                task: ctdp::TaskSpec::Open,
                observability: ctdp::Observability::OnComputer,
                default_unit_type: None,
                hierarchy: None,
                monitor: Default::default(),
            }),
            ctdp::UserAction::Start {
                object: object.clone(),
                goal: None,
                unit_type: None,
            },
        ]
        .into_iter()
        .enumerate()
        {
            let uuid = if index == 1 {
                session.clone()
            } else {
                "00000000-0000-0000-0000-000000000010"
                    .parse()
                    .expect("request")
            };
            db.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(selfreg::Request {
                uuid: uuid.clone(),
                expected_version: index as i64,
                command: selfreg::Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                    request_uuid: uuid,
                    action,
                })),
            })))
            .expect("task");
        }
        let epoch = db.registry.snapshots().load().epoch().get();
        let metadata = db.store.selfreg_metadata_version().expect("metadata");
        let mut due = selfreg::monitor::Due {
            task: selfreg::MonitorTaskRef {
                session,
                generation: 0,
                rule_epoch: epoch + 1,
                metadata_version: metadata,
            },
            run: 1,
            sequence: 2,
            kind: selfreg::CaptureFactKind::Interval,
            first: 7,
            last: 7,
            at: UtcMillis::new(0),
            request_uuid: "00000000-0000-0000-0000-000000000020"
                .parse()
                .expect("request"),
        };
        let ticket = |due: selfreg::monitor::Due| {
            ProtocolDeadline::new(
                1,
                object.clone(),
                0,
                UtcMillis::new(0),
                DeadlineOccurrence::Monitor(Box::new(due)),
            )
        };
        db.deadline_commands(vec![ticket(due.clone())])
            .expect("reject stale rules");
        assert!(db.selfreg.deferred_monitors.is_empty());
        assert!(
            db.selfreg
                .selfreg
                .as_ref()
                .expect("service")
                .snapshot()
                .expect("snapshot")
                .ctdp
                .pending(&object)
                .expect("pending")
                .is_empty()
        );
        due.task.rule_epoch = epoch;
        db.deadline_commands(vec![ticket(due.clone())])
            .expect("defer until commit");
        assert_eq!(db.selfreg.deferred_monitors.len(), 1);
        db.store.with_selfreg_writer(|connection| connection.batch_execute(
            "INSERT INTO capture_runs(id,device_id,win_session_id,app_version,started_utc_ms,confirmed_utc_ms) VALUES(1,'test',7,'test',0,0);
             INSERT INTO clock_segments(id,run_id,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(1,1,0,0,0,0);
             INSERT INTO intervals(id,run_id,sequence,clock_segment_id,kind,no_foreground_reason,title_status,capture_level,session_key,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(41,1,7,1,2,1,2,1,7,0,0,0,0);"
        )).expect("committed fact");
        db.selfreg.capture_committed.sequence = 2;
        db.release_monitors().expect("write suspicion");
        let snapshot = db
            .selfreg
            .selfreg
            .as_ref()
            .expect("service")
            .snapshot()
            .expect("snapshot");
        assert_eq!(snapshot.ctdp.pending(&object).expect("pending").len(), 1);
        assert_eq!(
            snapshot.ctdp.pending(&object).expect("pending")[0].evidence,
            Evidence::FactRange {
                first: FactId::new(41),
                last: FactId::new(41)
            }
        );
        db.deadline_commands(vec![ticket(due)])
            .expect("duplicate discarded");
        assert_eq!(
            db.selfreg
                .selfreg
                .as_ref()
                .expect("service")
                .snapshot()
                .expect("snapshot"),
            snapshot
        );
    }
}

mod writes {
    use crate::core::app::{
        self, MainCommand,
        database::tests::{Fixture, TestClock},
    };
    use quartz_domain::capture::{MonoInstant, Timestamp, UtcInstant};
    use std::sync::Arc;

    #[test]
    fn committed_user_write_invalidates_outstanding_focus_previews() {
        use crate::persistence::dispatch::{TestCommit, WriteCommand, WriteRequest};
        let mut fixture = Fixture::new();
        let db = &mut fixture.database;
        db.store
            .set_selfreg_enabled(crate::store::selfreg::Enablement::Enabled)
            .expect("enable");
        db.sync_selfreg().expect("load");
        let service = db.selfreg.selfreg.as_mut().expect("service");
        service.test_issue_focus_preview();
        assert_eq!(service.focus_preview_count(), 1);
        let (reply, received) = tokio::sync::oneshot::channel();
        db.write_command(WriteCommand {
            completion: None,
            settings: None,
            request: WriteRequest::BumpMetadata {
                outcome: TestCommit::Commit,
            },
            reply,
        })
        .expect("write");
        received.blocking_recv().expect("reply").expect("committed");
        assert_eq!(
            db.selfreg
                .selfreg
                .as_ref()
                .expect("service")
                .focus_preview_count(),
            0,
            "a committed user write may rewrite previewed facts"
        );
    }

    #[test]
    fn selfreg_cache_and_publication_refresh_after_data_delete_commits() {
        use quartz_domain::selfreg::{
            ctdp,
            signal::{ObjectId, RequestId, UtcMillis},
        };
        let mut fixture = Fixture::new();
        fixture.database.clock = Arc::new(TestClock(Timestamp {
            utc: UtcInstant::try_from(3 * 86_400_000 + 12 * 3_600_000).expect("clock"),
            mono: MonoInstant::from_millis(0),
        }));
        fixture
            .database
            .store
            .set_selfreg_enabled(crate::store::selfreg::Enablement::Enabled)
            .expect("enable");
        fixture.database.sync_selfreg().expect("load");
        let object: ObjectId = "00000000-0000-4000-8000-000000000001"
            .parse()
            .expect("object");
        let uuid: RequestId = "10000000-0000-4000-8000-000000000001"
            .parse()
            .expect("request");
        let definition: ctdp::ChainDefinition = serde_json::from_value(serde_json::json!({"version":1,"id":object,"name":"Retained","marker":"Desk","task":{"kind":"open"},"observability":"on_computer"})).expect("definition");
        let context = ctdp::Context {
            at: UtcMillis::new(0),
            logical_day: ctdp::LogicalDay {
                date: "1970-01-01".into(),
                start: UtcMillis::new(0),
                end: UtcMillis::new(86_400_000),
            },
        };
        let request = app::selfreg::Request {
            uuid: uuid.clone(),
            expected_version: 0,
            command: app::selfreg::Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                request_uuid: uuid,
                action: ctdp::UserAction::CreateChain(definition),
            })),
        };
        let db = &mut fixture.database;
        db.store
            .with_selfreg_writer(|conn| {
                db.selfreg.selfreg.as_mut().expect("service").handle(
                    conn,
                    &mut db.registry,
                    request,
                    &context,
                )
            })
            .expect("create");
        let before = db
            .selfreg
            .selfreg
            .as_ref()
            .expect("service")
            .snapshot()
            .expect("snapshot")
            .last_event_id;
        fixture
            .ipc(
                quartz_protocol::Op::DataDeleteRange,
                serde_json::json!({"start_date":"1970-01-01","end_date":"1970-01-03"}),
            )
            .expect("delete");
        let after = fixture
            .database
            .selfreg
            .selfreg
            .as_ref()
            .expect("service")
            .snapshot()
            .expect("snapshot");
        assert!(after.last_event_id > before);
        assert!(after.incomplete.contains(&object));
        assert!(fixture._commands.try_iter().any(|command| matches!(command, MainCommand::Selfreg(publication) if publication.version == after.last_event_id)));
    }
}
