use super::Fixture;
use crate::{
    core::app::{
        MainCommand,
        database::commit::{CommitEvent, dispatch_commit},
    },
    persistence::dispatch::{
        PreparedSettings, TestCommit, WriteChange, WriteCommand, WriteCommit, WriteEffects,
        WriteRequest, WriteResponse,
    },
};
use quartz_data::store::selfreg::{Enablement, test_support::SelfregTestSupport};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

fn enable(fixture: &mut Fixture) {
    fixture
        .database
        .store
        .set_selfreg_enabled(Enablement::Enabled)
        .expect("enable");
    fixture.database.sync_selfreg().expect("load selfreg");
    fixture._commands.try_iter().for_each(drop);
    fixture
        .database
        .publish_versions()
        .expect("initial versions");
    fixture._commands.try_iter().for_each(drop);
}

#[test]
fn settings_notification_precedes_sync_and_failure_skips_hotkeys() {
    for notification_succeeds in [false, true] {
        let mut fixture = Fixture::new();
        let notified = Arc::new(AtomicBool::new(false));
        let publications = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&notified);
        let counted = Arc::clone(&publications);
        let commands = fixture._commands.clone();
        fixture.database.main.wake = Arc::new(move || {
            assert!(
                observed.load(Ordering::SeqCst),
                "settings notification precedes sync"
            );
            assert!(matches!(commands.try_recv(), Ok(MainCommand::Selfreg(_))));
            counted.fetch_add(1, Ordering::SeqCst);
        });
        let (reply, received) = tokio::sync::oneshot::channel();
        fixture
            .database
            .write_command(WriteCommand {
                completion: None,
                request: WriteRequest::SettingsSet(
                    serde_json::from_value(serde_json::json!({"selfreg":{"enabled":true}}))
                        .expect("settings update"),
                ),
                settings: Some(PreparedSettings {
                    mcp: tokio::sync::watch::channel(Default::default()).0,
                    system: quartz_schema::settings::EffectiveUiSettings {
                        resident: Default::default(),
                        prewarm: Default::default(),
                        ui_language: quartz_schema::state::UiLanguage::English,
                        locale: None,
                    },
                    notify: Arc::new(move |_| {
                        notified.store(true, Ordering::SeqCst);
                        if notification_succeeds {
                            Ok(())
                        } else {
                            Err(crate::core::app::ports::QueueUiError)
                        }
                    }),
                    autostart: Default::default(),
                }),
                reply,
            })
            .expect("dispatch settings");
        let result = received.blocking_recv().expect("reply");
        if notification_succeeds {
            result.expect("successful settings notification");
        } else {
            assert_eq!(
                serde_json::to_value(result.expect_err("notification failure"))
                    .expect("error JSON"),
                serde_json::json!({"code": "internal"})
            );
        }
        assert_eq!(
            publications.load(Ordering::SeqCst),
            if notification_succeeds { 2 } else { 1 }
        );
        assert_eq!(fixture.database.selfreg.sync_calls, 1);
    }
}

#[test]
fn version_phase_refreshes_monitoring_only_for_pending_metadata() {
    let mut fixture = Fixture::new();
    enable(&mut fixture);
    fixture
        .database
        .publish_versions()
        .expect("unchanged versions");
    assert!(fixture._commands.is_empty());
    let now = fixture.database.now().expect("clock");
    WriteRequest::BumpMetadata {
        outcome: TestCommit::Commit,
    }
    .execute(
        &mut fixture.database.store,
        now.utc,
        None,
        &mut fixture.database.registry,
    )
    .expect("metadata write");
    fixture
        .database
        .publish_versions()
        .expect("changed versions");
    assert!(matches!(
        fixture._commands.try_recv(),
        Ok(MainCommand::Selfreg(_))
    ));
    fixture
        .database
        .publish_versions()
        .expect("consumed versions");
    assert!(fixture._commands.is_empty());
}

#[test]
fn rules_refresh_monitoring_before_capture_notification() {
    for metadata_pending in [false, true] {
        let mut fixture = Fixture::new();
        enable(&mut fixture);
        if metadata_pending {
            fixture
                .database
                .store
                .test_metadata_write(TestCommit::Commit)
                .expect("pending metadata");
        }
        let feedback = fixture._feedback.clone();
        let commands = fixture._commands.clone();
        let publications = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&publications);
        fixture.database.main.wake = Arc::new(move || {
            assert!(
                feedback.is_empty(),
                "monitoring refresh precedes rules feedback"
            );
            assert!(matches!(commands.try_recv(), Ok(MainCommand::Selfreg(_))));
            counted.fetch_add(1, Ordering::SeqCst);
        });
        fixture
        .ipc(
            quartz_protocol::Op::RulesTextImport,
            serde_json::json!({"key":"user.commit","base_version":0,"text":Fixture::rule_text("user.commit", "classification", "builtin.classification")}),
        )
        .expect("rules write");
        assert_eq!(
            publications.load(Ordering::SeqCst),
            if metadata_pending { 2 } else { 1 }
        );
        fixture.take_rule_publication();
    }
}

#[test]
fn deletion_rebuild_failure_preserves_success_and_notifies_version_subscribers() {
    let mut fixture = Fixture::new();
    enable(&mut fixture);
    fixture.subscribe_category_day();
    let now = fixture.database.now().expect("clock");
    WriteRequest::BumpMetadata {
        outcome: TestCommit::Commit,
    }
    .execute(
        &mut fixture.database.store,
        now.utc,
        None,
        &mut fixture.database.registry,
    )
    .expect("pending metadata");
    fixture
        .database
        .store
        .selfreg()
        .test_execute("ALTER TABLE protocol_events RENAME TO saved_protocol_events")
        .expect("break replay storage");
    let previous_limit = std::time::Duration::from_secs(2);
    fixture.database.store.limit_write_wait(previous_limit);
    let mut result = Ok(WriteResponse::Accepted(quartz_schema::status::AcceptedBody));
    let (selfreg, mut database) = fixture.database.selfreg_parts();
    dispatch_commit(
        CommitEvent::UserWrite {
            commit: WriteCommit {
                effects: WriteEffects::RewriteFacts,
                change: WriteChange::DataDeleted,
            },
            result: &mut result,
            settings: None,
        },
        selfreg,
        &mut database,
    )
    .expect("post-commit rebuild failure does not interrupt dispatch");
    result.expect("committed write succeeds");
    assert!(
        !fixture.database.store.has_committed_metadata(),
        "version publication consumes committed metadata"
    );
    assert!(
        fixture
            ._versions
            .updates
            .has_changed()
            .expect("version publisher"),
        "version subscribers are notified despite the rebuild failure"
    );
    assert!(
        fixture._commands.is_empty(),
        "failed rebuild publishes no preview or monitoring state"
    );
    assert_eq!(
        fixture.database.store.limit_write_wait(previous_limit),
        previous_limit
    );
    fixture
        .database
        .store
        .selfreg()
        .test_execute("ALTER TABLE saved_protocol_events RENAME TO protocol_events")
        .expect("restore replay storage");
    fixture.database.sync_selfreg().expect("reload selfreg");
    assert!(matches!(
        fixture._commands.try_recv(),
        Ok(MainCommand::Selfreg(_))
    ));
}

#[test]
fn deletion_publication_failure_still_replies_and_wakes_after_versions() {
    use crate::persistence::{data::DataRequest, dispatch::WriteChannel};

    let mut fixture = Fixture::new();
    enable(&mut fixture);
    fixture.database.clock = Arc::new(super::TestClock(quartz_domain::capture::Timestamp {
        utc: quartz_domain::capture::UtcInstant::try_from(3 * 86_400_000 + 12 * 3_600_000)
            .expect("historical deletion clock"),
        mono: quartz_domain::capture::MonoInstant::from_millis(0),
    }));
    fixture
        .ipc(
            quartz_protocol::Op::AnnotationsCreate,
            serde_json::json!({"entities":[{
                "uuid":"00000000-0000-4000-8000-000000000321",
                "kind":"note",
                "start_utc_ms":82_800_000,
                "end_utc_ms":90_000_000,
                "label":"boundary note"
            }]}),
        )
        .expect("create data in the deletion range");
    fixture._commands.try_iter().for_each(drop);
    fixture.subscribe_category_day();
    fixture.database.store.selfreg().test_execute(
        "CREATE TRIGGER break_selfreg_publication AFTER DELETE ON annotations BEGIN INSERT OR REPLACE INTO settings(key,value) VALUES('selfreg.hotkeys','false'); END;",
    ).expect("inject post-delete publication failure");
    let updates = fixture._versions.updates.clone();
    let notified = Arc::new(AtomicBool::new(false));
    let observed = Arc::clone(&notified);
    let channel = WriteChannel::new();
    let port = channel
        .port
        .with_completion_wake(Arc::new(move |succeeded| {
            assert!(succeeded, "committed deletion completion succeeds");
            assert!(updates.has_changed().expect("version publisher"));
            observed.store(true, Ordering::SeqCst);
        }));
    let response = port
        .submit(WriteRequest::Data(DataRequest::DeleteRange(
            serde_json::from_value(
                serde_json::json!({"start_date":"1970-01-01","end_date":"1970-01-03"}),
            )
            .expect("delete range"),
        )))
        .expect("admit deletion");
    fixture
        .database
        .write_command(channel.receiver.try_recv().expect("deletion command"))
        .expect("post-commit publication failure does not interrupt notifications");
    assert!(matches!(
        response
            .blocking_recv()
            .expect("reply")
            .expect("committed deletion"),
        WriteResponse::DataDeleteRange(_)
    ));
    assert!(notified.load(Ordering::SeqCst));
    assert!(fixture.database.store.selfreg_settings().is_err());
    fixture
        .database
        .store
        .selfreg()
        .test_execute("DELETE FROM settings WHERE key='selfreg.hotkeys'")
        .expect("restore publication settings");
    fixture.database.sync_selfreg().expect("reload selfreg");
    assert!(matches!(
        fixture._commands.try_recv(),
        Ok(MainCommand::Selfreg(_))
    ));
}

#[test]
fn deletion_rebuild_publication_precedes_version_publication() {
    let mut fixture = Fixture::new();
    enable(&mut fixture);
    fixture.database.clock = Arc::new(super::TestClock(quartz_domain::capture::Timestamp {
        utc: quartz_domain::capture::UtcInstant::try_from(3 * 86_400_000 + 12 * 3_600_000)
            .expect("historical deletion clock"),
        mono: quartz_domain::capture::MonoInstant::from_millis(0),
    }));
    fixture
        .ipc(
            quartz_protocol::Op::AnnotationsCreate,
            serde_json::json!({"entities":[{
                "uuid":"00000000-0000-4000-8000-000000000321",
                "kind":"note",
                "start_utc_ms":82_800_000,
                "end_utc_ms":90_000_000,
                "label":"boundary note"
            }]}),
        )
        .expect("create data in the deletion range");
    fixture._commands.try_iter().for_each(drop);
    fixture.subscribe_category_day();
    let updates = fixture._versions.updates.clone();
    let observed_updates = updates.clone();
    let commands = fixture._commands.clone();
    let publications = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&publications);
    fixture.database.main.wake = Arc::new(move || {
        assert!(matches!(commands.try_recv(), Ok(MainCommand::Selfreg(_))));
        counted.fetch_add(1, Ordering::SeqCst);
        assert!(
            !observed_updates.has_changed().expect("version publisher"),
            "rebuild publishes before versions"
        );
    });
    fixture
        .ipc(
            quartz_protocol::Op::DataDeleteRange,
            serde_json::json!({"start_date":"1970-01-01","end_date":"1970-01-03"}),
        )
        .expect("delete historical range");
    assert_eq!(publications.load(Ordering::SeqCst), 1);
    assert!(
        updates.has_changed().expect("version publisher"),
        "date versions publish after the rebuild"
    );
}

#[test]
fn post_commit_publish_disconnect_stops_the_database_loop() {
    use crate::core::app::database::error::RunDatabaseLoopError;
    use crate::core::app::{MainChannel, SendMainCommandError};

    let mut fixture = Fixture::new();
    enable(&mut fixture);
    let channel = MainChannel::new(1);
    fixture.database.main.sender = channel.sender;
    drop(channel.receiver);
    let (commands, received) = crossbeam_channel::bounded(1);
    let (reply, response) = tokio::sync::oneshot::channel();
    commands
        .send(WriteCommand {
            completion: None,
            request: WriteRequest::BumpMetadata {
                outcome: TestCommit::Commit,
            },
            settings: None,
            reply,
        })
        .expect("queue write");
    fixture.database.user_writes = received;
    assert!(matches!(
        fixture.database.run(),
        Err(RunDatabaseLoopError::Publish {
            source: SendMainCommandError::Disconnected,
        })
    ));
    assert!(response.blocking_recv().is_err());
}

#[test]
fn deletion_and_settings_post_commit_publish_disconnects_propagate() {
    use crate::core::app::database::error::RunDatabaseLoopError;
    use crate::core::app::{MainChannel, SendMainCommandError};

    for change in [
        WriteChange::DataDeleted,
        WriteChange::SettingsChanged {
            hotkeys_changed: true,
        },
    ] {
        let mut fixture = Fixture::new();
        enable(&mut fixture);
        let channel = MainChannel::new(1);
        fixture.database.main.sender = channel.sender;
        drop(channel.receiver);
        let mut result = Ok(WriteResponse::Accepted(quartz_schema::status::AcceptedBody));
        let (selfreg, mut database) = fixture.database.selfreg_parts();
        assert!(matches!(
            dispatch_commit(
                CommitEvent::UserWrite {
                    commit: WriteCommit {
                        effects: WriteEffects::None,
                        change,
                    },
                    result: &mut result,
                    settings: None,
                },
                selfreg,
                &mut database,
            ),
            Err(RunDatabaseLoopError::Publish {
                source: SendMainCommandError::Disconnected,
            })
        ));
    }
}

#[test]
fn capture_post_commit_publish_disconnect_propagates() {
    use crate::core::app::database::error::RunDatabaseLoopError;
    use crate::core::app::{MainChannel, SendMainCommandError};
    use crate::persistence::{FlushProgress, PersistenceOutcome, PersistenceResult};

    let mut fixture = Fixture::new();
    enable(&mut fixture);
    fixture
        .database
        .store
        .test_metadata_write(TestCommit::Commit)
        .expect("committed metadata");
    let channel = MainChannel::new(1);
    fixture.database.main.sender = channel.sender;
    drop(channel.receiver);
    let mut result = PersistenceResult {
        feedback: Vec::new(),
        effects: Vec::new(),
        outcome: PersistenceOutcome::Ready,
        progress: FlushProgress::Committed { commands: 1 },
        checkpoints: Vec::new(),
    };
    let (selfreg, mut database) = fixture.database.selfreg_parts();
    assert!(matches!(
        dispatch_commit(
            CommitEvent::CaptureCommitted(&mut result),
            selfreg,
            &mut database,
        ),
        Err(RunDatabaseLoopError::Publish {
            source: SendMainCommandError::Disconnected,
        })
    ));
}

#[test]
fn mcp_settings_published_before_settings_reply() {
    use quartz_schema::settings::{McpPrivacy, McpSettings};
    for notification_succeeds in [true, false] {
        let mut fixture = Fixture::new();
        let expected = McpSettings {
            enabled: true,
            privacy: McpPrivacy::Detailed,
            allow_write: false,
        };
        let (published, settings) = tokio::sync::watch::channel(McpSettings::default());
        let (reply, received) = tokio::sync::oneshot::channel();
        let received = Arc::new(std::sync::Mutex::new(received));
        let observed_reply = Arc::clone(&received);
        let observed_settings = settings.clone();
        let reader = std::sync::Mutex::new(
            quartz_data::store::ReadOnlyStore::open_facts(
                &fixture._directory.path().join("quartz.db"),
            )
            .expect("settings reader"),
        );
        let mut ports = crate::persistence::dispatch::SettingsPorts::for_test();
        let system = ports.system;
        ports.mcp = published;
        ports.notify = Arc::new(move |_| {
            assert_eq!(*observed_settings.borrow(), expected);
            assert!(matches!(
                observed_reply.lock().expect("reply lock").try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            ));
            let stored = reader
                .lock()
                .expect("reader lock")
                .settings_response(system, Default::default())
                .expect("committed settings");
            assert_eq!(stored.mcp, expected);
            if notification_succeeds {
                Ok(())
            } else {
                Err(crate::core::app::ports::QueueUiError)
            }
        });
        fixture
            .database
            .write_command(WriteCommand {
                completion: None,
                request: WriteRequest::SettingsSet(
                    serde_json::from_value(
                        serde_json::json!({"mcp":{"enabled":true,"privacy":"detailed"}}),
                    )
                    .expect("MCP update"),
                ),
                settings: Some(PreparedSettings {
                    mcp: ports.mcp,
                    system: ports.system,
                    notify: ports.notify,
                    autostart: Default::default(),
                }),
                reply,
            })
            .expect("settings write");
        assert_eq!(*settings.borrow(), expected);
        let result = received
            .lock()
            .expect("reply lock")
            .try_recv()
            .expect("settings reply");
        if notification_succeeds {
            let WriteResponse::Settings(response) = result.expect("settings success") else {
                panic!("settings response")
            };
            assert_eq!(response.mcp, expected);
        } else {
            assert!(result.is_err());
        }
    }
}

#[test]
fn failed_mcp_settings_write_is_not_published() {
    use quartz_schema::settings::McpSettings;
    let mut fixture = Fixture::new();
    quartz_data::store::test_support::capture::corrupt_setting(
        &mut fixture.database.store,
        quartz_data::store::SettingKey::MetadataVersion,
        &i64::MAX.to_string(),
    )
    .expect("exhaust metadata version");
    let (published, settings) = tokio::sync::watch::channel(McpSettings::default());
    let (reply, mut received) = tokio::sync::oneshot::channel();
    let ports = crate::persistence::dispatch::SettingsPorts::for_test();
    fixture
        .database
        .write_command(WriteCommand {
            completion: None,
            request: WriteRequest::SettingsSet(
                serde_json::from_value(
                    serde_json::json!({"mcp":{"enabled":true,"privacy":"detailed"}}),
                )
                .expect("MCP update"),
            ),
            settings: Some(PreparedSettings {
                mcp: published.clone(),
                system: ports.system,
                notify: Arc::new(|_| panic!("failed settings must not notify")),
                autostart: Default::default(),
            }),
            reply,
        })
        .expect("failed write handled");
    assert!(received.try_recv().expect("settings reply").is_err());
    assert_eq!(*settings.borrow(), McpSettings::default());
    assert!(!settings.has_changed().expect("publisher"));
    assert_eq!(
        fixture.database.store.mcp_settings().expect("rolled back"),
        McpSettings::default()
    );
}
