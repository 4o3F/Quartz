use crate::core::app;
use crate::core::app::database::{DatabaseLoop, error::RunDatabaseLoopError};
use quartz_domain::selfreg::common;

impl DatabaseLoop {
    fn execute_selfreg(
        &mut self,
        action: app::SelfregAction,
    ) -> Result<(app::SelfregResponse, Option<app::SelfregPublication>), app::selfreg::Error> {
        let (selfreg, mut database) = self.selfreg_parts();
        selfreg.execute_selfreg(
            action,
            &mut database,
            &mut super::requests::AdmissionContext::default(),
        )
    }
    fn selfreg_context(&mut self) -> Result<common::Context, app::selfreg::Error> {
        let (selfreg, mut database) = self.selfreg_parts();
        selfreg.selfreg_context(&mut database)
    }
    fn release_monitors(&mut self) -> Result<(), RunDatabaseLoopError> {
        let (selfreg, mut database) = self.selfreg_parts();
        selfreg.release_monitors(&mut database)
    }
}

mod recovery {
    use super::*;
    use crate::persistence::dispatch::{WriteChange, WriteCommit, WriteEffects, WriteResponse};
    use app::database::{
        commit::{CommitEvent, dispatch_commit},
        tests::{Fixture, TestClock},
    };
    use quartz_data::store::selfreg::{Enablement, test_support::SelfregTestSupport};
    use quartz_domain::{
        capture::{MonoInstant, RowId, RunId, Timestamp, UtcInstant},
        selfreg::{
            ctdp,
            signal::{Evidence, ObjectId, RequestId, Signal, SignalKind, SignalSource, UtcMillis},
        },
    };
    use std::{sync::Arc, time::Duration};

    #[test]
    fn deadline_resynchronizes_automatically_and_retains_work_while_storage_is_unavailable() {
        for retry_fails in [false, true] {
            let mut fixture = Fixture::new();
            let db = &mut fixture.database;
            let (monitor, plans) = app::MonitorPublisher::channel();
            db.selfreg.monitor = monitor;
            db.store
                .set_selfreg_enabled(Enablement::Enabled)
                .expect("enable");
            db.sync_selfreg().expect("load");
            let object: ObjectId = "00000000-0000-0000-0000-000000000001"
                .parse()
                .expect("object");
            for (index, action) in [
                ctdp::UserAction::CreateChain(ctdp::ChainDefinition {
                    version: 1,
                    id: object.clone(),
                    name: "Desk".to_owned(),
                    marker: "Desk".to_owned(),
                    task: ctdp::TaskSpec::Fixed {
                        duration: Duration::from_millis(10),
                    },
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
                let uuid: RequestId = format!("00000000-0000-0000-0000-{:012x}", index + 10)
                    .parse()
                    .expect("request");
                db.execute_selfreg(app::SelfregAction::Execute(Box::new(
                    app::selfreg::Request {
                        uuid: uuid.clone(),
                        expected_version: index as i64,
                        command: app::selfreg::Command::Ctdp(ctdp::Command::User(
                            ctdp::UserCommand {
                                request_uuid: uuid,
                                action,
                            },
                        )),
                    },
                )))
                .expect("task command");
            }
            let (runtime, mut database) = db.selfreg_parts();
            runtime
                .refresh_monitoring(&mut database)
                .expect("publish task plan");
            let deadline = runtime.monitor_deadlines[0].clone();
            let version = runtime.monitor_version;
            plans.try_iter().for_each(drop);
            let (reply, response) = crossbeam_channel::bounded(1);
            db.selfreg_command(app::SelfregRequest {
                action: app::SelfregAction::Monitor(Box::new(app::selfreg::MonitorCandidate {
                    kind: app::selfreg::CaptureFactKind::Interval,
                    task: None,
                    committed_ids: None,
                    barrier: app::selfreg::CaptureBarrier {
                        run: RunId::new(1),
                        sequence: 1,
                    },
                    first: RowId::from_persisted(7),
                    last: RowId::from_persisted(7),
                    expected_version: version,
                    signal: Signal {
                        source: SignalSource::Monitor,
                        kind: SignalKind::ReportSuspected,
                        object: Some(object),
                        at: UtcMillis::new(0),
                        request_uuid: "00000000-0000-0000-0000-000000000030"
                            .parse()
                            .expect("monitor request"),
                        evidence: Evidence::None,
                    },
                })),
                reply: reply.into(),
            })
            .expect("defer monitor");
            assert_eq!(db.selfreg.deferred_monitors.len(), 1);
            db.store
                .selfreg()
                .test_execute("ALTER TABLE protocol_events RENAME TO saved_protocol_events")
                .expect("break replay storage");
            let mut result = Ok(WriteResponse::Accepted(quartz_schema::status::AcceptedBody));
            let (runtime, mut database) = db.selfreg_parts();
            dispatch_commit(
                CommitEvent::UserWrite {
                    commit: WriteCommit {
                        effects: WriteEffects::None,
                        change: WriteChange::DataDeleted,
                    },
                    result: &mut result,
                    settings: None,
                },
                runtime,
                &mut database,
            )
            .expect("recoverable rebuild failure");
            result.expect("committed write succeeds");
            assert!(db.selfreg.needs_sync);
            assert!(db.selfreg.deferred_monitors.is_empty());
            assert!(matches!(
                response.try_recv(),
                Ok(Err(app::selfreg::Error::StaleMonitor))
            ));
            let stopped = plans.try_recv().expect("stop stale monitoring");
            assert!(stopped.monitoring.is_none());
            assert!(stopped.snapshot.is_none());
            assert_eq!(stopped.version, version);
            assert_eq!(stopped.deadlines, vec![deadline.clone()]);
            db.clock = Arc::new(TestClock(Timestamp {
                utc: UtcInstant::try_from(deadline.at.get()).expect("deadline clock"),
                mono: MonoInstant::from_millis(deadline.at.get() as u64),
            }));
            if retry_fails {
                db.deadline_commands(vec![deadline.clone()])
                    .expect("retain deadline while resync fails");
                assert!(db.selfreg.needs_sync);
                assert_eq!(db.selfreg.deferred_deadlines, vec![deadline.clone()]);
                let (runtime, mut database) = db.selfreg_parts();
                runtime
                    .retry_pending(&mut database)
                    .expect("failed retry stays pending");
                assert!(
                    plans.is_empty(),
                    "failed retries do not republish overdue deadlines"
                );
            }
            db.store
                .selfreg()
                .test_execute("ALTER TABLE saved_protocol_events RENAME TO protocol_events")
                .expect("restore replay storage");
            if retry_fails {
                let (runtime, mut database) = db.selfreg_parts();
                runtime
                    .retry_pending(&mut database)
                    .expect("automatic loop retry");
            } else {
                db.deadline_commands(vec![deadline.clone()])
                    .expect("deadline triggers automatic resync");
            }
            assert!(!db.selfreg.needs_sync);
            assert!(db.selfreg.deferred_deadlines.is_empty());
            assert!(
                db.store
                    .selfreg()
                    .request(&deadline.request_uuid())
                    .expect("deadline receipt")
                    .is_some()
            );
            assert!(
                db.selfreg
                    .selfreg
                    .as_ref()
                    .expect("restored service")
                    .deadlines(&mut db.store.selfreg())
                    .expect("remaining deadlines")
                    .is_empty()
            );
            assert!(
                plans.try_iter().any(|plan| plan.snapshot.is_some()),
                "resync restores the monitor plan"
            );
            assert!(fixture._commands.try_iter().any(|command| matches!(command, app::MainCommand::Selfreg(publication) if publication.intent == app::SelfregIntent::TaskReady)));
        }
    }

    #[test]
    fn failed_disabled_publication_is_retried_with_and_without_an_instance() {
        for had_instance in [false, true] {
            let mut fixture = Fixture::new();
            let db = &mut fixture.database;
            let (monitor, plans) = app::MonitorPublisher::channel();
            db.selfreg.monitor = monitor;
            db.store
                .set_selfreg_enabled(Enablement::Enabled)
                .expect("enable");
            db.sync_selfreg().expect("load");
            db.store
                .set_selfreg_enabled(Enablement::Disabled)
                .expect("committed disable");
            if !had_instance {
                db.sync_selfreg().expect("already disabled");
            }
            fixture._commands.try_iter().for_each(drop);
            plans.try_iter().for_each(drop);
            db.store
                .selfreg()
                .test_execute(
                    "INSERT OR REPLACE INTO settings(key,value) VALUES('selfreg.hotkeys','false')",
                )
                .expect("break publication settings");
            let mut result = Ok(WriteResponse::Accepted(quartz_schema::status::AcceptedBody));
            let (runtime, mut database) = db.selfreg_parts();
            dispatch_commit(
                CommitEvent::UserWrite {
                    commit: WriteCommit {
                        effects: WriteEffects::None,
                        change: WriteChange::SettingsChanged {
                            hotkeys_changed: true,
                        },
                    },
                    result: &mut result,
                    settings: None,
                },
                runtime,
                &mut database,
            )
            .expect("defer disabled publication");
            result.expect("committed settings succeed");
            assert!(db.selfreg.selfreg.is_none());
            assert!(db.selfreg.needs_sync);
            assert!(fixture._commands.is_empty());
            let (runtime, mut database) = db.selfreg_parts();
            runtime
                .after_version_publication(&mut database)
                .expect("failed resync remains recoverable");
            assert!(db.selfreg.needs_sync);
            db.store
                .selfreg()
                .test_execute("DELETE FROM settings WHERE key='selfreg.hotkeys'")
                .expect("restore publication settings");
            let (runtime, mut database) = db.selfreg_parts();
            runtime
                .retry_pending(&mut database)
                .expect("automatic disabled publication retry");
            assert!(!db.selfreg.needs_sync);
            assert!(db.selfreg.selfreg.is_none());
            assert!(fixture._commands.try_iter().any(|command| matches!(command, app::MainCommand::Selfreg(publication) if publication.snapshot.is_none() && publication.settings.enabled == quartz_schema::settings::SelfregEnabled::Disabled)));
            let disabled = plans.try_iter().last().expect("disabled monitor plan");
            assert!(disabled.monitoring.is_none());
            assert!(disabled.snapshot.is_none());
            assert!(disabled.deadlines.is_empty());
        }
    }

    #[test]
    fn fatal_monitor_disconnect_and_loop_errors_are_not_deferred() {
        for error in [
            RunDatabaseLoopError::Monitor {
                source: app::SelfregAdmissionError::Disconnected,
            },
            RunDatabaseLoopError::Feedback,
            RunDatabaseLoopError::Receive,
            RunDatabaseLoopError::SelfregPublication,
        ] {
            let mut fixture = Fixture::new();
            let (runtime, mut database) = fixture.database.selfreg_parts();
            let expected = std::mem::discriminant(&error);
            let returned = runtime
                .recover_post_commit(Err(error), &mut database)
                .expect_err("fatal loop error");
            assert_eq!(std::mem::discriminant(&returned), expected);
            assert!(!runtime.needs_sync);
        }
    }
}

#[test]
fn selfreg_admission_commits_capture_and_publishes_before_reply() {
    use crate::core::app::database::tests::Fixture;
    use crate::persistence::PersistenceState;
    use quartz_domain::capture::{CaptureCore, RunId};
    use std::sync::Arc;

    let mut fixture = Fixture::new();
    let database = &mut fixture.database;
    let at = database.now().expect("clock");
    let run = RunId::new(1);
    let started = CaptureCore::start(run, at).expect("capture");
    let _ = database
        .capture
        .persistence
        .accept(started.step.into_parts(run), at);
    let (reply, response) = crossbeam_channel::bounded(1);
    let observed = response.clone();
    database.main.wake = Arc::new(move || {
        assert!(
            observed.is_empty(),
            "publications precede the admission reply"
        );
    });
    database
        .selfreg_command(app::SelfregRequest {
            action: app::SelfregAction::SetEnabled(
                quartz_data::store::selfreg::Enablement::Enabled,
            ),
            reply: reply.into(),
        })
        .expect("admit selfreg write");
    response
        .try_recv()
        .expect("reply channel")
        .expect("enabled");
    assert_eq!(
        database.capture.persistence.state(),
        PersistenceState::Ready
    );
    assert!(
        database.selfreg.capture_committed.sequence > 0,
        "capture barrier advances before admission completes"
    );
    assert!(
        database.selfreg.selfreg.is_some(),
        "enabled service is synchronized before replying"
    );
}

mod snapshots {
    use crate::core::app::{database::tests::Fixture, selfreg::calls};

    #[test]
    fn selfreg_wire_snapshots_pin_patched_read_response() {
        use calls::ReadRequest;
        use quartz_schema::{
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
                db.store
                    .set_selfreg_enabled(if enabled {
                        quartz_data::store::selfreg::Enablement::Enabled
                    } else {
                        quartz_data::store::selfreg::Enablement::Disabled
                    })
                    .expect("selfreg mode");
                db.sync_selfreg().expect("load selfreg");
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
                let (selfreg, mut database) = db.selfreg_parts();
                let actual = selfreg
                    .read(
                        ReadRequest::Snapshot(quartz_schema::InstanceId("snapshot-test".into())),
                        &mut database,
                    )
                    .expect("snapshot response");
                let mut expected = cases.next().expect("snapshot case");
                expected["logical_day"] = serde_json::json!({
                    "date": context.logical_day.date,
                    "start_utc_ms": context.logical_day.start.get(),
                    "end_utc_ms": context.logical_day.end.get(),
                });
                let mut actual = serde_json::to_value(actual).expect("snapshot JSON");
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
        self, SelfregAction,
        database::tests::{Fixture, TestClock},
    };
    use crossbeam_channel::bounded;
    use quartz_data::store::selfreg::test_support::SelfregTestSupport;
    use quartz_domain::capture::{MonoInstant, Timestamp, UtcInstant};
    use std::sync::Arc;

    #[test]
    fn monitor_barrier_defers_until_committed_and_resolves_database_fact_ids() {
        use app::{SelfregAction, SelfregRequest, selfreg};

        use quartz_domain::capture::{RowId, RunId};
        use quartz_domain::selfreg::{
            ctdp,
            signal::{Evidence, FactId, Signal, SignalKind, SignalSource, UtcMillis},
        };
        for feedback_succeeds in [false, true] {
            let mut fixture = Fixture::new();
            let db = &mut fixture.database;
            db.store
                .set_selfreg_enabled(quartz_data::store::selfreg::Enablement::Enabled)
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
                db.execute_selfreg(SelfregAction::Execute(Box::new(selfreg::Request {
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
                    sequence: 1,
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
                reply: reply.into(),
            })
            .expect("defer");
            assert_eq!(db.selfreg.deferred_monitors.len(), 1);
            assert!(matches!(
                response.try_recv(),
                Err(crossbeam_channel::TryRecvError::Empty)
            ));
            db.store.selfreg().test_execute(
            "INSERT INTO capture_runs(id,device_id,win_session_id,app_version,started_utc_ms,confirmed_utc_ms) VALUES(1,'test',7,'test',0,0);
             INSERT INTO clock_segments(id,run_id,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(1,1,0,0,0,0);
             INSERT INTO intervals(id,run_id,sequence,clock_segment_id,kind,no_foreground_reason,title_status,capture_level,session_key,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(41,1,7,1,2,1,2,1,7,0,0,0,0);"
        ).expect("committed evidence");
            db.selfreg.capture_committed.sequence = 0;
            db.release_monitors().expect("still below barrier");
            assert_eq!(db.selfreg.deferred_monitors.len(), 1);
            assert!(response.try_recv().is_err());
            use crate::{
                core::app::{
                    MainCommand,
                    database::{
                        commit::{CommitEvent, dispatch_commit},
                        error::RunDatabaseLoopError,
                    },
                },
                persistence::{FlushProgress, PersistenceOutcome, PersistenceResult},
            };
            use quartz_domain::capture::{CaptureCore, CaptureEvent};
            let (feedback, received_feedback) = bounded(8);
            db.capture.feedback = feedback;
            let commands = fixture._commands.clone();
            commands.try_iter().for_each(drop);
            let observed_feedback = feedback_succeeds.then(|| received_feedback.clone());
            db.main.wake = Arc::new(move || {
                if let Ok(MainCommand::Selfreg(publication)) = commands.try_recv()
                    && publication.pending_count > 0
                {
                    assert!(
                        !observed_feedback
                            .as_ref()
                            .expect("feedback receiver")
                            .is_empty(),
                        "capture feedback precedes monitor release"
                    );
                }
            });
            let started =
                CaptureCore::start(RunId::new(1), db.now().expect("clock")).expect("capture");
            let mut result = PersistenceResult {
                feedback: vec![CaptureEvent::Committed(
                    started.step.batch.expect("startup batch"),
                )],
                effects: Vec::new(),
                outcome: PersistenceOutcome::Ready,
                progress: FlushProgress::Committed { commands: 1 },
                checkpoints: Vec::new(),
            };
            if !feedback_succeeds {
                drop(received_feedback);
            }
            let (selfreg, mut database) = db.selfreg_parts();
            let dispatched = dispatch_commit(
                CommitEvent::CaptureCommitted(&mut result),
                selfreg,
                &mut database,
            );
            if !feedback_succeeds {
                assert!(matches!(dispatched, Err(RunDatabaseLoopError::Feedback)));
                assert_eq!(db.selfreg.capture_committed.sequence, 1);
                assert_eq!(db.selfreg.deferred_monitors.len(), 1);
                assert!(response.is_empty());
                continue;
            }
            dispatched.expect("capture publication");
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
            .set_selfreg_enabled(quartz_data::store::selfreg::Enablement::Enabled)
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
            db.execute_selfreg(SelfregAction::Execute(Box::new(selfreg::Request {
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
        db.execute_selfreg(SelfregAction::Execute(Box::new(selfreg::Request {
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
        let queued = service
            .deadlines(&mut db.store.selfreg())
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
        service.rebuild(&mut db.store.selfreg()).expect("rebuild");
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
                .selfreg()
                .request(&expiry.request_uuid())
                .expect("receipt lookup")
                .is_none()
        );
        db.execute_selfreg(SelfregAction::Execute(Box::new(selfreg::Request {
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

        use quartz_domain::selfreg::{
            ctdp,
            signal::{Evidence, FactId, ObjectId, RequestId, UtcMillis},
        };
        let mut fixture = Fixture::new();
        let db = &mut fixture.database;
        db.store
            .set_selfreg_enabled(quartz_data::store::selfreg::Enablement::Enabled)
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
            db.execute_selfreg(SelfregAction::Execute(Box::new(selfreg::Request {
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
                quartz_schema::selfreg::ChainId(1),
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
        db.store.selfreg().test_execute(
            "INSERT INTO capture_runs(id,device_id,win_session_id,app_version,started_utc_ms,confirmed_utc_ms) VALUES(1,'test',7,'test',0,0);
             INSERT INTO clock_segments(id,run_id,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(1,1,0,0,0,0);
             INSERT INTO intervals(id,run_id,sequence,clock_segment_id,kind,no_foreground_reason,title_status,capture_level,session_key,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(41,1,7,1,2,1,2,1,7,0,0,0,0);"
        ).expect("committed fact");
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
    fn annotation_write_invalidates_outstanding_focus_previews() {
        use crate::persistence::dispatch::{AnnotationWrite, WriteCommand, WriteRequest};
        let mut fixture = Fixture::new();
        let db = &mut fixture.database;
        db.store
            .set_selfreg_enabled(quartz_data::store::selfreg::Enablement::Enabled)
            .expect("enable");
        db.sync_selfreg().expect("load");
        let service = db.selfreg.selfreg.as_mut().expect("service");
        service.test_issue_focus_preview();
        assert_eq!(service.focus_preview_count(), 1);
        let annotation = serde_json::from_value(serde_json::json!({
            "entities": [{
                "uuid": "00000000-0000-4000-8000-000000000200",
                "kind": "offline_activity",
                "start_utc_ms": 0,
                "end_utc_ms": 1000,
                "category": {"kind": "builtin", "key": "development"}
            }]
        }))
        .expect("annotation");
        let (reply, received) = tokio::sync::oneshot::channel();
        db.write_command(WriteCommand {
            completion: None,
            settings: None,
            request: WriteRequest::Annotations(AnnotationWrite::Create(annotation)),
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
    fn settings_requests_preserve_outstanding_focus_previews() {
        use crate::persistence::dispatch::{PreparedSettings, WriteCommand, WriteRequest};
        for read_only in [true, false] {
            let mut fixture = Fixture::new();
            let db = &mut fixture.database;
            db.store
                .set_selfreg_enabled(quartz_data::store::selfreg::Enablement::Enabled)
                .expect("enable");
            db.sync_selfreg().expect("load");
            db.selfreg
                .selfreg
                .as_mut()
                .expect("service")
                .test_issue_focus_preview();
            let system = quartz_schema::settings::EffectiveUiSettings {
                resident: Default::default(),
                prewarm: Default::default(),
                ui_language: quartz_schema::state::UiLanguage::English,
                locale: None,
            };
            if read_only {
                let channel = crate::persistence::query_dispatch::QueryChannel::new();
                let queries = crate::persistence::settings::query_port(
                    channel.port,
                    system,
                    crate::core::autostart::test_support::in_memory_autostart(
                        r"C:\Quartz\quartz.exe",
                    )
                    .0,
                );
                let reply = queries
                    .submit_read(quartz_data::query::read::ReadRequest::SettingsGet)
                    .expect("settings read");
                let status = quartz_schema::settings::HotkeyRegistration {
                    action: quartz_schema::settings::HotkeyAction::Start,
                    binding: quartz_schema::settings::HotkeyBinding {
                        modifiers: 7,
                        key: b'T',
                    },
                    result: quartz_schema::settings::HotkeyRegistrationResult::Failed {
                        code: 1409,
                    },
                };
                db.selfreg
                    .hotkey_status
                    .lock()
                    .expect("hotkey status")
                    .push(status);
                db.query_command(channel.receiver.try_recv().expect("query command"))
                    .expect("read execution");
                let response = reply
                    .blocking_recv()
                    .expect("read reply")
                    .expect("settings response");
                let quartz_data::query::read::ReadResponse::Settings(response) = response else {
                    panic!("settings read response");
                };
                assert_eq!(
                    response.selfreg.expect("selfreg settings").hotkey_status,
                    vec![status],
                    "read uses hotkey status at database execution"
                );
            } else {
                let (reply, received) = tokio::sync::oneshot::channel();
                db.write_command(WriteCommand {
                    completion: None,
                    settings: Some(PreparedSettings {
                        mcp: tokio::sync::watch::channel(Default::default()).0,
                        system,
                        notify: Arc::new(|_| Ok(())),
                        autostart: Default::default(),
                    }),
                    request: WriteRequest::SettingsSet(Default::default()),
                    reply,
                })
                .expect("settings write");
                received
                    .blocking_recv()
                    .expect("write reply")
                    .expect("settings response");
            }
            assert_eq!(
                db.selfreg
                    .selfreg
                    .as_ref()
                    .expect("service")
                    .focus_preview_count(),
                1,
                "settings preserve the pending preview"
            );
        }
    }

    #[test]
    fn selfreg_cache_and_publication_refresh_after_data_delete_commits() {
        use quartz_domain::selfreg::{
            common, ctdp,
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
            .set_selfreg_enabled(quartz_data::store::selfreg::Enablement::Enabled)
            .expect("enable");
        fixture.database.sync_selfreg().expect("load");
        let object: ObjectId = "00000000-0000-4000-8000-000000000001"
            .parse()
            .expect("object");
        let uuid: RequestId = "10000000-0000-4000-8000-000000000001"
            .parse()
            .expect("request");
        let definition: ctdp::ChainDefinition = serde_json::from_value(serde_json::json!({"version":1,"id":object,"name":"Retained","marker":"Desk","task":{"kind":"open"},"observability":"on_computer"})).expect("definition");
        let date = "1970-01-01".parse().expect("logical date");
        let range = quartz_data::query::calendar::DayCalendar::new(
            date,
            quartz_domain::calendar::DayStartOffset::MIDNIGHT,
        )
        .expect("local deletion day")
        .range;
        let context = common::Context {
            at: UtcMillis::new(range.start),
            logical_day: common::LogicalDay {
                date,
                start: UtcMillis::new(range.start),
                end: UtcMillis::new(range.end),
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
        db.selfreg
            .selfreg
            .as_mut()
            .expect("service")
            .handle(&mut db.store.selfreg(), &mut db.registry, request, &context)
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
