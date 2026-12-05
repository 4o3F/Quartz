use crate::persistence::{CheckpointCollection, Persistence, PersistenceState};
use quartz_data::store::capture::*;

use domain::*;
use quartz_data::store::IntegerCode;
use quartz_data::store::TableName;
use quartz_data::store::test_support::capture as fixtures;
use quartz_domain::calendar::DayStartOffset;
use quartz_domain::capture as domain;
use std::collections::BTreeSet;

use crate::persistence::test_support::CaptureFixture as Fixture;
use quartz_data::store::capture::test_support::*;

#[test]
fn review_persists_resolved_content_in_new_window_generation() {
    let mut fixture = Fixture::new(at(0));
    fixture.persist(
        at(0),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    let CaptureEvent::Foreground {
        foreground: Foreground::Window { mut facts, privacy },
        ..
    } = foreground(1, "Settings")
    else {
        panic!("window fixture")
    };
    facts.class = "ApplicationFrameWindow".into();
    facts.app = AppIdentity::Unresolved(facts.class.clone());
    facts.metadata_source = MetadataSource::Unavailable;
    facts.exe_name = None;
    facts.display_name = facts.class.clone();
    fixture.persist(
        at(0),
        CaptureEvent::Foreground {
            source: ObservationSource::Review,
            foreground: Foreground::Window {
                facts: facts.clone(),
                privacy: privacy.clone(),
            },
        },
    );
    facts.app = AppIdentity::Aumid("SettingsPackage!Settings".into());
    facts.metadata_source = MetadataSource::Process;
    facts.exe_name = Some("systemsettings.exe".into());
    facts.display_name = "Settings".into();
    for time in [100, 200] {
        fixture.persist(
            at(time),
            CaptureEvent::Foreground {
                source: ObservationSource::Review,
                foreground: Foreground::Window {
                    facts: facts.clone(),
                    privacy: privacy.clone(),
                },
            },
        );
    }
    let instances =
        fixtures::windows_by_generation(&mut fixture.store).expect("persisted window instances");
    assert_eq!(instances.len(), 2, "content identity needs a new instance");
    let unresolved = instances.first().expect("fixture element 0");
    let resolved = instances.get(1).expect("fixture element 1");
    assert_eq!(unresolved.generation, 0);
    assert_eq!(resolved.generation, 1);
    assert_eq!(resolved.hwnd, unresolved.hwnd);
    assert_eq!(resolved.pid, unresolved.pid);
    assert_eq!(
        resolved.process_created_utc_ms,
        unresolved.process_created_utc_ms
    );
    assert_ne!(resolved.app_id, unresolved.app_id);
    assert_eq!(unresolved.last_seen_utc_ms, 100);
    assert_eq!(unresolved.retired_utc_ms, Some(100));
    assert_eq!(resolved.first_seen_utc_ms, 100);
    assert_eq!(resolved.last_seen_utc_ms, 200);
    let app = fixtures::application_by_id(&mut fixture.store, resolved.app_id)
        .expect("resolved content application");
    assert_eq!(app.identity_key, facts.app.key());
    assert_eq!(app.exe_name, facts.exe_name);
    assert_eq!(app.display_name, facts.display_name);

    let intervals = fixture.intervals();
    assert_eq!(intervals.len(), 2);
    assert_eq!(
        intervals
            .first()
            .expect("fixture element 0")
            .window_instance_id,
        unresolved.id
    );
    assert_eq!(
        intervals.first().expect("fixture element 0").app_id,
        Some(unresolved.app_id)
    );
    assert_eq!(
        intervals
            .get(1)
            .expect("fixture element 1")
            .window_instance_id,
        resolved.id
    );
    assert_eq!(
        intervals.get(1).expect("fixture element 1").app_id,
        Some(resolved.app_id)
    );
}

#[test]
fn frame_aumid_metadata_enrichment_updates_app_without_new_persisted_instance() {
    let mut fixture = Fixture::new(at(0));
    fixture.persist(
        at(0),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    let CaptureEvent::Foreground {
        foreground: Foreground::Window { mut facts, privacy },
        ..
    } = foreground(1, "private window title")
    else {
        panic!("frame fixture")
    };
    facts.class = "ApplicationFrameWindow".into();
    facts.app = AppIdentity::Aumid("SettingsPackage!Settings".into());
    facts.metadata_source = MetadataSource::Frame;
    facts.exe_name = None;
    facts.display_name = "SettingsPackage!Settings".into();
    fixture.persist(
        at(0),
        CaptureEvent::Foreground {
            source: ObservationSource::Review,
            foreground: Foreground::Window {
                facts: facts.clone(),
                privacy: privacy.clone(),
            },
        },
    );
    facts.metadata_source = MetadataSource::Process;
    facts.exe_name = Some("systemsettings.exe".into());
    facts.display_name = "Settings".into();
    fixture.persist(
        at(10),
        CaptureEvent::Foreground {
            source: ObservationSource::Review,
            foreground: Foreground::Window {
                facts: facts.clone(),
                privacy,
            },
        },
    );
    let instances = fixtures::windows(&mut fixture.store).expect("persisted frame instance");
    assert_eq!(
        instances.len(),
        1,
        "metadata enrichment must preserve the instance"
    );
    let instance = instances.first().expect("fixture element 0");
    assert_eq!(instance.generation, 0);
    let app = fixtures::application_by_id(&mut fixture.store, instance.app_id)
        .expect("enriched application");
    assert_eq!(app.identity_key, facts.app.key());
    assert_eq!(app.exe_name, facts.exe_name);
    assert_eq!(app.display_name, facts.display_name);
    let changes = fixture.store.take_committed_versions();
    assert_eq!(
        changes.metadata_version,
        Some(1),
        "metadata enrichment invalidates historical display fields"
    );
    let intervals = fixture.intervals();
    assert_eq!(intervals.len(), 1);
    assert_eq!(
        intervals
            .first()
            .expect("fixture element 0")
            .window_instance_id,
        instance.id
    );
    assert_eq!(
        intervals.first().expect("fixture element 0").app_id,
        Some(instance.app_id)
    );
}

#[test]
fn frame_observations_preserve_stored_metadata_across_new_window_instances() {
    let mut fixture = Fixture::new(at(0));
    fixture.persist(
        at(0),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    let CaptureEvent::Foreground {
        foreground: Foreground::Window { mut facts, privacy },
        ..
    } = foreground(1, "private title")
    else {
        panic!("frame fixture")
    };
    facts.app = AppIdentity::Aumid("SettingsPackage!Settings".into());
    facts.exe_name = Some("systemsettings.exe".into());
    facts.display_name = "设置".into();
    fixture.persist(
        at(0),
        CaptureEvent::Foreground {
            source: ObservationSource::Review,
            foreground: Foreground::Window {
                facts: facts.clone(),
                privacy: privacy.clone(),
            },
        },
    );
    let process = fixtures::application_by_identity(&mut fixture.store, facts.app.key())
        .expect("stored process application");
    facts.handle = WindowHandle::new(2);
    facts.metadata_source = MetadataSource::Frame;
    facts.exe_name = None;
    facts.display_name = "SettingsPackage!Settings".into();
    fixture.persist(
        at(10),
        CaptureEvent::Foreground {
            source: ObservationSource::Review,
            foreground: Foreground::Window {
                facts: facts.clone(),
                privacy: privacy.clone(),
            },
        },
    );
    let preserved = fixtures::application_by_identity(&mut fixture.store, facts.app.key())
        .expect("application after frame observation");
    assert_eq!(preserved.id, process.id);
    assert_eq!(preserved.exe_name, process.exe_name);
    assert_eq!(preserved.display_name, process.display_name);
    facts.handle = WindowHandle::new(3);
    facts.app = AppIdentity::Aumid("NewPackage!App".into());
    facts.display_name = "NewPackage!App".into();
    fixture.persist(
        at(20),
        CaptureEvent::Foreground {
            source: ObservationSource::Review,
            foreground: Foreground::Window {
                facts: facts.clone(),
                privacy: privacy.clone(),
            },
        },
    );
    let placeholder = fixtures::application_by_identity(&mut fixture.store, facts.app.key())
        .expect("new frame-only application");
    assert!(placeholder.exe_name.is_none());
    assert_eq!(placeholder.display_name, facts.display_name);
    facts.metadata_source = MetadataSource::Process;
    facts.exe_name = Some("new-app.exe".into());
    facts.display_name = "New application".into();
    fixture.persist(
        at(30),
        CaptureEvent::Foreground {
            source: ObservationSource::Review,
            foreground: Foreground::Window {
                facts: facts.clone(),
                privacy,
            },
        },
    );
    let upgraded = fixtures::application_by_identity(&mut fixture.store, facts.app.key())
        .expect("process-enriched application");
    assert_eq!(upgraded.id, placeholder.id);
    assert_eq!(upgraded.exe_name, facts.exe_name);
    assert_eq!(upgraded.display_name, facts.display_name);
}

#[test]
fn real_core_script_round_trips_and_conserves_persisted_duration() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    fixture.persist(at(100), foreground(2, "second"));
    fixture.persist(at(200), CaptureEvent::Destroy(WindowId::from_persisted(1)));
    fixture.persist(
        at(300),
        CaptureEvent::SetTimedState(TimedState {
            policy: TimedPolicy::Pause,
            started: at(300).utc,
            until: at(10_000).utc,
        }),
    );
    fixture.persist(
        at(400),
        CaptureEvent::CancelTimedPolicy(TimedPolicyKind::Pause),
    );
    fixture.persist(
        at(500),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    fixture.persist(
        at(600),
        CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
    );
    fixture.persist(at(600), foreground(2, "second"));
    fixture.persist(at(700), CaptureEvent::ClockChanged(ClockChange::TimeChange));
    fixture.persist(at(700), foreground(2, "third"));
    fixture.persist(at(800), CaptureEvent::EventOverload);
    fixture.persist(at(900), foreground(2, "fourth"));
    fixture.persist(at(1000), CaptureEvent::Shutdown);
    let rows = fixture.intervals();
    assert!(rows.len() >= 4);
    assert!(
        rows.iter()
            .all(|row| row.confirmed_utc_ms.is_none() && row.confirmed_mono_ms.is_none())
    );
    for row in &rows {
        assert_eq!(
            row.duration_ms,
            Some(row.end_mono_ms.expect("closed") - row.start_mono_ms)
        );
    }
    assert_eq!(
        fixtures::application_count(&mut fixture.store).expect("apps"),
        1
    );
    assert_eq!(
        fixtures::window_count(&mut fixture.store).expect("windows"),
        2
    );
    assert!(fixtures::retired_window_count(&mut fixture.store).expect("retired") >= 1);
    let mut persisted = vec![CaptureWrite::OpenRun {
        run: RunId::new(1),
        at: at(0),
    }];
    let segments = fixtures::segments_by_id(&mut fixture.store).expect("segments");
    for segment in segments {
        let key =
            SegmentId::from_persisted(u64::try_from(segment.id.expect("id")).expect("positive id"));
        persisted.push(CaptureWrite::OpenClockSegment {
            segment: key,
            at: Capture::timestamp(segment.start_utc_ms, segment.start_mono_ms).expect("time"),
        });
        for row in rows
            .iter()
            .filter(|row| Some(row.clock_segment_id) == segment.id)
        {
            let id =
                RowId::from_persisted(u64::try_from(row.id.expect("id")).expect("positive id"));
            persisted.push(CaptureWrite::OpenInterval(OpenInterval {
                id,
                segment: key,
                session: SessionKey::from_persisted(1),
                start: Capture::timestamp(row.start_utc_ms, row.start_mono_ms).expect("time"),
                fact: IntervalFact::NoForeground(NoForegroundReason::Empty),
            }));
            persisted.push(CaptureWrite::CloseInterval {
                id,
                at: Capture::timestamp(
                    row.end_utc_ms.expect("closed"),
                    row.end_mono_ms.expect("closed"),
                )
                .expect("time"),
                reason: IntervalEndReason::Shutdown,
            });
        }
        let availability =
            fixtures::availability_in_segment(&mut fixture.store, segment.id.expect("id"))
                .expect("availability");
        for row in availability {
            let id = RowId::from_persisted(
                u64::try_from(row.id.expect("id")).expect("positive id") + 10_000,
            );
            persisted.push(CaptureWrite::OpenAvailability(OpenAvailability {
                id,
                segment: key,
                reason: AvailabilityReason::Stopped(StopReason::Locked),
                start: Capture::timestamp(row.start_utc_ms, row.start_mono_ms).expect("time"),
                idle: None,
            }));
            persisted.push(CaptureWrite::CloseAvailability {
                id,
                at: Capture::timestamp(
                    row.end_utc_ms.expect("closed"),
                    row.end_mono_ms.expect("closed"),
                )
                .expect("time"),
                reason: AvailabilityEndReason::Shutdown,
            });
        }
        let gaps =
            fixtures::gaps_in_segment(&mut fixture.store, segment.id.expect("id")).expect("gaps");
        for row in gaps {
            persisted.push(CaptureWrite::RecordGap(CaptureGap {
                segment: key,
                range: TimeRange {
                    start: Capture::timestamp(row.start_utc_ms, row.start_mono_ms).expect("time"),
                    end: Capture::timestamp(row.end_utc_ms, row.end_mono_ms).expect("time"),
                },
                reason: GapReason::EventOverload,
            }));
        }
        persisted.push(CaptureWrite::CloseClockSegment {
            segment: key,
            at: Capture::timestamp(
                segment.end_utc_ms.expect("closed"),
                segment.end_mono_ms.expect("closed"),
            )
            .expect("time"),
            reason: ClockEndReason::RunEnd,
        });
    }
    persisted.push(CaptureWrite::CloseRun {
        run: RunId::new(1),
        at: at(1000),
        reason: RunEndReason::Shutdown,
    });
    domain::test_support::assert_conservation(&persisted);
}

#[test]
fn failed_switch_rolls_back_close_open_dictionaries_and_key_mapping() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let mut parts = fixture.step(at(100), foreground(2, "new title"));
    parts
        .batch
        .as_mut()
        .expect("switch batch")
        .writes
        .push(CaptureWrite::OpenRun {
            run: RunId::new(1),
            at: at(100),
        });
    let _ = fixture.shell.accept(parts, at(100));
    let failed = fixture
        .shell
        .flush(&mut fixture.store, at(100), CheckpointCollection::Skip);
    assert!(matches!(
        failed.failure(),
        Some(ExecuteCaptureBatchError::Database { .. })
    ));
    let rows = fixture.intervals();
    assert_eq!(rows.len(), 1);
    assert!(
        rows.first()
            .expect("fixture element 0")
            .end_utc_ms
            .is_none()
    );
    assert_eq!(
        fixtures::titles_count(&mut fixture.store).expect("title count"),
        1
    );
    assert!(matches!(failed.state(), PersistenceState::Failed { commands } if commands > 0));
}

#[test]
fn recovery_closes_each_row_at_its_confirmation_and_splits_midnight() {
    let day = u64::try_from(limits::UTC_DAY.as_millis()).expect("day");
    let mut fixture = Fixture::new(at(day - 1000));
    fixture.ready(at(day - 1000));
    fixture.persist(
        at(day - 500),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    fixture.persist(at(day + 1000), CaptureEvent::Wake);
    // Simulate durable independent confirmations from a checkpoint before process death.
    fixtures::confirm_recovery_rows(&mut fixture.store, i64::try_from(day + 1000).expect("time"))
        .expect("confirm recovery rows");
    fixture.store.take_committed_versions();
    let opened = Persistence::open(&mut fixture.store, metadata()).expect("recover");
    let effects = fixture.store.take_committed_versions();
    assert_eq!(
        effects
            .facts
            .iter()
            .filter(|fact| fact.key.source.0 == quartz_data::store::DataSource::Availability.code())
            .map(|fact| fact.key.day.0)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
    let stored = fixture.store.version_state().expect("recovered versions");
    for fact in effects.facts {
        assert_eq!(stored.days.get(&fact.key), Some(&fact.version));
    }
    assert_eq!(opened.startup.next_run, RunId::new(2));
    let masks = fixtures::availability_by_id(&mut fixture.store).expect("masks");
    assert_eq!(masks.len(), 2);
    assert_eq!(
        masks.first().expect("fixture element 0").end_reason,
        Some(quartz_data::store::AvailabilityEndReason::MidnightSplit)
    );
    assert_eq!(
        masks.get(1).expect("fixture element 1").end_reason,
        Some(quartz_data::store::AvailabilityEndReason::CrashRecovered)
    );
    assert!(
        masks
            .iter()
            .all(|row| row.confirmed_utc_ms.is_none() && row.confirmed_mono_ms.is_none())
    );
    let run = fixtures::first_run(&mut fixture.store).expect("run");
    assert_eq!(
        run.end_reason,
        Some(quartz_data::store::RunEndReason::CrashRecovered)
    );
    assert!(run.confirmed_utc_ms.is_none());
    let versions = fixtures::availability_version_dates(&mut fixture.store).expect("versions");
    assert_eq!(versions, vec![0, 1]);
}

#[test]
fn checkpoint_is_atomic_and_advances_every_open_row() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let mut keys = CaptureKeys::default();
    let metadata = metadata();
    let recovered = fixture
        .store
        .capture(&mut keys, &metadata)
        .load_recoverable()
        .expect("load")
        .remove(0);
    let availability_id = recovered.next_row;
    fixture
        .store
        .capture_transaction(&mut keys, &metadata, |capture| {
            capture.execute_writes(
                RunId::new(1),
                &[CaptureWrite::OpenAvailability(OpenAvailability {
                    id: availability_id,
                    segment: recovered
                        .segments
                        .first()
                        .expect("fixture element 0")
                        .segment,
                    reason: AvailabilityReason::Idle,
                    start: at(10),
                    idle: Some(IdleRecord {
                        last_input: at(0),
                        start: at(10),
                        detected: at(10),
                        policy: IdlePolicy {
                            threshold: std::time::Duration::from_millis(10),
                            version: 1,
                        },
                    }),
                })],
            )
        })
        .expect("open overlapping idle mask");
    let point = Checkpoint {
        run: recovered.run,
        segment: recovered
            .segments
            .first()
            .expect("fixture element 0")
            .segment,
        interval: Some(
            recovered
                .intervals
                .first()
                .expect("fixture element 0")
                .row
                .id,
        ),
        web: None,
        availability: vec![availability_id],
        at: at(100),
        commit_by_mono: at(1000).mono,
    };
    let failure = fixture
        .store
        .capture_transaction(&mut keys, &metadata, |capture| {
            capture.execute_writes(
                RunId::new(1),
                &[
                    CaptureWrite::Checkpoint(point.clone()),
                    CaptureWrite::OpenRun {
                        run: RunId::new(1),
                        at: at(100),
                    },
                ],
            )
        });
    assert!(matches!(
        failure,
        Err(ExecuteCaptureBatchError::Database { .. })
    ));
    assert_eq!(
        fixture
            .intervals()
            .first()
            .expect("fixture element 0")
            .confirmed_mono_ms,
        Some(0)
    );
    assert_eq!(
        fixtures::availability_confirmation(&mut fixture.store).expect("idle confirmation"),
        Some(10)
    );
    fixture
        .store
        .capture_transaction(&mut keys, &metadata, |capture| {
            capture.execute_writes(RunId::new(1), &[CaptureWrite::Checkpoint(point)])
        })
        .expect("checkpoint");
    assert_eq!(
        fixture
            .intervals()
            .first()
            .expect("fixture element 0")
            .confirmed_mono_ms,
        Some(100)
    );
    assert_eq!(
        fixtures::availability_confirmation(&mut fixture.store).expect("idle confirmation"),
        Some(100)
    );
    assert_eq!(
        fixtures::run_confirmation(&mut fixture.store).expect("run confirmation"),
        Some(100)
    );
    assert_eq!(
        fixtures::segment_confirmation(&mut fixture.store).expect("segment confirmation"),
        Some(100)
    );
}

#[test]
fn deadlines_round_trip_and_invalid_time_rolls_back() {
    let mut fixture = Fixture::new(at(0));
    fixture.persist(
        at(1),
        CaptureEvent::RegisterDeadline {
            owner: SchedulerKind::Midnight,
            deadline: Deadline::Utc(at(5000).utc),
        },
    );
    let mut keys = CaptureKeys::default();
    let metadata = metadata();
    let startup = fixture
        .store
        .capture(&mut keys, &metadata)
        .load_startup()
        .expect("startup");
    assert_eq!(startup.deadlines.len(), 1);
    assert_eq!(
        startup.deadlines.first().expect("fixture element 0").owner,
        SchedulerKind::Midnight
    );
    assert_eq!(
        startup.deadlines.first().expect("fixture element 0").at,
        at(5000).utc
    );
    assert!(startup.last_segment.is_some());
    let invalid = Timestamp {
        utc: UtcInstant::new(jiff::Timestamp::from_nanosecond(1).expect("timestamp")),
        mono: at(0).mono,
    };
    let error = fixture
        .store
        .capture_transaction(&mut keys, &metadata, |capture| {
            capture.execute_writes(
                RunId::new(2),
                &[CaptureWrite::OpenRun {
                    run: RunId::new(2),
                    at: invalid,
                }],
            )
        });
    assert!(matches!(error, Err(ExecuteCaptureBatchError::Time { .. })));
}

#[test]
fn database_failure_retains_batches_then_writes_loss_before_new_facts() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let parts = fixture.step(at(100), foreground(2, "queued private title"));
    let _ = fixture.shell.accept(parts, at(100));
    fixtures::make_read_only(&mut fixture.store).expect("read only");
    let failed = fixture
        .shell
        .flush(&mut fixture.store, at(100), CheckpointCollection::Skip);
    assert!(matches!(
        failed.failure(),
        Some(ExecuteCaptureBatchError::Database { .. })
    ));
    assert!(matches!(failed.state(), PersistenceState::Failed { commands } if commands > 0));
    assert_eq!(fixture.intervals().len(), 1);
    let overdue = at(100)
        .checked_advance(limits::BACKLOG_RETENTION)
        .expect("retention");
    let expired = fixture
        .shell
        .flush(&mut fixture.store, overdue, CheckpointCollection::Skip);
    assert!(
        expired
            .feedback
            .iter()
            .any(|event| matches!(event, CaptureEvent::BatchDiscarded(_)))
    );
    assert!(expired.feedback.iter().any(|event| matches!(
        event,
        CaptureEvent::PersistenceGap {
            reason: GapReason::DatabaseError,
            ..
        }
    )));
    for feedback in expired.feedback {
        let parts = fixture.step(overdue, feedback);
        let _ = fixture.shell.accept(parts, overdue);
    }
    let parts = fixture.step(overdue, foreground(2, "recovered title"));
    let _ = fixture.shell.accept(parts, overdue);
    fixtures::resume_writes(&mut fixture.store).expect("writable");
    let recovered = fixture
        .shell
        .flush(&mut fixture.store, overdue, CheckpointCollection::Skip);
    assert!(recovered.failure().is_none(), "{:?}", recovered.failure());
    assert!(
        matches!(recovered.progress, crate::persistence::FlushProgress::Committed { commands } if commands > 0)
    );
    assert!(matches!(
        recovered.state(),
        PersistenceState::Buffered { .. }
    ));
    assert_eq!(
        fixtures::gap_count(&mut fixture.store).expect("repair precedes fresh facts"),
        1
    );
    let repaired = fixture.intervals();
    assert_eq!(
        repaired.len(),
        1,
        "fresh facts wait for the loss transaction"
    );
    assert_eq!(
        repaired.first().expect("fixture element 0").end_mono_ms,
        Some(0)
    );
    assert_eq!(
        fixtures::titles_count_by_text_recovered(&mut fixture.store)
            .expect("recovery title is still pending"),
        0
    );
    let facts = fixture
        .shell
        .flush(&mut fixture.store, overdue, CheckpointCollection::Skip);
    assert!(facts.failure().is_none(), "{:?}", facts.failure());
    assert!(
        matches!(facts.progress, crate::persistence::FlushProgress::Committed { commands } if commands > 0)
    );
    assert_eq!(facts.state(), PersistenceState::Ready);
    let gaps = fixtures::gaps_by_id(&mut fixture.store).expect("loss rows");
    assert_eq!(gaps.len(), 2);
    assert_eq!(
        gaps.first().expect("fixture element 0").reason,
        quartz_data::store::GapReason::DatabaseError
    );
    assert_eq!(gaps.first().expect("fixture element 0").start_mono_ms, 0);
    assert_eq!(gaps.first().expect("fixture element 0").end_mono_ms, 100);
    assert_eq!(
        gaps.get(1).expect("fixture element 1").reason,
        quartz_data::store::GapReason::DatabaseError
    );
    assert_eq!(
        gaps.get(1).expect("fixture element 1").start_mono_ms,
        gaps.first().expect("fixture element 0").end_mono_ms
    );
    assert_eq!(
        gaps.get(1).expect("fixture element 1").end_mono_ms,
        i64::try_from(overdue.mono).expect("time")
    );
    assert_eq!(
        fixture
            .intervals()
            .last()
            .expect("fresh fact")
            .start_mono_ms,
        gaps.get(1).expect("fixture element 1").end_mono_ms
    );
    assert_eq!(
        fixture
            .intervals()
            .first()
            .expect("fixture element 0")
            .end_reason,
        Some(quartz_data::store::IntervalEndReason::CaptureGap)
    );
    assert_eq!(
        fixtures::titles_count(&mut fixture.store).expect("dictionary"),
        2
    );
    assert_eq!(
        fixtures::titles_count_by_text_queued(&mut fixture.store).expect("lost title absent"),
        0
    );
    assert!(
        fixture
            .intervals()
            .last()
            .expect("fresh interval")
            .end_utc_ms
            .is_none()
    );
}

#[test]
fn availability_bulk_split_preserves_idle_evidence_and_exception() {
    let mut fixture = Fixture::new(at(0));
    let mut keys = CaptureKeys::default();
    let metadata = metadata();
    let recovered = fixture
        .store
        .capture(&mut keys, &metadata)
        .load_recoverable()
        .expect("load")
        .remove(0);
    let segment = recovered
        .segments
        .first()
        .expect("fixture element 0")
        .segment;
    let key = RowId::from_persisted(1);
    let idle = IdleRecord {
        last_input: at(0),
        start: at(100),
        detected: at(200),
        policy: IdlePolicy {
            threshold: std::time::Duration::from_millis(100),
            version: 9,
        },
    };
    let day = u64::try_from(limits::UTC_DAY.as_millis()).expect("day");
    fixture
        .store
        .capture_transaction(&mut keys, &metadata, |capture| {
            capture.execute_writes(
                RunId::new(1),
                &[
                    CaptureWrite::OpenAvailability(OpenAvailability {
                        id: key,
                        segment,
                        reason: AvailabilityReason::Idle,
                        start: at(100),
                        idle: Some(idle),
                    }),
                    CaptureWrite::CloseAvailability {
                        id: key,
                        at: at(day * 100 + 100),
                        reason: AvailabilityEndReason::Exception(IdleException::KeepTiming),
                    },
                ],
            )
        })
        .expect("split long idle mask");
    let rows = fixtures::availability_by_start(&mut fixture.store).expect("pieces");
    assert_eq!(rows.len(), 101);
    assert!(rows.iter().all(|row| row.last_input_utc_ms == Some(0)
        && row.detected_utc_ms == Some(200)
        && row.threshold_ms == Some(100)
        && row.policy_version == 9));
    assert!(rows[..100].iter().all(|row| row.exception.is_none()
        && row.end_reason == Some(quartz_data::store::AvailabilityEndReason::MidnightSplit)));
    assert_eq!(
        rows.get(100).expect("fixture element 100").exception,
        Some(quartz_data::store::IdleException::KeepTiming)
    );
    assert_eq!(
        rows.get(100).expect("fixture element 100").end_reason,
        Some(quartz_data::store::AvailabilityEndReason::Resumed)
    );
}

#[test]
fn queue_capacity_discards_whole_batch_and_persists_identity_free_gap() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let mut parts = fixture.step(at(100), foreground(2, "discarded title"));
    let batch = parts.batch.as_mut().expect("batch");
    batch.writes = vec![
        CaptureWrite::ClearDeadline {
            owner: SchedulerKind::Midnight
        };
        limits::WRITE_QUEUE_CAPACITY + 1
    ];
    let outcome = fixture.shell.accept(parts, at(100));
    assert!(
        outcome
            .feedback
            .iter()
            .any(|event| matches!(event, CaptureEvent::BatchDiscarded(_)))
    );
    assert!(outcome.feedback.iter().any(|event| matches!(
        event,
        CaptureEvent::PersistenceGap {
            reason: GapReason::WriteQueueOverload,
            ..
        }
    )));
    let result = fixture
        .shell
        .flush(&mut fixture.store, at(100), CheckpointCollection::Skip);
    assert!(result.failure().is_none(), "{:?}", result.failure());
    let gaps = fixtures::gaps(&mut fixture.store).expect("gaps");
    assert_eq!(gaps.len(), 1);
    assert_eq!(
        gaps.first().expect("fixture element 0").reason,
        quartz_data::store::GapReason::WriteQueueOverload
    );
    assert_eq!(gaps.first().expect("fixture element 0").start_mono_ms, 0);
    assert_eq!(gaps.first().expect("fixture element 0").end_mono_ms, 100);
    assert_eq!(
        fixture
            .intervals()
            .first()
            .expect("fixture element 0")
            .end_mono_ms,
        Some(0)
    );
    assert_eq!(
        fixtures::first_gap_version(&mut fixture.store).expect("gap version"),
        1
    );
    let schema = include_str!("../../../quartz-data/migrations/20261116000000_schema_v1/up.sql");
    let columns = schema
        .split("CREATE TABLE capture_gaps (")
        .nth(1)
        .expect("gap schema")
        .split(");")
        .next()
        .expect("column list");
    for forbidden in ["app_id", "title_id", "domain_id", "window_instance_id"] {
        assert!(!columns.contains(forbidden));
    }
}

#[test]
fn flush_waits_one_second_and_keeps_command_groups_bounded() {
    let mut fixture = Fixture::new(at(0));
    let parts = fixture.step(
        at(1),
        CaptureEvent::RegisterDeadline {
            owner: SchedulerKind::Midnight,
            deadline: Deadline::Utc(at(5000).utc),
        },
    );
    let _ = fixture.shell.accept(parts, at(1));
    assert!(
        fixture
            .shell
            .flush_due(&mut fixture.store, at(1000), CheckpointCollection::Skip)
            .feedback
            .is_empty()
    );
    assert!(
        fixture
            .shell
            .flush_due(&mut fixture.store, at(1001), CheckpointCollection::Skip)
            .feedback
            .iter()
            .any(|event| matches!(event, CaptureEvent::Committed(_)))
    );
    for _ in 0..70 {
        let parts = fixture.step(
            at(1002),
            CaptureEvent::RegisterDeadline {
                owner: SchedulerKind::Midnight,
                deadline: Deadline::Utc(at(5000).utc),
            },
        );
        let _ = fixture.shell.accept(parts, at(1002));
    }
    let result = fixture
        .shell
        .flush_due(&mut fixture.store, at(1002), CheckpointCollection::Skip);
    assert!(result.failure().is_none());
    assert_eq!(
        result
            .feedback
            .iter()
            .filter(|event| matches!(event, CaptureEvent::Committed(_)))
            .count(),
        64
    );
    assert!(matches!(
        result.state(),
        PersistenceState::Buffered { commands: 6 }
    ));
}

#[test]
fn crash_recovery_preserves_open_foreground_and_idle_confirmations() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    fixture.persist(
        at(200_000),
        CaptureEvent::Idle(IdleSample {
            tick: std::time::Duration::from_millis(200_000),
            last_input: LastInput::Tick(0),
            policy: IdlePolicy {
                threshold: limits::IDLE_THRESHOLD,
                version: 7,
            },
            exceptions: Vec::new(),
        }),
    );
    let opened =
        Persistence::open(&mut fixture.store, metadata()).expect("recover foreground and idle");
    let mut restarted = opened.persistence;
    let startup = opened.startup;
    assert_eq!(startup.next_run, RunId::new(2));
    let rows = fixture.intervals();
    assert_eq!(
        rows.first().expect("fixture element 0").end_reason,
        Some(quartz_data::store::IntervalEndReason::CrashRecovered)
    );
    assert_eq!(
        rows.first().expect("fixture element 0").end_utc_ms,
        Some(200_000)
    );
    assert_eq!(
        rows.first().expect("fixture element 0").duration_ms,
        Some(200_000)
    );
    assert!(
        rows.first()
            .expect("fixture element 0")
            .confirmed_utc_ms
            .is_none()
            && rows
                .first()
                .expect("fixture element 0")
                .confirmed_mono_ms
                .is_none()
    );
    let idle = fixtures::first_availability(&mut fixture.store).expect("idle row");
    assert_eq!(
        idle.end_reason,
        Some(quartz_data::store::AvailabilityEndReason::CrashRecovered)
    );
    assert_eq!(idle.end_mono_ms, Some(200_000));
    assert_eq!(idle.last_input_utc_ms, Some(0));
    assert_eq!(idle.detected_utc_ms, Some(200_000));
    assert_eq!(idle.policy_version, 7);
    assert!(idle.confirmed_utc_ms.is_none() && idle.confirmed_mono_ms.is_none());
    let segment = fixtures::first_segment(&mut fixture.store).expect("closed segment");
    assert_eq!(
        segment.end_reason,
        Some(quartz_data::store::ClockEndReason::CrashRecovered)
    );
    assert!(segment.confirmed_utc_ms.is_none() && segment.confirmed_mono_ms.is_none());
    let StartedCapture { mut core, step } =
        CaptureCore::start(startup.next_run, at(210_000)).expect("new run");
    let _ = restarted.accept(step.into_parts(startup.next_run), at(210_000));
    assert!(
        restarted
            .flush(&mut fixture.store, at(210_000), CheckpointCollection::Skip)
            .failure()
            .is_none()
    );
    for event in [
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
        foreground(1, "new run title"),
    ] {
        let parts = core
            .step(CaptureInput {
                at: at(210_000),
                rules: fixture.rules.clone(),
                event,
            })
            .expect("new run event")
            .into_parts(startup.next_run);
        let _ = restarted.accept(parts, at(210_000));
        assert!(
            restarted
                .flush(&mut fixture.store, at(210_000), CheckpointCollection::Skip)
                .failure()
                .is_none()
        );
    }
    let rows = fixture.intervals();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows.first().expect("fixture element 0").sequence,
        rows.get(1).expect("fixture element 1").sequence
    );
    assert_ne!(
        rows.first().expect("fixture element 0").clock_segment_id,
        rows.get(1).expect("fixture element 1").clock_segment_id
    );
    assert_ne!(
        rows.first().expect("fixture element 0").window_instance_id,
        rows.get(1).expect("fixture element 1").window_instance_id
    );
}

#[test]
fn checkpoint_commit_deadline_preempts_the_batch_wait() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let parts = fixture.step(at(59_000), CaptureEvent::Wake);
    assert!(parts.batch.as_ref().expect("checkpoint batch").writes.iter().any(|write| matches!(write, CaptureWrite::Checkpoint(point) if point.commit_by_mono == at(60_000).mono)));
    let _ = fixture.shell.accept(parts, at(59_900));
    assert!(
        fixture
            .shell
            .flush_due(&mut fixture.store, at(59_999), CheckpointCollection::Skip)
            .feedback
            .is_empty()
    );
    let result =
        fixture
            .shell
            .flush_due(&mut fixture.store, at(60_000), CheckpointCollection::Skip);
    assert!(result.failure().is_none());
    assert!(
        result
            .feedback
            .iter()
            .any(|event| matches!(event, CaptureEvent::Committed(_)))
    );
    assert_eq!(
        fixture
            .intervals()
            .first()
            .expect("fixture element 0")
            .confirmed_mono_ms,
        Some(59_000)
    );
}

#[test]
fn closed_fact_commits_within_batch_deadline_and_advances_open_confirmation() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let closed = at(100);
    let deadline = closed
        .checked_advance(limits::BATCH_WAIT)
        .expect("commit deadline");
    let parts = fixture.step(closed, foreground(2, "after close"));
    let _ = fixture.shell.accept(parts, closed);
    assert_eq!(fixture.shell.next_deadline(), Some(deadline.mono));
    let early = closed
        .checked_advance(limits::BATCH_WAIT - std::time::Duration::from_millis(1))
        .expect("before deadline");
    assert!(
        fixture
            .shell
            .flush_due(&mut fixture.store, early, CheckpointCollection::Skip)
            .feedback
            .is_empty()
    );
    assert!(
        fixture
            .intervals()
            .first()
            .expect("fixture element 0")
            .end_mono_ms
            .is_none()
    );
    let committed =
        fixture
            .shell
            .flush_due(&mut fixture.store, deadline, CheckpointCollection::Skip);
    assert!(committed.failure().is_none(), "{:?}", committed.failure());
    assert_eq!(committed.state(), PersistenceState::Ready);
    let rows = fixture.intervals();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows.first().expect("fixture element 0").end_mono_ms,
        Some(100)
    );
    assert_eq!(
        rows.first().expect("fixture element 0").end_reason,
        Some(quartz_data::store::IntervalEndReason::Switch)
    );
    assert_eq!(
        rows.first().expect("fixture element 0").confirmed_mono_ms,
        None
    );
    assert_eq!(rows.get(1).expect("fixture element 1").start_mono_ms, 100);
    assert_eq!(
        rows.get(1).expect("fixture element 1").confirmed_mono_ms,
        Some(100)
    );
}

#[test]
fn recovery_decode_error_identifies_the_table_column_row_and_value() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let row_id = fixture
        .intervals()
        .first()
        .expect("fixture element 0")
        .id
        .expect("interval id");
    fixtures::corrupt_interval_start(&mut fixture.store).expect("corrupt interval start");
    let error =
        Persistence::open(&mut fixture.store, metadata()).expect_err("invalid persisted time");
    let RecoverCaptureError::Load {
        source:
            LoadRecoverableRunError::Decode {
                source: DecodeCaptureRowError::Time { field, value, .. },
            },
    } = error
    else {
        panic!("expected load decode error: {error:?}");
    };
    assert_eq!(field.table, TableName::Intervals);
    assert_eq!(field.column, fixtures::interval_start_column());
    assert_eq!(field.row_id, Some(row_id));
    assert_eq!(value, -7);
}

#[test]
fn startup_decode_failure_is_classified_as_startup_and_rolls_back_recovery() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let key = Capture::deadline_key(SchedulerKind::Midnight);
    fixtures::corrupt_setting(&mut fixture.store, key, "invalid").expect("invalid saved deadline");
    fixture.store.take_committed_versions();
    let versions_before = fixture
        .store
        .version_state()
        .expect("versions before recovery");
    let error =
        Persistence::open(&mut fixture.store, metadata()).expect_err("invalid startup value");
    assert!(fixture.store.take_committed_versions().facts.is_empty());
    assert_eq!(
        fixture
            .store
            .version_state()
            .expect("versions after rollback")
            .days,
        versions_before.days
    );
    let RecoverCaptureError::Startup {
        source:
            LoadCaptureStartupError::Setting {
                source:
                    quartz_data::store::AccessSettingError::Json {
                        key: actual_key, ..
                    },
            },
    } = error
    else {
        panic!("expected startup setting error: {error:?}");
    };
    assert_eq!(actual_key, quartz_data::store::SettingKey::MidnightDeadline);
    assert!(
        fixture
            .intervals()
            .first()
            .expect("fixture element 0")
            .end_utc_ms
            .is_none(),
        "startup failure rolls back the prior settlement writes"
    );
}

#[test]
fn timed_application_and_audible_grants_follow_foreground_scope_and_two_hour_cap() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let app = AppIdentity::Exe("c:\\app.exe".into());
    for policy in [
        TimedPolicy::AppExemption(app.clone()),
        TimedPolicy::Audible(app.clone()),
    ] {
        fixture.persist(
            at(0),
            CaptureEvent::SetTimedState(TimedState {
                policy,
                started: at(0).utc,
                until: at(10_000_000).utc,
            }),
        );
    }
    fixture.persist(at(200_000), CaptureEvent::Idle(idle_sample(200_000)));
    assert_eq!(
        fixtures::idle_interval_count(&mut fixture.store).expect("foreground exemptions"),
        0
    );
    let mut other = foreground(2, "other");
    if let CaptureEvent::Foreground {
        foreground: Foreground::Window { facts, .. },
        ..
    } = &mut other
    {
        facts.app = AppIdentity::Exe("c:\\other.exe".into());
    }
    fixture.persist(at(200_001), other);
    fixture.persist(at(200_002), CaptureEvent::Idle(idle_sample(200_002)));
    assert_eq!(
        fixtures::idle_interval_count(&mut fixture.store).expect("other application becomes idle"),
        1
    );
    let opened =
        Persistence::open(&mut fixture.store, metadata()).expect("restore scoped settings");
    assert_eq!(opened.startup.policies.len(), 2);
    for state in opened.startup.policies {
        assert_eq!(state.until, at(7_200_000).utc);
        assert_eq!(state.started, at(0).utc);
    }
}

#[test]
fn policy_clear_and_capture_boundary_rollback_in_one_transaction() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    fixture.persist(
        at(1),
        CaptureEvent::SetTimedState(TimedState {
            policy: TimedPolicy::KeepTiming,
            started: at(1).utc,
            until: at(60_000).utc,
        }),
    );
    let mut parts = fixture.step(
        at(2),
        CaptureEvent::CancelTimedPolicy(TimedPolicyKind::KeepTiming),
    );
    let batch = parts.batch.as_mut().expect("policy boundary batch");
    assert!(batch.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseInterval {
            reason: IntervalEndReason::PolicyChanged,
            ..
        }
    )));
    batch.writes.push(CaptureWrite::OpenRun {
        run: RunId::new(1),
        at: at(2),
    });
    let _ = fixture.shell.accept(parts, at(2));
    let failed = fixture
        .shell
        .flush(&mut fixture.store, at(2), CheckpointCollection::Skip);
    assert!(failed.failure().is_some());
    assert_eq!(
        fixtures::timed_policies_count_by_kind_keep_timing(&mut fixture.store)
            .expect("policy row rolled back"),
        1
    );
    assert!(
        fixture
            .intervals()
            .last()
            .expect("current interval")
            .end_utc_ms
            .is_none()
    );
}

#[test]
fn running_keep_timing_expiration_clears_policy_with_capture_boundary() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    fixture.persist(
        at(1),
        CaptureEvent::SetTimedState(TimedState {
            policy: TimedPolicy::KeepTiming,
            started: at(1).utc,
            until: at(100).utc,
        }),
    );
    let parts = fixture.step(at(100), CaptureEvent::Wake);
    let writes = &parts.batch.as_ref().expect("expiration transaction").writes;
    assert!(writes.iter().any(|write| matches!(
        write,
        CaptureWrite::ClearTimedPolicy(TimedPolicyKind::KeepTiming)
    )));
    assert!(writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseInterval {
            reason: IntervalEndReason::PolicyChanged,
            ..
        }
    )));
    let _ = fixture.shell.accept(parts, at(100));
    assert!(
        fixture
            .shell
            .flush(&mut fixture.store, at(100), CheckpointCollection::Skip)
            .failure()
            .is_none()
    );
    assert_eq!(
        fixtures::timed_policies_count_by_kind_keep_timing(&mut fixture.store)
            .expect("cleared policy"),
        0
    );
}

#[test]
fn restored_audible_deadline_waits_for_fresh_foreground_evidence() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let state = TimedState {
        policy: TimedPolicy::Audible(AppIdentity::Exe("c:\\app.exe".into())),
        started: at(0).utc,
        until: at(600_000).utc,
    };
    fixture.persist(at(0), CaptureEvent::RestoreTimedState(state.clone()));
    fixture.persist(at(200_000), CaptureEvent::Idle(idle_sample(200_000)));
    let idle = fixtures::first_idle_interval(&mut fixture.store)
        .expect("old browser evidence is not reused");
    assert!(idle.end_utc_ms.is_none());
    fixture.persist(
        at(200_001),
        CaptureEvent::RestoreTimedState(TimedState {
            until: at(600_001).utc,
            ..state.clone()
        }),
    );
    fixture.persist(at(200_002), foreground(2, "reviewed browser"));
    fixture.persist(at(200_003), CaptureEvent::Idle(idle_sample(200_003)));
    let retained = fixtures::first_idle_interval(&mut fixture.store)
        .expect("changing the deadline does not refresh browser evidence");
    assert!(retained.end_utc_ms.is_none());
    fixture.persist(at(200_004), CaptureEvent::SetTimedState(state));
    fixture.persist(at(200_005), foreground(3, "fresh browser"));
    fixture.persist(at(200_006), CaptureEvent::Idle(idle_sample(200_006)));
    let idle = fixtures::first_idle_interval(&mut fixture.store).expect("fresh audible evidence");
    assert_eq!(
        idle.end_reason,
        Some(quartz_data::store::AvailabilityEndReason::Resumed)
    );
    assert_eq!(
        idle.exception,
        Some(quartz_data::store::IdleException::Audible)
    );
}

#[test]
fn restored_privacy_value_applies_until_expiration_and_clears_atomically() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    fixture.persist(
        at(0),
        CaptureEvent::SetTimedState(TimedState {
            policy: TimedPolicy::Privacy(PrivacyMode::NoTitles),
            started: at(0).utc,
            until: at(100).utc,
        }),
    );
    let mut keys = CaptureKeys::default();
    let metadata = metadata();
    let startup = fixture
        .store
        .capture(&mut keys, &metadata)
        .load_startup()
        .expect("load complete policy value");
    let state = startup
        .policies
        .into_iter()
        .find(|state| state.owner() == TimedPolicyKind::Privacy)
        .expect("persisted privacy mode");
    assert_eq!(state.policy, TimedPolicy::Privacy(PrivacyMode::NoTitles));
    fixture.persist(at(0), CaptureEvent::RestoreTimedState(state));
    fixture.persist(at(1), foreground(2, "withheld"));
    assert_eq!(
        fixture
            .intervals()
            .last()
            .expect("private foreground")
            .capture_level,
        quartz_data::store::CaptureLevel::TitleHidden
    );
    fixture.persist(at(100), CaptureEvent::Wake);
    fixture.persist(at(101), foreground(3, "allowed"));
    assert_eq!(
        fixture
            .intervals()
            .last()
            .expect("fresh foreground")
            .capture_level,
        quartz_data::store::CaptureLevel::Full
    );
    assert_eq!(
        fixtures::timed_policies_count_by_kind_privacy(&mut fixture.store)
            .expect("expired privacy settings"),
        0
    );
}

#[test]
fn restored_pause_remains_stopped_until_its_policy_deadline() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    fixture.persist(
        at(0),
        CaptureEvent::RestoreTimedState(TimedState {
            policy: TimedPolicy::Pause,
            started: at(0).utc,
            until: at(100).utc,
        }),
    );
    assert!(
        matches!(fixture.core.state(), CaptureState::Stopped { reasons, .. } if reasons.contains(&StopReason::Paused))
    );
    fixture.persist(at(100), CaptureEvent::Wake);
    fixture.persist(at(101), foreground(2, "resumed"));
    assert!(matches!(fixture.core.state(), CaptureState::Tracking(_)));
    assert_eq!(
        fixtures::timed_policies_count_by_kind_pause(&mut fixture.store)
            .expect("expired pause settings"),
        0
    );
}

#[test]
fn policy_scope_upserts_applications_and_restores_identity_after_display_rename() {
    let mut fixture = Fixture::new(at(0));
    let app = AppIdentity::Unresolved("TestClass".into());
    let state = TimedState {
        policy: TimedPolicy::AppExemption(app.clone()),
        started: at(0).utc,
        until: at(100).utc,
    };
    fixture.persist(at(0), CaptureEvent::SetTimedState(state.clone()));
    fixture.persist(at(1), CaptureEvent::SetTimedState(state.clone()));
    assert_eq!(
        fixtures::application_count_by_identity(&mut fixture.store, app.key())
            .expect("one application"),
        1
    );
    let scope = fixtures::timed_policies_application_id_first_app_exemption(&mut fixture.store)
        .expect("application scope")
        .expect("scoped policy");
    fixtures::rename_application(&mut fixture.store, scope, "Friendly name")
        .expect("rename application");
    let opened = Persistence::open(&mut fixture.store, metadata()).expect("restore scoped policy");
    assert_eq!(opened.startup.policies, vec![state]);
}

#[test]
fn clock_confirmation_invalidates_query_versions_before_first_foreground_fact() {
    let mut fixture = Fixture::new(at(0));
    let range = quartz_data::query::input::QueryRange {
        start: 0,
        end: 60_000,
    };
    let before = fixture.store.version_state().expect("initial versions");
    fixture.persist(at(59_000), CaptureEvent::Wake);
    assert!(fixture.intervals().is_empty());
    let after = fixture.store.version_state().expect("confirmed versions");
    let before = quartz_data::query::versions::VersionState::from_stored(
        before,
        quartz_domain::rules::registry::SnapshotHashes {
            classification: quartz_domain::rules::ContentHash::of("classification-test"),
            extraction: quartz_domain::rules::ContentHash::of("extraction-test"),
            privacy: quartz_domain::rules::ContentHash::of("privacy-test"),
        },
    )
    .expect("version state")
    .digest(range)
    .expect("digest");
    let after = quartz_data::query::versions::VersionState::from_stored(
        after,
        quartz_domain::rules::registry::SnapshotHashes {
            classification: quartz_domain::rules::ContentHash::of("classification-test"),
            extraction: quartz_domain::rules::ContentHash::of("extraction-test"),
            privacy: quartz_domain::rules::ContentHash::of("privacy-test"),
        },
    )
    .expect("version state")
    .digest(range)
    .expect("digest");
    assert_ne!(
        before, after,
        "clock-only coverage changes invalidate cursors and day subscriptions"
    );
}

fn idle_sample(tick_ms: u64) -> IdleSample {
    IdleSample {
        tick: std::time::Duration::from_millis(tick_ms),
        last_input: LastInput::Tick(0),
        policy: IdlePolicy::default(),
        exceptions: Vec::new(),
    }
}

#[test]
fn offline_web_privacy_never_interns_the_browser_title() {
    for field in [
        quartz_domain::rules::Field::Domain,
        quartz_domain::rules::Field::TabTitle,
        quartz_domain::rules::Field::BrowserProfile,
    ] {
        let mut fixture = Fixture::new(at(0));
        fixture.hide_web_field(field);
        fixture.persist(
            at(0),
            CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
        );
        let mut event = foreground(1, "offline database secret");
        if let CaptureEvent::Foreground {
            foreground: Foreground::Window { privacy, .. },
            ..
        } = &mut event
        {
            privacy.browser = BrowserContext::Offline;
        }
        fixture.persist(at(10), event);
        let rows = fixture.intervals();
        let browser = rows
            .iter()
            .find(|row| row.kind == quartz_data::store::IntervalKind::Window)
            .expect("browser interval");
        assert_eq!(browser.start_utc_ms, 10);
        assert!(rows.iter().all(|row| row.title_id.is_none()));
        assert_eq!(
            fixtures::titles_count(&mut fixture.store).expect("title dictionary"),
            0
        );
    }
}

#[test]
fn uninitialized_startup_discard_repairs_only_the_uncommitted_range() {
    enum LostBoundary {
        Unlock,
        Ready,
    }
    for boundary in [LostBoundary::Unlock, LostBoundary::Ready] {
        let mut fixture = Fixture::new(at(0));
        fixture.persist(
            at(10),
            CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
        );
        let lost_at;
        let settled_at;
        let mut parts = match boundary {
            LostBoundary::Unlock => {
                lost_at = at(20);
                settled_at = at(10);
                fixture.step(
                    lost_at,
                    CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
                )
            }
            LostBoundary::Ready => {
                fixture.persist(
                    at(20),
                    CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
                );
                lost_at = at(30);
                settled_at = at(20);
                fixture.step(
                    lost_at,
                    CaptureEvent::Session(SessionStatus::Ready(BTreeSet::from([
                        StopReason::Locked,
                    ]))),
                )
            }
        };
        // Exceed the command budget while retaining the real batch coverage.
        parts.batch.as_mut().expect("batch").writes.resize(
            limits::WRITE_QUEUE_CAPACITY + 1,
            CaptureWrite::ClearDeadline {
                owner: SchedulerKind::Idle,
            },
        );
        let accepted = fixture.shell.accept(parts, lost_at);
        assert!(
            accepted
                .feedback
                .iter()
                .any(|event| matches!(event, CaptureEvent::BatchDiscarded(_)))
        );
        let repaired = fixture
            .shell
            .flush(&mut fixture.store, lost_at, CheckpointCollection::Skip);
        assert!(
            repaired.failure().is_none(),
            "startup repair failed: {:?}",
            repaired.failure()
        );
        let gaps = fixtures::gaps_by_id(&mut fixture.store).expect("gaps");
        assert_eq!(gaps.len(), 2);
        assert_eq!(gaps.first().expect("fixture element 0").start_mono_ms, 0);
        assert_eq!(gaps.first().expect("fixture element 0").end_mono_ms, 10);
        assert_eq!(
            gaps.get(1).expect("fixture element 1").start_mono_ms,
            i64::try_from(settled_at.mono).expect("settled boundary")
        );
        assert_eq!(
            gaps.get(1).expect("fixture element 1").end_mono_ms,
            i64::try_from(lost_at.mono).expect("lost boundary")
        );
        let rows = fixtures::availability(&mut fixture.store).expect("availability");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows.first().expect("fixture element 0").start_mono_ms, 10);
        assert_eq!(
            rows.first().expect("fixture element 0").end_mono_ms,
            Some(i64::try_from(settled_at.mono).expect("settled boundary"))
        );
    }
}

impl Fixture {
    fn query_utc(
        &mut self,
        request: quartz_data::query::QueryRequest,
    ) -> quartz_data::query::QueryResponse {
        let mut reader = self.store.take_query_reader();
        let mut job = quartz_data::query::QueryJob::start_in_zone(
            crate::QUERY_LIMITS,
            &mut reader,
            request,
            self.rules.clone(),
            jiff::tz::TimeZone::UTC,
            || Ok(quartz_schema::state::Weekday::Monday),
        )
        .expect("start UTC query");
        let response = loop {
            if let Some(response) = job.advance().expect("derive persisted capture") {
                break response;
            }
        };
        self.store
            .return_query_reader(job.finish().expect("finish query"));
        response
    }
    fn query_day_utc(&mut self, date: &str) -> quartz_schema::query::QueryDayResponse {
        let response = self.query_utc(quartz_data::query::QueryRequest::Day(
            quartz_schema::query::QueryDayRequest {
                local_date: date.parse().expect("date"),
            },
        ));
        let quartz_data::query::QueryResponse::Day(day) = response else {
            panic!("day response")
        };
        day
    }
}

fn sampled(utc: &str, mono: u64) -> Timestamp {
    Timestamp {
        utc: UtcInstant::try_from(
            utc.parse::<jiff::Timestamp>()
                .expect("UTC")
                .as_millisecond(),
        )
        .expect("capture UTC"),
        mono: MonoInstant::from_millis(mono),
    }
}

#[test]
fn backward_jump_query_preserves_closed_segments_and_repeated_hour_totals() {
    const HOUR_MS: u64 = 3_600_000;
    let start = sampled("2025-01-02T10:00:00Z", 0);
    let mut fixture = Fixture::new(start);
    fixture.ready(start);
    let rollback = sampled("2025-01-02T09:30:00Z", HOUR_MS);
    fixture.persist(
        rollback,
        CaptureEvent::ClockChanged(ClockChange::TimeChange),
    );
    fixture.persist(rollback, foreground(1, "after rollback"));
    fixture.persist(
        sampled("2025-01-02T10:30:00Z", HOUR_MS * 2),
        CaptureEvent::Shutdown,
    );
    let day = fixture.query_day_utc("2025-01-02");
    assert_eq!(
        day.metrics.active_ms,
        i64::try_from(HOUR_MS * 2).expect("duration")
    );
    let repeated = day
        .hours
        .into_iter()
        .find(|hour| hour.local_start.starts_with("2025-01-02T10:"))
        .expect("repeated hour");
    assert_eq!(
        repeated
            .categories
            .iter()
            .map(|part| part.duration_ms)
            .sum::<i64>(),
        i64::try_from(HOUR_MS + HOUR_MS / 2).expect("duration")
    );
}

#[test]
fn suspended_intervening_day_loads_owning_clock_and_counts_offline_wall_time() {
    const HOUR_MS: u64 = 3_600_000;
    let start = sampled("2025-01-01T22:00:00Z", 0);
    let mut fixture = Fixture::new(start);
    fixture.ready(start);
    fixture.persist(
        sampled("2025-01-01T23:00:00Z", HOUR_MS),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    fixture.persist(
        sampled("2025-01-01T23:00:00Z", HOUR_MS),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Suspended)),
    );
    let resume = sampled("2025-01-03T07:00:00Z", HOUR_MS);
    fixture.persist(resume, CaptureEvent::ClockChanged(ClockChange::Resume));
    fixture.persist(
        resume,
        CaptureEvent::Stop(StopChange::End(StopReason::Suspended)),
    );
    fixture.persist(
        resume,
        CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
    );
    fixture.persist(resume, foreground(1, "resumed"));
    fixture.persist(
        sampled("2025-01-03T08:00:00Z", HOUR_MS * 2),
        CaptureEvent::Shutdown,
    );
    fixture
        .store
        .create_annotations(
            crate::persistence::dispatch::input::StoreInput::from(
                quartz_schema::annotations::AnnotationsCreateRequest {
                    entities: vec![quartz_schema::annotations::CreateAnnotation {
                        uuid: quartz_schema::annotations::AnnotationId(
                            "abcdef00-0000-4000-8000-000000000001"
                                .parse()
                                .expect("UUID"),
                        ),
                        kind: quartz_schema::annotations::AnnotationKind::OfflineActivity,
                        values: quartz_schema::annotations::AnnotationValues {
                            start_utc_ms: sampled("2025-01-02T12:00:00Z", 0)
                                .utc
                                .get()
                                .as_millisecond(),
                            end_utc_ms: sampled("2025-01-02T14:00:00Z", 0)
                                .utc
                                .get()
                                .as_millisecond(),
                            category: None,
                            label_preset: None,
                            label: None,
                            note: None,
                        },
                    }],
                },
            )
            .0,
            resume.utc,
        )
        .expect("offline activity");
    let day = fixture.query_day_utc("2025-01-02");
    assert_eq!(
        day.metrics.active_ms,
        i64::try_from(HOUR_MS * 2).expect("duration")
    );
    let response = fixture.query_utc(quartz_data::query::QueryRequest::SegmentDetail(
        quartz_schema::query::QuerySegmentDetailRequest {
            start_utc_ms: sampled("2025-01-01T22:00:00Z", 0)
                .utc
                .get()
                .as_millisecond(),
            end_utc_ms: sampled("2025-01-03T08:00:00Z", 0)
                .utc
                .get()
                .as_millisecond(),
            app: None,
            window_instance: None,
        },
    ));
    let quartz_data::query::QueryResponse::SegmentDetail(detail) = response else {
        panic!("detail response")
    };
    assert!(detail.intervals.iter().any(|segment| matches!(&segment.activity, quartz_schema::query::Activity::Stopped { reasons } if reasons.contains(&quartz_schema::query::QueryStopReason::Suspended) && reasons.contains(&quartz_schema::query::QueryStopReason::Locked))));
    assert_eq!(
        detail
            .intervals
            .iter()
            .filter(|segment| matches!(
                segment.activity,
                quartz_schema::query::Activity::OfflineActivity { .. }
            ))
            .map(|segment| segment.duration_ms)
            .sum::<i64>(),
        i64::try_from(HOUR_MS * 2).expect("wall duration")
    );
}

#[test]
fn backward_jump_before_old_segment_start_remains_queryable() {
    const HOUR_MS: u64 = 3_600_000;
    let start = sampled("2025-01-02T10:00:00Z", 0);
    let mut fixture = Fixture::new(start);
    fixture.ready(start);
    let rollback = sampled("2025-01-02T09:00:00Z", HOUR_MS);
    fixture.persist(
        rollback,
        CaptureEvent::ClockChanged(ClockChange::TimeChange),
    );
    fixture.persist(rollback, foreground(1, "after rollback"));
    fixture.persist(
        sampled("2025-01-02T09:30:00Z", HOUR_MS + HOUR_MS / 2),
        CaptureEvent::Shutdown,
    );
    let day = fixture.query_day_utc("2025-01-02");
    assert_eq!(
        day.metrics.active_ms,
        i64::try_from(HOUR_MS + HOUR_MS / 2).expect("duration")
    );
    let response = fixture.query_utc(quartz_data::query::QueryRequest::SegmentDetail(
        quartz_schema::query::QuerySegmentDetailRequest {
            start_utc_ms: start.utc.get().as_millisecond(),
            end_utc_ms: sampled("2025-01-02T11:00:00Z", 0)
                .utc
                .get()
                .as_millisecond(),
            app: None,
            window_instance: None,
        },
    ));
    let quartz_data::query::QueryResponse::SegmentDetail(detail) = response else {
        panic!("detail response")
    };
    let active: Vec<_> = detail
        .intervals
        .iter()
        .filter(|segment| segment.activity == quartz_schema::query::Activity::Active)
        .collect();
    assert_eq!(active.len(), 1);
    let old = active.first().expect("old segment");
    assert_eq!(
        old.clock_segment_id,
        Some(quartz_schema::query::ClockSegmentId(1))
    );
    assert_eq!(old.duration_ms, i64::try_from(HOUR_MS).expect("hour"));
}

struct LockBeforeSleep {
    start: &'static str,
    locked: &'static str,
    suspended: &'static str,
    resumed: &'static str,
    shutdown: &'static str,
}
impl LockBeforeSleep {
    const HALF_HOUR_MS: u64 = 30 * 60 * 1000;
    fn assert_exact_durations(self) {
        use quartz_schema::query::{Activity, QueryStopReason, TimelineSegment};
        let start = sampled(self.start, 0);
        let locked = sampled(self.locked, Self::HALF_HOUR_MS);
        let suspended = sampled(self.suspended, Self::HALF_HOUR_MS * 2);
        let resumed = sampled(self.resumed, Self::HALF_HOUR_MS * 2);
        let shutdown = sampled(self.shutdown, Self::HALF_HOUR_MS * 3);
        let mut fixture = Fixture::new(start);
        fixture.ready(start);
        fixture.persist(
            locked,
            CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
        );
        fixture.persist(
            suspended,
            CaptureEvent::Stop(StopChange::Begin(StopReason::Suspended)),
        );
        fixture.persist(resumed, CaptureEvent::ClockChanged(ClockChange::Resume));
        fixture.persist(
            resumed,
            CaptureEvent::Stop(StopChange::End(StopReason::Suspended)),
        );
        fixture.persist(
            resumed,
            CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
        );
        fixture.persist(resumed, foreground(1, "resumed"));
        fixture.persist(shutdown, CaptureEvent::Shutdown);
        let request = quartz_data::query::QueryRequest::SegmentDetail(
            quartz_schema::query::QuerySegmentDetailRequest {
                start_utc_ms: start.utc.get().as_millisecond(),
                end_utc_ms: shutdown.utc.get().as_millisecond(),
                app: None,
                window_instance: None,
            },
        );
        let quartz_data::query::QueryResponse::SegmentDetail(stopped) =
            fixture.query_utc(request.clone())
        else {
            panic!("detail")
        };
        let pre_sleep = stopped
            .intervals
            .iter()
            .find(|segment| {
                segment.start_utc_ms == locked.utc.get().as_millisecond()
                    && segment.end_utc_ms == suspended.utc.get().as_millisecond()
            })
            .expect("pre-sleep locked slice");
        assert_eq!(
            pre_sleep.activity,
            Activity::Stopped {
                reasons: vec![QueryStopReason::Locked]
            }
        );
        let half_hour = i64::try_from(Self::HALF_HOUR_MS).expect("duration");
        assert_eq!(
            pre_sleep.duration_ms, half_hour,
            "pre-sleep lock retains monotonic duration"
        );
        let sleeping: Vec<&TimelineSegment> = stopped.intervals.iter().filter(|segment| matches!(&segment.activity, Activity::Stopped { reasons } if reasons.contains(&QueryStopReason::Suspended))).collect();
        let sleep_ms = resumed.utc.get().as_millisecond() - suspended.utc.get().as_millisecond();
        assert_eq!(
            sleeping
                .iter()
                .map(|segment| segment.duration_ms)
                .sum::<i64>(),
            sleep_ms
        );
        assert!(sleeping.iter().all(|segment| matches!(&segment.activity, Activity::Stopped { reasons } if reasons.contains(&QueryStopReason::Locked))));
        let wall_ms = shutdown.utc.get().as_millisecond() - start.utc.get().as_millisecond();
        assert_eq!(
            stopped
                .intervals
                .iter()
                .map(|segment| segment.duration_ms)
                .sum::<i64>(),
            wall_ms,
            "unannotated duration conservation"
        );
        fixture
            .store
            .create_annotations(
                crate::persistence::dispatch::input::StoreInput::from(
                    quartz_schema::annotations::AnnotationsCreateRequest {
                        entities: vec![quartz_schema::annotations::CreateAnnotation {
                            uuid: quartz_schema::annotations::AnnotationId(
                                "abcdef00-0000-4000-8000-000000000002"
                                    .parse()
                                    .expect("UUID"),
                            ),
                            kind: quartz_schema::annotations::AnnotationKind::OfflineActivity,
                            values: quartz_schema::annotations::AnnotationValues {
                                start_utc_ms: locked.utc.get().as_millisecond(),
                                end_utc_ms: resumed.utc.get().as_millisecond(),
                                category: None,
                                label_preset: None,
                                label: None,
                                note: None,
                            },
                        }],
                    },
                )
                .0,
                resumed.utc,
            )
            .expect("offline activity covering lock and sleep");
        let quartz_data::query::QueryResponse::SegmentDetail(annotated) =
            fixture.query_utc(request)
        else {
            panic!("detail")
        };
        let offline: Vec<_> = annotated
            .intervals
            .iter()
            .filter(|segment| matches!(segment.activity, Activity::OfflineActivity { .. }))
            .collect();
        assert_eq!(
            offline
                .iter()
                .map(|segment| segment.duration_ms)
                .sum::<i64>(),
            half_hour + sleep_ms
        );
        assert_eq!(
            offline
                .iter()
                .filter(|segment| segment.clock_segment_id.is_some())
                .map(|segment| segment.duration_ms)
                .sum::<i64>(),
            half_hour
        );
        assert_eq!(
            annotated
                .intervals
                .iter()
                .map(|segment| segment.duration_ms)
                .sum::<i64>(),
            wall_ms,
            "annotated duration conservation"
        );
        let start_date = start
            .utc
            .get()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date();
        let end_date = shutdown
            .utc
            .get()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date();
        let mut date = start_date;
        let mut active_ms = 0;
        loop {
            let calendar = quartz_data::query::calendar::DayCalendar::in_zone(
                date,
                DayStartOffset::MIDNIGHT,
                jiff::tz::TimeZone::UTC,
            )
            .expect("calendar");
            let expected = calendar.range.end.min(shutdown.utc.get().as_millisecond())
                - calendar.range.start.max(start.utc.get().as_millisecond());
            let day = fixture.query_day_utc(&date.to_string());
            let metrics = day.metrics;
            assert_eq!(metrics.active_ms, expected, "day {date}");
            assert_eq!(
                day.hours
                    .iter()
                    .flat_map(|hour| &hour.categories)
                    .map(|part| part.duration_ms)
                    .sum::<i64>(),
                expected
            );
            active_ms += metrics.active_ms;
            if date == end_date {
                break;
            }
            date = date.tomorrow().expect("next date");
        }
        assert_eq!(
            active_ms, wall_ms,
            "daily aggregates conserve the complete run"
        );
    }
}

#[test]
fn lock_before_sleep_same_day_conserves_stopped_and_offline_durations() {
    LockBeforeSleep {
        start: "2025-01-02T10:00:00Z",
        locked: "2025-01-02T10:30:00Z",
        suspended: "2025-01-02T11:00:00Z",
        resumed: "2025-01-02T15:00:00Z",
        shutdown: "2025-01-02T15:30:00Z",
    }
    .assert_exact_durations();
}

#[test]
fn lock_before_sleep_across_midnight_conserves_stopped_and_offline_durations() {
    LockBeforeSleep {
        start: "2025-01-01T22:30:00Z",
        locked: "2025-01-01T23:00:00Z",
        suspended: "2025-01-01T23:30:00Z",
        resumed: "2025-01-02T07:30:00Z",
        shutdown: "2025-01-02T08:00:00Z",
    }
    .assert_exact_durations();
}

#[test]
fn confirmations_only_invalidate_new_availability_coverage() {
    use quartz_data::store::{UtcDay, VersionKey, VersionSource};
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    fixture.persist(
        at(10),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    const DAY: u64 = 86_400_000;
    fixture.persist(at(DAY + 10), CaptureEvent::Wake);
    fixture.store.take_committed_versions();
    fixture.persist(at(2 * DAY + 10), CaptureEvent::Wake);
    let changes = fixture.store.take_committed_versions();
    let historical = VersionKey {
        source: VersionSource(quartz_data::store::DataSource::Availability.code()),
        day: UtcDay(0),
    };
    assert!(
        !changes
            .facts
            .iter()
            .any(|version| version.key == historical),
        "already confirmed day remains valid"
    );
    assert!(
        changes
            .facts
            .iter()
            .any(|version| version.key.day == UtcDay(1) && version.key.source == historical.source)
    );
    assert!(
        changes
            .facts
            .iter()
            .any(|version| version.key.day == UtcDay(2) && version.key.source == historical.source)
    );
}

#[test]
fn closed_segment_mappings_are_retired_after_backlog_repair() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    for boundary in 1..=128 {
        fixture.persist(
            at(boundary * 1000),
            CaptureEvent::ClockChanged(ClockChange::Resume),
        );
        assert!(
            fixture.shell.segment_count() <= 1,
            "closed mappings must not grow with residence"
        );
    }
    let mut inspection = Inspection::open(fixture._directory.path());
    inspection.inject_write_failure();
    let parts = fixture.step(at(130_000), CaptureEvent::ClockChanged(ClockChange::Resume));
    let _ = fixture.shell.accept(parts, at(130_000));
    let failed = fixture
        .shell
        .flush(&mut fixture.store, at(130_000), CheckpointCollection::Skip);
    assert!(failed.failure().is_some());
    assert_eq!(
        fixture.shell.segment_count(),
        1,
        "failed mapping changes roll back"
    );
    let parts = fixture.step(at(131_000), CaptureEvent::ClockChanged(ClockChange::Resume));
    let _ = fixture.shell.accept(parts, at(131_000));
    fixtures::reject_gap_repairs(&mut fixture.store).expect("fail repair");
    let failed = fixture
        .shell
        .flush(&mut fixture.store, at(800_000), CheckpointCollection::Skip);
    assert!(failed.failure().is_some());
    inspection.restore_writes();
    fixtures::allow_gap_repairs(&mut fixture.store).expect("restore repair");
    for _ in 0..10 {
        let repaired =
            fixture
                .shell
                .flush(&mut fixture.store, at(800_000), CheckpointCollection::Skip);
        assert!(repaired.failure().is_none(), "{:?}", repaired.failure());
        if matches!(fixture.shell.state(), PersistenceState::Ready) {
            break;
        }
    }
    assert!(matches!(fixture.shell.state(), PersistenceState::Ready));
    assert!(fixture.shell.segment_count() <= 1);
}

#[test]
fn evicted_reused_handle_persists_a_distinct_window_row_and_new_application() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    for handle in
        2..=u64::try_from(domain::limits::WINDOW_INSTANCE_CAPACITY + 1).expect("test handles")
    {
        fixture.persist(at(handle), foreground(handle, "window"));
    }
    let CaptureEvent::Foreground {
        foreground: Foreground::Window { mut facts, privacy },
        ..
    } = foreground(1, "new application")
    else {
        panic!("window")
    };
    facts.app = AppIdentity::Exe("c:\\new.exe".into());
    facts.exe_name = Some("new.exe".into());
    facts.display_name = "New".into();
    fixture.persist(
        at(10_000),
        CaptureEvent::Foreground {
            source: ObservationSource::Review,
            foreground: Foreground::Window {
                facts: facts.clone(),
                privacy,
            },
        },
    );
    let instances = fixtures::handle_one_history(&mut fixture.store).expect("HWND history");
    assert_eq!(
        instances.len(),
        2,
        "reused evicted HWND needs a new database row"
    );
    assert_ne!(
        instances.first().expect("fixture element 0").app_id,
        instances.get(1).expect("fixture element 1").app_id
    );
    assert!(
        instances.get(1).expect("fixture element 1").generation
            > instances.first().expect("fixture element 0").generation
    );
    assert!(
        instances
            .first()
            .expect("fixture element 0")
            .retired_utc_ms
            .is_some()
    );
    let app = fixtures::application_by_id(
        &mut fixture.store,
        instances.get(1).expect("fixture element 1").app_id,
    )
    .expect("new application");
    assert_eq!(app.identity_key, facts.app.key());
    let intervals = fixture.intervals();
    let last = intervals.last().expect("new interval");
    assert_eq!(
        last.window_instance_id,
        instances.get(1).expect("fixture element 1").id
    );
    assert_eq!(
        last.app_id,
        Some(instances.get(1).expect("fixture element 1").app_id)
    );
    assert!(fixture.shell.window_count() <= domain::limits::WINDOW_INSTANCE_CAPACITY);
}

#[test]
fn destroying_discarded_window_commits_without_a_secondary_database_gap() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let now = fixture.discard_window_observation(2);
    fixture.persist(
        now,
        CaptureEvent::DestroyWindow {
            handle: WindowHandle::new(2),
        },
    );
    assert_eq!(
        fixtures::handle_two_count(&mut fixture.store).expect("window count"),
        0
    );
    assert_eq!(
        fixtures::database_error_gap_count(&mut fixture.store).expect("secondary gaps"),
        0
    );
}
#[test]
fn evicting_discarded_window_commits_without_a_secondary_database_gap() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let now = fixture.discard_window_observation(2);
    for handle in 3..=u64::try_from(limits::WINDOW_INSTANCE_CAPACITY + 3).expect("test handles") {
        fixture.persist(now, foreground(handle, "healthy observation"));
    }
    assert!(fixture.shell.window_count() <= limits::WINDOW_INSTANCE_CAPACITY);
    assert_eq!(
        fixtures::database_error_gap_count(&mut fixture.store).expect("secondary gaps"),
        0
    );
}
#[test]
fn refocusing_discarded_window_registers_it_before_persisting_the_interval() {
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    let now = fixture.discard_window_observation(2);
    fixture.persist(now, foreground(2, "fresh observation"));
    let instance = fixtures::handle_two_window(&mut fixture.store).expect("registered window");
    let rows = fixture.intervals();
    assert_eq!(
        rows.last().expect("new interval").window_instance_id,
        instance.id
    );
    assert_eq!(
        rows.last().expect("new interval").app_id,
        Some(instance.app_id)
    );
}

fn browser_foreground(handle: u64, exe_name: &str, title: &str) -> CaptureEvent {
    CaptureEvent::Foreground {
        source: ObservationSource::Review,
        foreground: Foreground::Window {
            facts: Box::new(WindowFacts {
                handle: WindowHandle::new(handle),
                process: ProcessId::new(42),
                process_created_utc: Some(at(0).utc),
                class: "Chrome_WidgetWin_1".into(),
                app: AppIdentity::Exe(format!("c:\\{exe_name}")),
                metadata_source: MetadataSource::Process,
                exe_name: Some(exe_name.into()),
                display_name: "Google Chrome".into(),
                title: Title::readable(title),
            }),
            privacy: PrivacyContext::default(),
        },
    }
}

fn insert_chrome_stream(store: &mut quartz_data::store::Store) -> BrowserStreamRef {
    let profile: quartz_schema::Uuid = "a286737e-3855-43cb-98ee-c366344372d0"
        .parse()
        .expect("profile uuid");
    let row_id = store
        .upsert_browser_stream(
            quartz_schema::browser::BrowserKind::Chrome,
            &profile,
            at(0).utc,
        )
        .expect("upsert chrome stream");
    BrowserStreamRef {
        id: BrowserStreamKey::new(row_id.get()),
        family: BrowserFamily::Chrome,
    }
}

#[test]
fn web_interval_open_checkpoint_close_round_trips_with_interned_domain_and_title() {
    let mut fixture = Fixture::new(at(0));
    let stream = insert_chrome_stream(&mut fixture.store);
    fixture.persist(
        at(0),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    fixture.persist(
        at(0),
        CaptureEvent::BrowserState {
            stream,
            snapshot: BrowserSnapshot {
                focus: BrowserFocus::Focused,
                window_id: Some(7),
                window_state: Some(BrowserWindowState::Normal),
                tab: Some(BrowserTab {
                    id: 91,
                    domain: Some("docs.rs".into()),
                    title: Title::readable("Rust Docs"),
                    audible: BrowserAudible::Audible,
                }),
            },
        },
    );
    fixture.persist(
        at(0),
        browser_foreground(1, "chrome.exe", "Rust Docs - Google Chrome"),
    );

    let intervals = fixture.intervals();
    let webs = fixture.web_intervals();
    assert_eq!(webs.len(), 1);
    assert_eq!(
        webs.first().expect("fixture element 0").stream_id,
        stream.id.get()
    );
    assert_eq!(
        webs.first().expect("fixture element 0").interval_id,
        intervals
            .first()
            .expect("fixture element 0")
            .id
            .expect("foreground id")
    );
    assert_eq!(webs.first().expect("fixture element 0").start_utc_ms, 0);
    assert_eq!(webs.first().expect("fixture element 0").end_utc_ms, None);
    assert_eq!(
        webs.first().expect("fixture element 0").confirmed_utc_ms,
        Some(0)
    );
    assert_eq!(webs.first().expect("fixture element 0").end_reason, None);
    assert_eq!(webs.first().expect("fixture element 0").tab_id, Some(91));
    assert_eq!(
        webs.first().expect("fixture element 0").browser_window_id,
        Some(7)
    );
    assert_eq!(webs.first().expect("fixture element 0").audible, 1);
    assert_eq!(webs.first().expect("fixture element 0").link_status, 1);
    assert_eq!(webs.first().expect("fixture element 0").web_level, 1);
    assert_eq!(
        webs.first().expect("fixture element 0").tab_title_status,
        quartz_data::store::TitleStatus::Ok
    );
    assert_eq!(
        webs.first().expect("fixture element 0").privacy_rule_id,
        None
    );
    assert_eq!(
        webs.first().expect("fixture element 0").privacy_label_key,
        None
    );
    assert_eq!(webs.first().expect("fixture element 0").privacy_label, None);
    let first_domain_id = webs
        .first()
        .expect("fixture element 0")
        .domain_id
        .expect("domain id");
    let first_title_id = webs
        .first()
        .expect("fixture element 0")
        .tab_title_id
        .expect("tab title id");
    assert_eq!(
        fixtures::domain_host(&mut fixture.store, first_domain_id).expect("domain host"),
        "docs.rs"
    );
    assert_eq!(
        fixtures::title_text(&mut fixture.store, first_title_id).expect("tab title"),
        "Rust Docs"
    );
    let web_version_after_open =
        fixtures::web_day_zero_version(&mut fixture.store).expect("web day version after open");
    assert!(web_version_after_open >= 1);

    fixture.persist(at(59_000), CaptureEvent::Wake);
    assert_eq!(
        fixture
            .intervals()
            .first()
            .expect("fixture element 0")
            .confirmed_utc_ms,
        Some(59_000)
    );
    assert_eq!(
        fixture
            .web_intervals()
            .first()
            .expect("fixture element 0")
            .confirmed_utc_ms,
        Some(59_000)
    );
    let web_version_after_checkpoint = fixtures::web_day_zero_version(&mut fixture.store)
        .expect("web day version after checkpoint");
    assert!(web_version_after_checkpoint > web_version_after_open);

    fixture.persist(
        at(60_000),
        CaptureEvent::BrowserState {
            stream,
            snapshot: BrowserSnapshot {
                focus: BrowserFocus::Focused,
                window_id: Some(7),
                window_state: Some(BrowserWindowState::Normal),
                tab: Some(BrowserTab {
                    id: 91,
                    domain: Some("docs.rs".into()),
                    title: Title::readable("Rust Docs"),
                    audible: BrowserAudible::Silent,
                }),
            },
        },
    );
    fixture.persist(at(70_000), CaptureEvent::BrowserStreamClosed { stream });

    let webs = fixture.web_intervals();
    assert_eq!(webs.len(), 2);
    assert_eq!(
        webs.first().expect("fixture element 0").end_utc_ms,
        Some(60_000)
    );
    assert_eq!(
        webs.first().expect("fixture element 0").confirmed_utc_ms,
        None
    );
    assert_eq!(webs.first().expect("fixture element 0").end_reason, Some(1));
    assert_eq!(webs.get(1).expect("fixture element 1").start_utc_ms, 60_000);
    assert_eq!(
        webs.get(1).expect("fixture element 1").end_utc_ms,
        Some(70_000)
    );
    assert_eq!(
        webs.get(1).expect("fixture element 1").confirmed_utc_ms,
        None
    );
    assert_eq!(webs.get(1).expect("fixture element 1").end_reason, Some(3));
    assert_eq!(webs.get(1).expect("fixture element 1").audible, 0);
    assert_eq!(
        webs.get(1).expect("fixture element 1").domain_id,
        Some(first_domain_id)
    );
    assert_eq!(
        webs.get(1).expect("fixture element 1").tab_title_id,
        Some(first_title_id)
    );
    assert_eq!(
        fixtures::domain_count(&mut fixture.store).expect("domain dictionary count"),
        1
    );
    let web_version_after_close =
        fixtures::web_day_zero_version(&mut fixture.store).expect("web day version after close");
    assert!(web_version_after_close > web_version_after_checkpoint);
}

#[test]
fn web_interval_domain_only_retains_domain_without_persisting_tab_title() {
    let mut fixture = Fixture::new(at(0));
    let stream = insert_chrome_stream(&mut fixture.store);
    fixture.persist(
        at(0),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    fixture.persist(
        at(0),
        CaptureEvent::SetTimedState(TimedState {
            policy: TimedPolicy::Privacy(PrivacyMode::NoTitles),
            started: at(0).utc,
            until: at(600_000).utc,
        }),
    );
    fixture.persist(
        at(0),
        CaptureEvent::BrowserState {
            stream,
            snapshot: BrowserSnapshot {
                focus: BrowserFocus::Focused,
                window_id: Some(2),
                window_state: Some(BrowserWindowState::Normal),
                tab: Some(BrowserTab {
                    id: 55,
                    domain: Some("bank.example".into()),
                    title: Title::readable("Secret Account Balance"),
                    audible: BrowserAudible::Silent,
                }),
            },
        },
    );
    fixture.persist(
        at(0),
        browser_foreground(1, "chrome.exe", "Secret Account Balance - Google Chrome"),
    );

    let webs = fixture.web_intervals();
    assert_eq!(webs.len(), 1);
    assert_eq!(webs.first().expect("fixture element 0").web_level, 2);
    assert_eq!(webs.first().expect("fixture element 0").tab_title_id, None);
    assert_eq!(
        webs.first().expect("fixture element 0").tab_title_status,
        quartz_data::store::TitleStatus::Redacted
    );
    assert_eq!(
        webs.first()
            .expect("fixture element 0")
            .privacy_rule_id
            .as_deref(),
        Some("session.no_titles@1")
    );
    assert_eq!(
        webs.first()
            .expect("fixture element 0")
            .privacy_label_key
            .as_deref(),
        Some("privacy.label.title_hidden")
    );
    assert_eq!(webs.first().expect("fixture element 0").privacy_label, None);
    assert_eq!(
        fixtures::domain_host(
            &mut fixture.store,
            webs.first()
                .expect("fixture element 0")
                .domain_id
                .expect("domain id")
        )
        .expect("domain host"),
        "bank.example"
    );
    assert_eq!(
        fixtures::titles_count(&mut fixture.store).expect("no redacted title interned"),
        0
    );
}

#[test]
fn crash_recovery_settles_open_web_interval_at_confirmation_and_bumps_web_day_versions() {
    let mut fixture = Fixture::new(at(0));
    let stream = insert_chrome_stream(&mut fixture.store);
    fixture.persist(
        at(0),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    fixture.persist(
        at(0),
        CaptureEvent::BrowserState {
            stream,
            snapshot: BrowserSnapshot {
                focus: BrowserFocus::Focused,
                window_id: Some(3),
                window_state: Some(BrowserWindowState::Normal),
                tab: Some(BrowserTab {
                    id: 12,
                    domain: Some("example.com".into()),
                    title: Title::readable("Example"),
                    audible: BrowserAudible::Silent,
                }),
            },
        },
    );
    fixture.persist(
        at(0),
        browser_foreground(1, "chrome.exe", "Example - Google Chrome"),
    );
    fixture.persist(at(59_000), CaptureEvent::Wake);
    assert_eq!(
        fixture
            .web_intervals()
            .first()
            .expect("fixture element 0")
            .confirmed_utc_ms,
        Some(59_000)
    );

    fixture.store.take_committed_versions();
    let opened = Persistence::open(&mut fixture.store, metadata()).expect("recover web row");
    assert_eq!(opened.startup.next_run, RunId::new(2));
    let effects = fixture.store.take_committed_versions();
    assert!(
        effects.facts.iter().any(|fact| fact.key.source.0
            == quartz_data::store::DataSource::Web.code()
            && fact.key.day.0 == 0),
        "crash recovery must bump web day versions"
    );

    let webs = fixture.web_intervals();
    assert_eq!(webs.len(), 1);
    assert_eq!(
        webs.first().expect("fixture element 0").end_utc_ms,
        Some(59_000)
    );
    assert_eq!(
        webs.first().expect("fixture element 0").confirmed_utc_ms,
        None
    );
    assert_eq!(webs.first().expect("fixture element 0").end_reason, Some(6));
}

#[test]
fn settle_persisted_rows_on_gap_closes_open_web_interval_with_gap_reason() {
    let mut fixture = Fixture::new(at(0));
    let stream = insert_chrome_stream(&mut fixture.store);
    fixture.persist(
        at(0),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    fixture.persist(
        at(0),
        CaptureEvent::BrowserState {
            stream,
            snapshot: BrowserSnapshot {
                focus: BrowserFocus::Focused,
                window_id: Some(4),
                window_state: Some(BrowserWindowState::Normal),
                tab: Some(BrowserTab {
                    id: 21,
                    domain: Some("example.org".into()),
                    title: Title::readable("Org Page"),
                    audible: BrowserAudible::Silent,
                }),
            },
        },
    );
    fixture.persist(
        at(0),
        browser_foreground(1, "chrome.exe", "Org Page - Google Chrome"),
    );
    fixture.persist(at(59_000), CaptureEvent::Wake);

    let mut parts = fixture.step(at(60_000), foreground(2, "discarded switch"));
    let batch = parts.batch.as_mut().expect("switch batch");
    batch.writes = vec![
        CaptureWrite::ClearDeadline {
            owner: SchedulerKind::Midnight,
        };
        limits::WRITE_QUEUE_CAPACITY + 1
    ];
    let outcome = fixture.shell.accept(parts, at(60_000));
    assert!(outcome.feedback.iter().any(|event| matches!(
        event,
        CaptureEvent::PersistenceGap {
            reason: GapReason::WriteQueueOverload,
            ..
        }
    )));
    fixture.store.take_committed_versions();
    let result = fixture
        .shell
        .flush(&mut fixture.store, at(60_000), CheckpointCollection::Skip);
    assert!(result.failure().is_none(), "{:?}", result.failure());
    let effects = fixture.store.take_committed_versions();
    assert!(
        effects.facts.iter().any(|fact| fact.key.source.0
            == quartz_data::store::DataSource::Web.code()
            && fact.key.day.0 == 0),
        "gap settlement must bump web day versions"
    );

    let webs = fixture.web_intervals();
    assert_eq!(webs.len(), 1);
    assert_eq!(
        webs.first().expect("fixture element 0").end_utc_ms,
        Some(59_000)
    );
    assert_eq!(
        webs.first().expect("fixture element 0").confirmed_utc_ms,
        None
    );
    assert_eq!(webs.first().expect("fixture element 0").end_reason, Some(4));
    assert_eq!(
        fixture
            .intervals()
            .first()
            .expect("fixture element 0")
            .end_reason,
        Some(quartz_data::store::IntervalEndReason::CaptureGap)
    );
}
