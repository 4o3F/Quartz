use super::*;
use crate::rules::registry::{DecisionParts, RegistryCommand, RegistryState, RuleRegistry};
use std::time::Duration;
use std::{collections::BTreeSet, sync::Arc};

impl Timestamp {
    fn advance(self, duration: Duration) -> Self {
        self.checked_advance(duration).expect("test timestamp")
    }
}

fn utc(ms: i64) -> UtcInstant {
    UtcInstant::try_from(ms).expect("test UTC")
}
fn mono(ms: u64) -> MonoInstant {
    MonoInstant::from_millis(ms)
}
fn at(ms: u64) -> Timestamp {
    Timestamp {
        utc: utc(i64::try_from(ms).expect("test time")),
        mono: mono(ms),
    }
}
fn window(handle: u64, title: &str) -> Foreground {
    Foreground::Window {
        facts: Box::new(WindowFacts {
            handle: WindowHandle::new(handle),
            process: ProcessId::new(7),
            process_created_utc: Some(utc(0)),
            class: "TestWindow".into(),
            app: AppIdentity::Exe("c:\\app.exe".into()),
            metadata_source: MetadataSource::Process,
            exe_name: Some("app.exe".into()),
            display_name: "App".into(),
            title: Title::readable(title),
        }),
        privacy: PrivacyContext::default(),
    }
}
fn reading(source: ObservationSource, foreground: Foreground) -> CaptureEvent {
    CaptureEvent::Foreground { source, foreground }
}

struct Fixture {
    core: CaptureCore,
    rules: RuleRegistry,
    writes: Vec<CaptureWrite>,
    now: Timestamp,
}
impl Fixture {
    fn new(start: Timestamp) -> Self {
        let StartedCapture { core, step } =
            CaptureCore::start(RunId::new(1), start).expect("valid capture startup");
        Self {
            core,
            rules: RuleRegistry::from_state(RegistryState::default()).expect("empty registry"),
            writes: step.writes,
            now: start,
        }
    }
    fn active() -> Self {
        let mut fixture = Self::new(at(0));
        let _ = fixture.send(
            at(0),
            CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
        );
        let _ = fixture.review(at(0), window(1, "initial"));
        fixture
    }
    fn send(&mut self, now: Timestamp, event: CaptureEvent) -> CaptureStep {
        self.now = now;
        let step = self
            .core
            .step(CaptureInput {
                at: now,
                rules: self.rules.snapshots().load(),
                event,
            })
            .expect("valid capture event");
        self.writes.extend(step.writes.clone());
        step
    }
    fn review(&mut self, now: Timestamp, foreground: Foreground) -> CaptureStep {
        self.send(now, reading(ObservationSource::Review, foreground))
    }
    fn hook(&mut self, now: Timestamp, foreground: Foreground) -> CaptureStep {
        self.send(now, reading(ObservationSource::Hook, foreground))
    }
    fn policy(&mut self, text: &str, version: u32) {
        let decision = self.rules.decide(RegistryCommand::Apply {
            key: "user.capture".parse().expect("key"),
            file: "capture-test.toml".into(),
            text: text.into(),
            base_version: version,
        });
        let DecisionParts { reply, outcome, .. } = decision.into_parts();
        reply.expect("valid rule input");
        self.rules
            .committed(outcome.expect("commit token"))
            .expect("sequential rule commit");
    }
    fn finish(mut self, now: Timestamp) -> Vec<CaptureWrite> {
        let _ = self.send(now, CaptureEvent::Shutdown);
        assert_conservation(&self.writes);
        self.writes
    }
}

fn rule(preset: &str, condition: &str) -> String {
    format!(
        "format='quartz-rules/1'\n[set]\nkey='user.capture'\nkind='privacy'\nname='Capture tests'\n[[rule]]\nid='hide'\nlabel='Sensitive'\npreset='{preset}'\nwhen=[{condition}]\n"
    )
}
fn interval_opens(step: &CaptureStep) -> Vec<&OpenInterval> {
    step.writes
        .iter()
        .filter_map(|write| match write {
            CaptureWrite::OpenInterval(row) => Some(row),
            _ => None,
        })
        .collect()
}
fn fields(step: &CaptureStep) -> &CapturedFields {
    step.writes
        .iter()
        .rev()
        .find_map(|write| match write {
            CaptureWrite::OpenInterval(OpenInterval {
                fact: IntervalFact::Window { fields, .. },
                ..
            }) => Some(fields),
            _ => None,
        })
        .expect("new window interval")
}

use super::test_support::assert_conservation;

#[test]
fn rapid_switch_identical_title_windows_and_tab_changes_keep_every_boundary() {
    let mut fixture = Fixture::active();
    for (time, handle, title) in [(50, 2, "initial"), (100, 1, "initial"), (150, 1, "tab 2")] {
        let step = fixture.hook(at(time), window(handle, title));
        let close = step
            .writes
            .iter()
            .position(|write| matches!(write, CaptureWrite::CloseInterval { .. }))
            .expect("close");
        assert!(
            matches!(step.writes[close + 1], CaptureWrite::OpenInterval(_)),
            "close/open pair must be adjacent"
        );
        assert_eq!(interval_opens(&step).len(), 1);
    }
    let dedup = fixture.hook(at(160), window(1, "tab 2"));
    assert!(interval_opens(&dedup).is_empty());
    fixture.finish(at(200));
}

#[test]
fn process_hooks_rebind_only_when_process_changes_and_keep_window_evidence() {
    let mut fixture = Fixture::active();
    let same_process = fixture.hook(at(10), window(2, "other window"));
    assert!(
        !same_process
            .effects
            .iter()
            .any(|effect| matches!(effect, CaptureEffect::RebindHooks { .. }))
    );
    let mut other = window(3, "other process");
    if let Foreground::Window { facts, .. } = &mut other {
        facts.process = ProcessId::new(9);
    }
    let changed = fixture.hook(at(20), other);
    assert!(changed.effects.contains(&CaptureEffect::RebindHooks {
        target: HookTarget::Process {
            window: WindowHandle::new(3),
            process: ProcessId::new(9)
        },
    }));
    let unbound = fixture.hook(at(30), Foreground::None(NoForegroundReason::Empty));
    assert!(unbound.effects.contains(&CaptureEffect::RebindHooks {
        target: HookTarget::Unbind
    }));
    let repeated = fixture.review(at(40), Foreground::None(NoForegroundReason::Empty));
    assert!(
        !repeated
            .effects
            .iter()
            .any(|effect| matches!(effect, CaptureEffect::RebindHooks { .. }))
    );
    fixture.finish(at(50));
}

#[test]
fn title_frequency_and_storm_change_batch_hint_without_discarding_rows() {
    let mut fixture = Fixture::active();
    for index in 1..=12 {
        let step = fixture.hook(at(index * 1_000), window(1, &format!("second {index}")));
        assert_eq!(step.title_storm, TitleActivity::Ordinary);
        assert_eq!(interval_opens(&step).len(), 1);
    }
    let mut storms = 0;
    for index in 1..=60 {
        let step = fixture.hook(
            at(12_000 + index * 100),
            window(1, &format!("storm {index}")),
        );
        assert_eq!(interval_opens(&step).len(), 1);
        storms += usize::from(step.title_storm == TitleActivity::Storm);
    }
    assert!(storms > 0);
    fixture.finish(at(19_000));
}

#[test]
fn secure_desktop_and_unreadable_titles_remain_explicit_facts() {
    let mut fixture = Fixture::active();
    let step = fixture.review(at(10), Foreground::None(NoForegroundReason::UnknownDesktop));
    assert_eq!(
        interval_opens(&step)[0].fact,
        IntervalFact::NoForeground(NoForegroundReason::UnknownDesktop)
    );
    let mut foreground = window(1, "ignored");
    if let Foreground::Window { facts, .. } = &mut foreground {
        facts.title = Title::unreadable();
        facts.app = AppIdentity::Aumid("Package!App".into());
    }
    let step = fixture.review(at(20), foreground);
    assert_eq!(fields(&step).title_status, TitleStatus::Unreadable);
    assert!(fields(&step).title.is_none());
    fixture.finish(at(30));
}

#[test]
fn stop_reason_union_requires_fresh_read_and_preserves_overlaps() {
    for reasons in [
        [StopReason::Paused, StopReason::Locked],
        [StopReason::Suspended, StopReason::Disconnected],
        [StopReason::Locked, StopReason::Disconnected],
    ] {
        for ending in [reasons, [reasons[1], reasons[0]]] {
            let mut fixture = Fixture::active();
            let _ = fixture.send(at(10), CaptureEvent::Stop(StopChange::Begin(reasons[0])));
            let _ = fixture.send(at(20), CaptureEvent::Stop(StopChange::Begin(reasons[1])));
            let _ = fixture.send(at(30), CaptureEvent::Stop(StopChange::End(ending[0])));
            assert!(matches!(
                fixture.core.state(),
                CaptureState::Stopped { reasons: remaining, .. }
                    if remaining == BTreeSet::from([ending[1]])
            ));
            let ignored = fixture.review(at(35), window(2, "while stopped"));
            assert!(interval_opens(&ignored).is_empty());
            let ended = fixture.send(at(40), CaptureEvent::Stop(StopChange::End(ending[1])));
            assert!(interval_opens(&ended).is_empty());
            assert!(ended.effects.contains(&CaptureEffect::ReviewForeground));
            let read = fixture.hook(at(45), window(2, "fresh callback read"));
            assert!(matches!(
                interval_opens(&read).last().expect("fresh fact").fact,
                IntervalFact::Window { .. }
            ));
            let reviewed = fixture.review(at(50), window(2, "reviewed"));
            assert_eq!(
                interval_opens(&reviewed).last().expect("fresh fact").start,
                at(50)
            );
            fixture.finish(at(60));
        }
    }
}

#[test]
fn startup_waits_for_session_query_and_registration_retry() {
    for reason in [StopReason::Locked, StopReason::Disconnected] {
        let mut fixture = Fixture::new(at(0));
        let _ = fixture.send(at(1), CaptureEvent::Session(SessionStatus::Unavailable));
        let early = fixture.review(at(2), window(1, "early"));
        assert!(interval_opens(&early).is_empty());
        assert!(matches!(
            fixture.core.state(),
            CaptureState::Stopped {
                session: SessionReadiness::AwaitingSession,
                ..
            }
        ));
        let ready = fixture.send(
            at(3),
            CaptureEvent::Session(SessionStatus::Ready(BTreeSet::from([reason]))),
        );
        assert!(
            ready.writes.iter().any(|write| matches!(
                write,
                CaptureWrite::OpenAvailability(row)
                    if row.reason == AvailabilityReason::Stopped(reason) && row.start == at(0)
            )),
            "initial stop covers the run from its start"
        );
        assert!(ready.effects.contains(&CaptureEffect::ReviewForeground));
        let locked = fixture.review(at(4), window(1, "locked"));
        assert!(interval_opens(&locked).is_empty());
        let resumed = fixture.send(at(10), CaptureEvent::Stop(StopChange::End(reason)));
        assert!(interval_opens(&resumed).is_empty());
        let read = fixture.hook(at(10), window(1, "fresh callback read"));
        assert_eq!(interval_opens(&read).len(), 1);
        let reviewed = fixture.review(at(11), window(1, "ready"));
        assert_eq!(
            interval_opens(&reviewed).last().expect("fresh fact").start,
            at(11)
        );
        fixture.finish(at(20));
    }
}

#[test]
fn sleep_resume_preserves_disconnect_across_wall_clock_boundary_until_fresh_read() {
    let mut fixture = Fixture::active();
    let _ = fixture.send(
        at(10),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Suspended)),
    );
    let _ = fixture.send(
        at(20),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Disconnected)),
    );
    let resume = Timestamp {
        utc: utc(10_000),
        mono: mono(30),
    };
    let resumed = fixture.send(
        resume,
        CaptureEvent::Stop(StopChange::End(StopReason::Suspended)),
    );
    assert!(matches!(fixture.core.state(),
        CaptureState::Stopped { reasons, .. } if reasons == BTreeSet::from([StopReason::Disconnected])
    ));
    assert!(interval_opens(&resumed).is_empty());
    assert!(resumed.writes.iter().any(|write| matches!(write,
        CaptureWrite::OpenAvailability(row)
            if row.reason == AvailabilityReason::Stopped(StopReason::Disconnected)
                && row.segment.get() == 2 && row.start == resume
    )));
    let before_review = resume.advance(Duration::from_millis(10));
    let blocked = fixture.review(before_review, window(2, "still disconnected"));
    assert!(interval_opens(&blocked).is_empty());
    let _ = fixture.send(
        before_review,
        CaptureEvent::Stop(StopChange::End(StopReason::Disconnected)),
    );
    let read = fixture.hook(before_review, window(2, "fresh callback read"));
    assert!(matches!(
        interval_opens(&read).last().expect("fresh fact").fact,
        IntervalFact::Window { .. }
    ));
    let reviewed_at = resume.advance(Duration::from_millis(20));
    let reviewed = fixture.review(reviewed_at, window(2, "reconnected"));
    assert_eq!(
        interval_opens(&reviewed).last().expect("fresh fact").start,
        reviewed_at
    );
    fixture.finish(resume.advance(Duration::from_millis(30)));
}

#[test]
fn native_destroy_retires_the_live_instance_and_reused_handle_gets_new_generation() {
    let mut fixture = Fixture::active();
    let unrelated = fixture.send(
        at(20),
        CaptureEvent::DestroyWindow {
            handle: WindowHandle::new(99),
        },
    );
    assert!(!unrelated.effects.contains(&CaptureEffect::ReviewForeground));
    let destroyed = fixture.send(
        at(30),
        CaptureEvent::DestroyWindow {
            handle: WindowHandle::new(1),
        },
    );
    assert!(destroyed.effects.contains(&CaptureEffect::ReviewForeground));
    assert!(
        destroyed
            .writes
            .iter()
            .any(|write| matches!(write, CaptureWrite::RetireWindow { .. }))
    );
    let reviewed = fixture.review(at(40), window(1, "reused"));
    assert!(reviewed.writes.iter().any(|write| matches!(write, CaptureWrite::ObserveWindow { instance, .. } if instance.generation.get() == 1)));
}

#[test]
fn untriggered_change_preserves_read_window_evidence_without_changing_facts() {
    let mut fixture = Fixture::active();
    let previous_window = Some(WindowHandle::new(1));
    let reviewed_window = Some(WindowHandle::new(2));
    let step = fixture.send(
        at(10),
        CaptureEvent::UntriggeredChange {
            previous_window,
            reviewed_window,
        },
    );
    assert!(step.effects.contains(&CaptureEffect::UntriggeredChange {
        previous_window,
        reviewed_window
    }));
    assert!(interval_opens(&step).is_empty());
    fixture.finish(at(20));
}

#[test]
fn frame_aumid_metadata_enrichment_keeps_window_instance_generation() {
    let mut instances = WindowInstances::default();
    let Foreground::Window { mut facts, .. } = window(1, "private window title") else {
        panic!("frame fixture")
    };
    facts.class = "ApplicationFrameWindow".into();
    facts.app = AppIdentity::Aumid("SettingsPackage!Settings".into());
    facts.metadata_source = MetadataSource::Frame;
    facts.exe_name = None;
    facts.display_name = "SettingsPackage!Settings".into();
    let frame = instances.observe(&facts, at(0));
    facts.metadata_source = MetadataSource::Process;
    facts.exe_name = Some("systemsettings.exe".into());
    facts.display_name = "Settings".into();
    let content = instances.observe(&facts, at(10));
    assert_eq!(content.id, frame.id);
    assert_eq!(content.generation, frame.generation);
    assert_eq!(content.app, frame.app);
    assert_eq!(content.exe_name, facts.exe_name);
    assert_eq!(content.display_name, facts.display_name);
    assert_eq!(content.process, frame.process);
    assert_eq!(content.process_created_utc, frame.process_created_utc);
}

#[test]
fn frame_metadata_preserves_known_process_details_and_allows_process_upgrades() {
    let mut instances = WindowInstances::default();
    let Foreground::Window { mut facts, .. } = window(1, "private title") else {
        panic!("frame fixture")
    };
    facts.app = AppIdentity::Aumid("SettingsPackage!Settings".into());
    facts.exe_name = Some("systemsettings.exe".into());
    facts.display_name = "设置".into();
    let process = instances.observe(&facts, at(0));
    facts.metadata_source = MetadataSource::Frame;
    facts.exe_name = None;
    facts.display_name = "SettingsPackage!Settings".into();
    let frame = instances.observe(&facts, at(10));
    assert_eq!(frame.id, process.id);
    assert_eq!(frame.generation, process.generation);
    assert_eq!(frame.exe_name, process.exe_name);
    assert_eq!(frame.display_name, process.display_name);
    assert_eq!(frame.metadata_source, MetadataSource::Frame);
    facts.metadata_source = MetadataSource::Process;
    facts.exe_name = Some("updated-settings.exe".into());
    facts.display_name = "Settings".into();
    let upgraded = instances.observe(&facts, at(20));
    assert_eq!(upgraded.id, process.id);
    assert_eq!(upgraded.exe_name, facts.exe_name);
    assert_eq!(upgraded.display_name, facts.display_name);
    assert_eq!(upgraded.metadata_source, MetadataSource::Process);
}

#[test]
fn resolved_content_identity_allocates_new_window_generation() {
    let mut instances = WindowInstances::default();
    let Foreground::Window { mut facts, .. } = window(1, "Settings") else {
        panic!("window fixture")
    };
    facts.class = "ApplicationFrameWindow".into();
    facts.app = AppIdentity::Unresolved(facts.class.clone());
    facts.metadata_source = MetadataSource::Unavailable;
    facts.exe_name = None;
    facts.display_name = facts.class.clone();
    let unresolved = instances.observe(&facts, at(0));
    assert_eq!(instances.observe(&facts, at(1)).id, unresolved.id);

    facts.app = AppIdentity::Aumid("SettingsPackage!Settings".into());
    facts.metadata_source = MetadataSource::Process;
    facts.exe_name = Some("systemsettings.exe".into());
    facts.display_name = "Settings".into();
    let resolved = instances.observe(&facts, at(2));
    assert_ne!(resolved.id, unresolved.id);
    assert_eq!(
        resolved.generation,
        unresolved.generation.next().expect("next generation")
    );
    assert_eq!(resolved.app, facts.app);
    assert_eq!(resolved.exe_name, facts.exe_name);
    assert_eq!(resolved.display_name, facts.display_name);
    assert_eq!(resolved.process, unresolved.process);
    assert_eq!(resolved.process_created_utc, unresolved.process_created_utc);
    assert_eq!(resolved.handle, unresolved.handle);

    facts.display_name = "Localized Settings".into();
    let reviewed = instances.observe(&facts, at(3));
    assert_eq!(reviewed.id, resolved.id);
    assert_eq!(reviewed.generation, resolved.generation);
    assert_eq!(reviewed.display_name, facts.display_name);
}

#[test]
fn window_retirement_class_change_and_process_reuse_allocate_new_generations() {
    let mut instances = WindowInstances::default();
    let Foreground::Window { mut facts, .. } = window(1, "same") else {
        panic!("window fixture")
    };
    let first = instances.observe(&facts, at(0));
    assert_eq!(instances.observe(&facts, at(1)).id, first.id);
    instances.retire(first.id);
    let second = instances.observe(&facts, at(2));
    assert_eq!(second.generation.get(), 1);
    assert_ne!(second.id, first.id);
    instances.retire(first.id);
    assert_eq!(instances.observe(&facts, at(3)).id, second.id);
    facts.class = "OtherClass".into();
    let third = instances.observe(&facts, at(4));
    assert_eq!(third.generation.get(), 2);
    facts.process_created_utc = None;
    let fourth = instances.observe(&facts, at(5));
    assert_eq!(fourth.generation.get(), 3);
    facts.handle = WindowHandle::new(2);
    assert_eq!(instances.observe(&facts, at(6)).generation.get(), 0);
}

#[test]
fn time_change_ignores_zero_and_small_offsets_without_splitting_open_rows() {
    for offset_ms in [0, -5, 5] {
        for stop in [None, Some(StopReason::Locked)] {
            let mut fixture = Fixture::active();
            if let Some(reason) = stop {
                let _ = fixture.send(at(100), CaptureEvent::Stop(StopChange::Begin(reason)));
            }
            let state = fixture.core.state();
            let now = Timestamp {
                utc: utc(10_000 + offset_ms),
                mono: mono(10_000),
            };
            assert!(!now.drifted_from(at(0)));
            let step = fixture.send(now, CaptureEvent::ClockChanged(ClockChange::TimeChange));
            assert!(step.writes.is_empty());
            assert_eq!(fixture.core.state(), state);
            assert!(!step.effects.contains(&CaptureEffect::ReviewForeground));
            fixture.finish(now.advance(Duration::from_millis(100)));
        }
    }
}

#[test]
fn time_change_at_exact_drift_tolerance_does_not_create_a_boundary() {
    let tolerance_ms =
        i64::try_from(limits::CLOCK_DRIFT.as_millis()).expect("test tolerance fits i64");
    for offset_ms in [-tolerance_ms, tolerance_ms] {
        let mut fixture = Fixture::active();
        let now = Timestamp {
            utc: utc(10_000 + offset_ms),
            mono: mono(10_000),
        };
        assert!(!now.drifted_from(at(0)), "tolerance is strict");
        let step = fixture.send(now, CaptureEvent::ClockChanged(ClockChange::TimeChange));
        assert!(step.writes.is_empty());
        assert!(!step.effects.contains(&CaptureEffect::ReviewForeground));
        fixture.finish(now.advance(Duration::from_millis(100)));
    }
}

#[test]
fn time_change_beyond_tolerance_keeps_time_change_and_clock_jump_semantics() {
    let tolerance_ms =
        i64::try_from(limits::CLOCK_DRIFT.as_millis()).expect("test tolerance fits i64");
    for offset_ms in [
        -(tolerance_ms + 1),
        -tolerance_ms * 2,
        tolerance_ms + 1,
        tolerance_ms * 2,
    ] {
        for stop in [None, Some(StopReason::Locked)] {
            let mut fixture = Fixture::active();
            if let Some(reason) = stop {
                let _ = fixture.send(at(100), CaptureEvent::Stop(StopChange::Begin(reason)));
            }
            let now = Timestamp {
                utc: utc(10_000 + offset_ms),
                mono: mono(10_000),
            };
            assert!(now.drifted_from(at(0)));
            let step = fixture.send(now, CaptureEvent::ClockChanged(ClockChange::TimeChange));
            assert!(step.writes.iter().any(|write| matches!(write,
                CaptureWrite::CloseClockSegment { segment, at: end, reason: ClockEndReason::TimeChange }
                    if segment.get() == 1 && *end == at(10_000)
            )));
            assert!(step.writes.iter().any(|write| matches!(write,
                CaptureWrite::OpenClockSegment { segment, at: start } if segment.get() == 2 && *start == now
            )));
            match stop {
                None => {
                    assert!(step.writes.iter().any(|write| matches!(write,
                        CaptureWrite::CloseInterval { at: end, reason: IntervalEndReason::ClockJump, .. } if *end == at(10_000)
                    )));
                    let _ = fixture.review(now, window(1, "initial"));
                }
                Some(reason) => {
                    assert!(step.writes.iter().any(|write| matches!(write,
                        CaptureWrite::CloseAvailability { at: end, reason: AvailabilityEndReason::ClockJump, .. } if *end == at(10_000)
                    )));
                    assert!(step.writes.iter().any(|write| matches!(write,
                        CaptureWrite::OpenAvailability(row) if row.reason == AvailabilityReason::Stopped(reason) && row.segment.get() == 2 && row.start == now
                    )));
                }
            }
            assert!(step.effects.contains(&CaptureEffect::ReviewForeground));
            fixture.finish(now.advance(Duration::from_millis(100)));
        }
    }
}

#[test]
fn time_change_compares_against_segment_anchor_across_ignored_notices() {
    let mut fixture = Fixture::active();
    let tolerance_ms =
        i64::try_from(limits::CLOCK_DRIFT.as_millis()).expect("test tolerance fits i64");
    let first = Timestamp {
        utc: utc(10_000 + tolerance_ms),
        mono: mono(10_000),
    };
    let ignored = fixture.send(first, CaptureEvent::ClockChanged(ClockChange::TimeChange));
    assert!(ignored.writes.is_empty());
    let next = Timestamp {
        utc: utc(20_000 + tolerance_ms + 1),
        mono: mono(20_000),
    };
    let changed = fixture.send(next, CaptureEvent::ClockChanged(ClockChange::TimeChange));
    assert!(changed.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseClockSegment {
            reason: ClockEndReason::TimeChange,
            ..
        }
    )));
    let _ = fixture.review(next, window(1, "initial"));
    fixture.finish(next.advance(Duration::from_millis(100)));
}

#[test]
fn ignored_time_change_preserves_pending_policy_work_in_the_same_step() {
    let mut fixture = Fixture::active();
    fixture.policy(
        &rule(
            "title_hidden",
            "{field='app.exe_name',op='equals',value='app.exe'}",
        ),
        0,
    );
    let step = fixture.send(
        at(1_000),
        CaptureEvent::ClockChanged(ClockChange::TimeChange),
    );
    assert!(step.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseInterval {
            reason: IntervalEndReason::PolicyChanged,
            ..
        }
    )));
    assert!(!step.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::OpenClockSegment { .. } | CaptureWrite::CloseClockSegment { .. }
    )));
    fixture.finish(at(1_100));
}

#[test]
fn clock_rollback_projects_old_end_and_reopens_stop_masks() {
    let mut fixture = Fixture::active();
    let _ = fixture.send(
        at(100),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    let jump = Timestamp {
        utc: utc(-5_000),
        mono: mono(200),
    };
    let step = fixture.send(jump, CaptureEvent::ClockChanged(ClockChange::TimeChange));
    assert!(step.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseClockSegment {
            at: point,
            ..
        } if *point == at(200)
    )));
    assert!(step.writes.iter().any(|write| matches!(write, CaptureWrite::OpenAvailability(OpenAvailability { segment, start, .. }) if segment.get() == 2 && *start == jump)));
    let _ = fixture.send(
        Timestamp {
            utc: utc(-4_900),
            mono: mono(300),
        },
        CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
    );
    let _ = fixture.review(
        Timestamp {
            utc: utc(-4_800),
            mono: mono(400),
        },
        window(2, "after rollback"),
    );
    fixture.finish(Timestamp {
        utc: utc(-4_700),
        mono: mono(500),
    });
}

#[test]
fn reviews_detect_strictly_greater_than_two_second_drift() {
    let mut fixture = Fixture::active();
    let tolerated = fixture.review(
        Timestamp {
            utc: utc(2_100),
            mono: mono(100),
        },
        window(1, "initial"),
    );
    assert!(
        !tolerated
            .writes
            .iter()
            .any(|write| matches!(write, CaptureWrite::CloseClockSegment { .. }))
    );
    let drift = fixture.review(
        Timestamp {
            utc: utc(2_201),
            mono: mono(200),
        },
        window(1, "initial"),
    );
    assert!(drift.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseClockSegment {
            reason: ClockEndReason::Drift,
            ..
        }
    )));
    fixture.finish(Timestamp {
        utc: utc(2_301),
        mono: mono(300),
    });
}

#[test]
fn maintenance_detects_clock_drift_without_foreground_observation() {
    let mut fixture = Fixture::active();
    let mut now = at(0).advance(limits::CHECKPOINT_PERIOD);
    now.utc = now
        .utc
        .checked_add(Duration::from_secs(3))
        .expect("test drift");
    let step = fixture.send(now, CaptureEvent::Wake);
    assert!(step.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseClockSegment {
            reason: ClockEndReason::Drift,
            ..
        }
    )));
    assert!(step.effects.contains(&CaptureEffect::ReviewForeground));
    assert!(
        step.effects
            .contains(&CaptureEffect::FallbackReviewForeground)
    );
    assert!(
        !step
            .effects
            .iter()
            .any(|effect| matches!(effect, CaptureEffect::UntriggeredChange { .. }))
    );
    fixture.finish(now.advance(Duration::from_millis(1)));
}

#[test]
fn midnight_splits_foreground_session_and_long_stop_rows() {
    let start = Timestamp {
        utc: utc(86_400_000 - 100),
        mono: mono(0),
    };
    let mut fixture = Fixture::new(start);
    let _ = fixture.send(
        start,
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    let _ = fixture.review(start, window(1, "midnight"));
    let step = fixture.send(
        start.advance(Duration::from_millis(200)),
        CaptureEvent::Wake,
    );
    let new = interval_opens(&step)[0];
    assert_eq!(new.start.utc, utc(86_400_000));
    let previous = fixture
        .writes
        .iter()
        .filter_map(|write| match write {
            CaptureWrite::OpenInterval(row) if matches!(row.fact, IntervalFact::Window { .. }) => {
                Some(row.session)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(previous[0], previous[1]);
    let _ = fixture.send(
        start.advance(Duration::from_millis(300)),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    let _ = fixture.send(
        start.advance(Duration::from_millis(3 * 86_400_000_u64)),
        CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
    );
    let _ = fixture.review(
        start.advance(Duration::from_millis(3 * 86_400_000_u64 + 1)),
        window(1, "back"),
    );
    fixture.finish(start.advance(Duration::from_millis(3 * 86_400_000_u64 + 100)));
    let pieces = TimeRange {
        start: Timestamp {
            utc: utc(-100),
            mono: mono(0),
        },
        end: Timestamp {
            utc: utc(86_400_000 + 100),
            mono: mono(86_400_000_u64 + 200),
        },
    }
    .split_midnights()
    .expect("ordered segment endpoints");
    assert_eq!(pieces.len(), 3);
    assert_eq!(pieces[1].start.utc, utc(0));
}

#[test]
fn idle_threshold_wrap_errors_exceptions_and_separate_mask() {
    let policy = IdlePolicy::default();
    let sample = IdleSample {
        tick: Duration::from_millis(179_999),
        last_input: LastInput::Tick(0),
        policy,
        exceptions: vec![],
    };
    assert_eq!(
        sample
            .decide(at(179_999))
            .expect("valid idle sample")
            .next_check_mono,
        mono(180_000)
    );
    assert!(
        sample
            .decide(at(179_999))
            .expect("valid idle sample")
            .idle()
            .is_none()
    );
    let sample = IdleSample {
        tick: Duration::from_millis(180_000),
        ..sample
    };
    let record = sample
        .decide(at(180_000))
        .expect("valid idle sample")
        .idle()
        .expect("exact boundary idle");
    assert_eq!(record.start, at(180_000));
    let wrap = IdleSample {
        tick: Duration::from_millis(u64::from(u32::MAX) + 101),
        last_input: LastInput::Tick(u32::MAX - 100),
        policy: IdlePolicy {
            threshold: Duration::from_millis(200),
            version: 2,
        },
        exceptions: vec![],
    };
    assert!(
        wrap.decide(at(1_000))
            .expect("valid idle sample")
            .idle()
            .is_some()
    );
    let future = IdleSample {
        tick: Duration::from_millis(1_000),
        last_input: LastInput::Tick(1_001),
        ..sample.clone()
    };
    assert_eq!(
        future.decide(at(1_000)).expect("valid idle sample").error(),
        Some(ReadLastInputError::FutureLastInput)
    );
    let failed = IdleSample {
        last_input: LastInput::ApiFailed,
        ..sample.clone()
    };
    assert_eq!(
        failed
            .decide(at(180_000))
            .expect("valid idle sample")
            .error(),
        Some(ReadLastInputError::ApiFailed)
    );
    let mut fixture = Fixture::active();
    let _ = fixture.send(at(180_000), CaptureEvent::Idle(sample.clone()));
    assert!(matches!(fixture.core.state(), CaptureState::Tracking(_)));
    let grant = ExceptionGrant {
        kind: IdleException::AppExempt,
        started_utc: utc(180_100),
        until_utc: utc(180_100)
            .checked_add(limits::EXCEPTION_CAP * 2)
            .expect("long grant"),
    };
    assert_eq!(grant.expires_at(), utc(7_380_100));
    let excepted = IdleSample {
        tick: Duration::from_millis(180_100),
        exceptions: vec![grant],
        ..sample
    };
    let step = fixture.send(at(180_100), CaptureEvent::Idle(excepted));
    assert!(step.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseAvailability {
            reason: AvailabilityEndReason::Exception(IdleException::AppExempt),
            ..
        }
    )));
    fixture.finish(at(181_000));
}

#[test]
fn checkpoint_confirms_all_open_targets_and_stop_settles_immediately() {
    let mut fixture = Fixture::active();
    let _ = fixture.send(
        at(10),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Paused)),
    );
    let _ = fixture.send(
        at(20),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    let step = fixture.send(at(59_000), CaptureEvent::Wake);
    let point = step
        .writes
        .iter()
        .find_map(CaptureWrite::checkpoint)
        .expect("checkpoint");
    assert!(point.interval.is_none());
    assert_eq!(point.availability.len(), 2);
    assert_eq!(point.commit_by_mono, mono(60_000));
    assert!(
        step.effects
            .contains(&CaptureEffect::FallbackReviewForeground)
    );
    assert!(
        fixture
            .writes
            .iter()
            .filter(|write| matches!(write, CaptureWrite::Checkpoint(_)))
            .count()
            >= 3
    );
    fixture.finish(at(59_100));
}

#[test]
fn maintenance_completes_pending_metadata_without_changing_window_or_interval() {
    let mut fixture = Fixture::active();
    let mut provisional = window(2, "same title");
    if let Foreground::Window { facts, .. } = &mut provisional {
        facts.metadata_source = MetadataSource::Frame;
        facts.exe_name = None;
        facts.display_name = "Provisional name".into();
        assert_eq!(facts.metadata_source.refresh(), MetadataRefresh::Pending);
    }
    let initial = fixture.hook(at(1), provisional.clone());
    let previous = initial
        .writes
        .iter()
        .find_map(|write| match write {
            CaptureWrite::ObserveWindow { instance, .. } => Some(instance.clone()),
            _ => None,
        })
        .expect("provisional instance");
    let maintenance_at = at(0).advance(limits::CHECKPOINT_PERIOD);
    let pending = fixture.send(maintenance_at, CaptureEvent::Wake);
    assert!(pending.effects.contains(&CaptureEffect::ReviewForeground));
    assert!(
        !pending
            .effects
            .contains(&CaptureEffect::FallbackReviewForeground)
    );
    if let Foreground::Window { facts, .. } = &mut provisional {
        facts.metadata_source = MetadataSource::Process;
        facts.exe_name = Some("app.exe".into());
        facts.display_name = "Completed name".into();
    }
    let upgraded = fixture.review(
        maintenance_at.advance(Duration::from_millis(1)),
        provisional,
    );
    let completed = upgraded
        .writes
        .iter()
        .find_map(|write| match write {
            CaptureWrite::ObserveWindow { instance, .. } => Some(instance),
            _ => None,
        })
        .expect("completed instance");
    assert_eq!(completed.id, previous.id);
    assert_eq!(completed.generation, previous.generation);
    assert_eq!(completed.app, previous.app);
    assert_eq!(completed.exe_name.as_deref(), Some("app.exe"));
    assert_eq!(completed.display_name, "Completed name");
    assert!(!upgraded.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::OpenInterval(_) | CaptureWrite::CloseInterval { .. }
    )));
    let next = at(0).advance(limits::CHECKPOINT_PERIOD * 2);
    let settled = fixture.send(next, CaptureEvent::Wake);
    assert!(
        settled
            .effects
            .contains(&CaptureEffect::FallbackReviewForeground)
    );
    assert!(!settled.effects.contains(&CaptureEffect::ReviewForeground));
    fixture.finish(next.advance(Duration::from_millis(1)));
}

#[test]
fn maintenance_uses_fallback_for_settled_metadata() {
    let mut fixture = Fixture::active();
    assert_eq!(MetadataSource::Process.refresh(), MetadataRefresh::Settled);
    let now = at(0).advance(limits::CHECKPOINT_PERIOD);
    let step = fixture.send(now, CaptureEvent::Wake);
    assert!(
        step.effects
            .contains(&CaptureEffect::FallbackReviewForeground)
    );
    assert!(!step.effects.contains(&CaptureEffect::ReviewForeground));
    fixture.finish(now.advance(Duration::from_millis(1)));
}

#[test]
fn maintenance_does_not_retry_unavailable_metadata() {
    let mut fixture = Fixture::active();
    let mut unavailable = window(2, "unavailable metadata");
    if let Foreground::Window { facts, .. } = &mut unavailable {
        facts.metadata_source = MetadataSource::Unavailable;
        facts.app = AppIdentity::Unresolved(facts.class.clone());
        facts.exe_name = None;
        facts.display_name = facts.class.clone();
        assert_eq!(facts.metadata_source.refresh(), MetadataRefresh::Settled);
    }
    let _ = fixture.hook(at(1), unavailable);
    let now = at(0).advance(limits::CHECKPOINT_PERIOD);
    let step = fixture.send(now, CaptureEvent::Wake);
    assert!(
        step.effects
            .contains(&CaptureEffect::FallbackReviewForeground)
    );
    assert!(!step.effects.contains(&CaptureEffect::ReviewForeground));
    fixture.finish(now.advance(Duration::from_millis(1)));
}

#[test]
fn checkpoint_cadence_keeps_its_deadline_across_foreground_boundaries() {
    let mut fixture = Fixture::active();
    let period = limits::CHECKPOINT_PERIOD;
    let before = at(0).advance(period - Duration::from_millis(1));
    let early = fixture.send(before, CaptureEvent::Wake);
    assert!(
        !early
            .writes
            .iter()
            .any(|write| matches!(write, CaptureWrite::Checkpoint(_)))
    );
    let switched = fixture.hook(before, window(2, "just before checkpoint"));
    assert!(switched.writes.iter().any(|write| matches!(write,
        CaptureWrite::Checkpoint(point) if point.at == before
    )));
    for cycle in 1..=2 {
        let now = at(0).advance(period * cycle);
        let step = fixture.send(now, CaptureEvent::Wake);
        assert!(step.writes.iter().any(|write| matches!(write,
            CaptureWrite::Checkpoint(point)
                if point.at == now && point.commit_by_mono == now.advance(limits::BATCH_WAIT).mono
        )));
        assert!(
            step.effects
                .contains(&CaptureEffect::FallbackReviewForeground)
        );
        assert!(
            step.effects
                .contains(&CaptureEffect::ScheduleTimer(Timer::Arm(
                    now.advance(period).mono
                )))
        );
        let _ = fixture.review(now, window(2, "just before checkpoint"));
    }
    fixture.finish(at(0).advance(period * 2 + Duration::from_millis(1)));
}

#[test]
fn overload_gap_waits_for_fresh_read_and_splits_at_clock_boundary() {
    let mut fixture = Fixture::active();
    let _ = fixture.hook(at(10), window(1, "trusted"));
    let overload = fixture.send(at(20), CaptureEvent::EventOverload);
    assert!(
        overload
            .effects
            .contains(&CaptureEffect::DiscardQueuedObservations)
    );
    assert!(overload.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseInterval {
            at: point,
            reason: IntervalEndReason::CaptureGap,
            ..
        } if point.mono == mono(10)
    )));
    assert!(overload.writes.iter().any(|write| matches!(write,
        CaptureWrite::RecordGap(gap)
            if gap.reason == GapReason::EventOverload
                && gap.range == TimeRange { start: at(10), end: at(20) }
    )));
    let changed = fixture.send(
        Timestamp {
            utc: utc(-5_100),
            mono: mono(30),
        },
        CaptureEvent::ClockChanged(ClockChange::TimeChange),
    );
    assert!(changed.writes.iter().any(|write| matches!(write,
        CaptureWrite::RecordGap(gap)
            if gap.segment.get() == 1 && gap.reason == GapReason::EventOverload
                && gap.range == TimeRange { start: at(20), end: at(30) }
    )));
    let recovered = fixture.review(
        Timestamp {
            utc: utc(-5_090),
            mono: mono(40),
        },
        window(2, "recovered"),
    );
    assert!(recovered.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::RecordGap(gap)
            if gap.segment.get() == 2 && gap.reason == GapReason::EventOverload
                && gap.range.start == Timestamp { utc: utc(-5_100), mono: mono(30) }
                && gap.range.end == Timestamp { utc: utc(-5_090), mono: mono(40) }
    )));
    fixture.finish(Timestamp {
        utc: utc(-5_080),
        mono: mono(50),
    });
}

#[test]
fn overload_and_stop_union_do_not_double_count_coverage() {
    let mut fixture = Fixture::active();
    let _ = fixture.send(at(10), CaptureEvent::EventOverload);
    let _ = fixture.send(
        at(20),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    let _ = fixture.send(
        at(30),
        CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
    );
    let _ = fixture.review(at(40), window(1, "restored"));
    fixture.finish(at(50));
}

#[test]
fn truncation_precedes_privacy_and_dropped_titles_never_leave_core() {
    let mut fixture = Fixture::active();
    fixture.policy(
        &rule(
            "title_hidden",
            "{field='title.raw',op='contains',value='secret'}",
        ),
        0,
    );
    let beyond = format!("{}secret", "a".repeat(4_096));
    let step = fixture.hook(at(10), window(1, &beyond));
    assert_eq!(fields(&step).level, CaptureLevel::Full);
    assert_eq!(fields(&step).title_status, TitleStatus::Truncated);
    assert_eq!(
        fields(&step)
            .title
            .as_ref()
            .expect("retained")
            .encode_utf16()
            .count(),
        4_096
    );
    let step = fixture.hook(at(20), window(1, "private secret title"));
    assert_eq!(fields(&step).level, CaptureLevel::TitleHidden);
    assert!(fields(&step).title.is_none());
    assert_eq!(
        fields(&step).privacy.as_ref().expect("explanation").rule_id,
        "user.capture/hide@1"
    );
    assert_eq!(
        fields(&step).privacy.as_ref().expect("explanation").label,
        Some(PrivacyLabel::Text("Sensitive".into()))
    );
    assert!(!format!("{step:?}").contains("private secret title"));
    let changed = fixture.hook(at(30), window(1, "another secret title"));
    assert_eq!(interval_opens(&changed).len(), 1);
    assert!(!format!("{changed:?}").contains("another secret title"));
    assert_eq!(
        Title::readable(&format!("{}😀", "a".repeat(4_095)))
            .text()
            .expect("bounded")
            .encode_utf16()
            .count(),
        4_095
    );
    fixture.finish(at(40));
}

#[test]
fn excluded_fields_system_signals_and_policy_boundaries_are_sanitized() {
    let mut fixture = Fixture::active();
    fixture.policy(
        &rule(
            "excluded",
            "{field='app.exe_name',op='equals',value='app.exe'}",
        ),
        0,
    );
    let step = fixture.hook(at(10), window(1, "excluded secret"));
    assert_eq!(fields(&step).level, CaptureLevel::Excluded);
    assert!(
        !step
            .writes
            .iter()
            .any(|write| matches!(write, CaptureWrite::ObserveWindow { .. }))
    );
    assert!(!format!("{step:?}").contains("app.exe"));
    assert!(step.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseInterval {
            reason: IntervalEndReason::PolicyChanged,
            ..
        }
    )));
    fixture.finish(at(20));
    let mut fixture = Fixture::active();
    let mut foreground = window(2, "display secret");
    if let Foreground::Window { privacy, .. } = &mut foreground {
        privacy.capture_excluded = SystemSignal::Present;
    }
    let step = fixture.hook(at(10), foreground);
    assert_eq!(fields(&step).title_status, TitleStatus::Redacted);
    assert!(!format!("{step:?}").contains("display secret"));
    fixture.finish(at(20));
}

#[test]
fn deadline_scheduler_expiration_cancellation_empty_and_clock_recalculation() {
    let mut deadlines = DeadlineScheduler::<DeadlineKind>::default();
    assert_eq!(deadlines.next(at(0)).expect("valid timer deadline"), None);
    deadlines.register(TimedPolicyKind::Pause, Deadline::Utc(utc(100)));
    deadlines.register(TimedPolicyKind::KeepTiming, Deadline::Mono(mono(200)));
    assert_eq!(
        deadlines.next(at(0)).expect("valid timer deadline"),
        Some(mono(100))
    );
    assert_eq!(
        deadlines
            .next(Timestamp {
                utc: utc(-100),
                mono: mono(50)
            })
            .expect("valid timer deadline"),
        Some(mono(200))
    );
    assert_eq!(
        deadlines.take_due(at(100)),
        vec![DeadlineKind::Policy(TimedPolicyKind::Pause)]
    );
    deadlines.cancel(TimedPolicyKind::KeepTiming);
    assert_eq!(deadlines.next(at(100)).expect("valid timer deadline"), None);
    let mut fixture = Fixture::active();
    let step = fixture.send(
        at(10),
        CaptureEvent::SetTimedState(TimedState {
            policy: TimedPolicy::Privacy(PrivacyMode::Private),
            started: utc(0),
            until: utc(5),
        }),
    );
    assert!(
        step.effects
            .contains(&CaptureEffect::PolicyExpired(TimedPolicyKind::Privacy))
    );
    fixture.finish(at(20));
}

fn batch(id: u64, start: u64, end: u64, count: usize) -> WriteBatch {
    WriteBatch {
        id: ids::IdAllocator::test_batchid(id),
        run: RunId::new(1),
        coverage: vec![SegmentRange {
            segment: ids::IdAllocator::test_segmentid(1),
            range: TimeRange {
                start: at(start),
                end: at(end),
            },
        }],
        writes: vec![
            CaptureWrite::CloseInterval {
                id: ids::IdAllocator::test_rowid(1),
                at: at(end),
                reason: IntervalEndReason::Title
            };
            count
        ],
        title_storm: TitleActivity::Ordinary,
    }
}
#[test]
fn backlog_count_and_time_limits_record_exact_gap_ranges_and_flush_first() {
    let mut backlog = WriteBacklog::new();
    backlog.failed(BacklogFailure::Database);
    assert!(
        backlog
            .push(batch(1, 0, 100, 4_096), at(100))
            .gaps
            .is_empty()
    );
    let overflow = backlog.push(batch(2, 100, 200, 1), at(200));
    assert_eq!(
        overflow.discarded,
        vec![
            ids::IdAllocator::test_batchid(1),
            ids::IdAllocator::test_batchid(2)
        ]
    );
    assert_eq!(backlog.command_count(), 0);
    let StoredGap { run, gap } = backlog.first_gap().expect("gap first");
    assert_eq!(
        gap.range,
        TimeRange {
            start: at(0),
            end: at(200)
        }
    );
    assert_eq!(gap.reason, GapReason::DatabaseError);
    let _ = backlog.push(batch(3, 200, 300, 1), at(300));
    assert!(backlog.front().is_none());
    assert!(backlog.committed_gap(run, gap));
    assert_eq!(
        backlog.front().expect("normal after gap").id,
        ids::IdAllocator::test_batchid(3)
    );
    assert!(backlog.committed(ids::IdAllocator::test_batchid(3)));
    let _ = backlog.push(batch(4, 300, 400, 1), at(400));
    assert!(backlog.advance(at(600_399)).gaps.is_empty());
    let expired = backlog.advance(at(600_400));
    assert_eq!(
        expired.gaps[0].range,
        TimeRange {
            start: at(300),
            end: at(400)
        }
    );
}

#[test]
fn backlog_coalesces_only_replaceable_checkpoint_targets_and_detects_missed_commit_deadline() {
    let mut backlog = WriteBacklog::new();
    let point = Checkpoint {
        run: RunId::new(1),
        segment: ids::IdAllocator::test_segmentid(1),
        interval: Some(ids::IdAllocator::test_rowid(1)),
        web: None,
        availability: vec![],
        at: at(59_000),
        commit_by_mono: mono(60_000),
    };
    let mut first = batch(1, 0, 59_000, 0);
    first.writes.push(CaptureWrite::Checkpoint(point.clone()));
    let _ = backlog.push(first.clone(), at(59_000));
    let mut replacement = first;
    replacement.id = ids::IdAllocator::test_batchid(2);
    replacement.writes = vec![CaptureWrite::Checkpoint(Checkpoint {
        at: at(59_100),
        commit_by_mono: mono(60_100),

        ..point
    })];
    assert_eq!(
        backlog.push(replacement, at(59_100)).coalesced,
        vec![ids::IdAllocator::test_batchid(1)]
    );
    assert_eq!(backlog.command_count(), 1);
    assert_eq!(
        backlog.advance(at(60_101)).gaps[0].reason,
        GapReason::WriteQueueOverload
    );
}

#[test]
fn seeded_event_sequences_conserve_duration_per_run_and_clock_segment() {
    let mut seed = 0x45f1_ba8du64;
    for _case in 0..16 {
        let mut fixture = Fixture::active();
        let mut now = at(0);
        for _ in 0..300 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            now = now.advance(Duration::from_millis(1 + ((seed >> 32) % 200)));
            let reason = match (seed >> 16) % 4 {
                0 => StopReason::Locked,
                1 => StopReason::Disconnected,
                2 => StopReason::Suspended,
                _ => StopReason::Paused,
            };
            match seed % 10 {
                0 => {
                    let _ = fixture.send(now, CaptureEvent::Stop(StopChange::Begin(reason)));
                }
                1 => {
                    let _ = fixture.send(now, CaptureEvent::Stop(StopChange::End(reason)));
                }
                2 => {
                    let _ = fixture.send(now, CaptureEvent::EventOverload);
                }
                3 => {
                    now.utc = now
                        .utc
                        .checked_sub(Duration::from_millis(3_000))
                        .expect("rollback fits test range");
                    let _ = fixture.send(now, CaptureEvent::ClockChanged(ClockChange::TimeChange));
                }
                4 => {
                    let _ = fixture.send(now, CaptureEvent::Wake);
                }
                5 => {
                    let _ =
                        fixture.review(now, Foreground::None(NoForegroundReason::UnknownDesktop));
                }
                _ => {
                    let _ = fixture.review(
                        now,
                        window((seed >> 8) % 3 + 1, &format!("title {}", seed % 7)),
                    );
                }
            }
        }
        fixture.finish(now.advance(Duration::from_millis(100)));
    }
}

#[test]
fn failed_buffer_repair_and_core_tail_gap_conserve_persisted_duration() {
    let mut fixture = Fixture::active();
    let mut persisted = fixture.writes.clone();
    let lost = fixture.hook(at(10), window(2, "lost private fact"));
    let CaptureParts { batch, .. } = lost.into_parts(RunId::new(1));
    let mut backlog = WriteBacklog::new();
    backlog.failed(BacklogFailure::Database);
    let _ = backlog.push(batch.expect("write batch"), at(10));
    let outcome = backlog.advance(at(600_010));
    assert_eq!(outcome.gaps.len(), 1);
    persisted.extend(backlog.recovery_writes());
    let reset = fixture.send(
        at(600_010),
        CaptureEvent::PersistenceGap {
            reason: GapReason::DatabaseError,
            lost_through: at(10),
        },
    );
    assert!(
        !reset
            .writes
            .iter()
            .any(|write| matches!(write, CaptureWrite::CloseInterval { .. }))
    );
    persisted.extend(reset.writes);
    persisted.extend(
        fixture
            .review(at(600_020), window(1, "after recovery"))
            .writes,
    );
    persisted.extend(fixture.send(at(600_030), CaptureEvent::Shutdown).writes);
    assert_conservation(&persisted);
}

#[test]
fn clock_boundary_batch_loss_preserves_segments_and_identity_free_gaps() {
    let mut fixture = Fixture::active();
    let mut persisted = fixture.writes.clone();
    let jump = fixture.send(
        Timestamp {
            utc: utc(-5_100),
            mono: mono(20),
        },
        CaptureEvent::ClockChanged(ClockChange::TimeChange),
    );
    assert_eq!(jump.coverage.len(), 2);
    let CaptureParts { batch, .. } = jump.into_parts(RunId::new(1));
    let mut backlog = WriteBacklog::new();
    let _ = backlog.push(batch.expect("boundary batch"), at(20));
    let loss = backlog.advance(at(600_020));
    assert_eq!(loss.gaps.len(), 2);
    while let Some(StoredGap { run, gap }) = backlog.first_gap() {
        persisted.extend(backlog.recovery_writes());
        assert!(backlog.committed_gap(run, gap));
    }
    let now = Timestamp {
        utc: utc(594_900),
        mono: mono(600_020),
    };
    persisted.extend(
        fixture
            .send(
                now,
                CaptureEvent::PersistenceGap {
                    reason: GapReason::WriteQueueOverload,
                    lost_through: Timestamp {
                        utc: utc(-5_100),
                        mono: mono(20),
                    },
                },
            )
            .writes,
    );
    persisted.extend(
        fixture
            .review(
                now.advance(Duration::from_millis(10)),
                window(1, "restored"),
            )
            .writes,
    );
    persisted.extend(
        fixture
            .send(
                now.advance(Duration::from_millis(20)),
                CaptureEvent::Shutdown,
            )
            .writes,
    );
    assert_conservation(&persisted);
}

#[test]
fn discarded_batch_feedback_allows_later_commits_without_database_row_ids() {
    let StartedCapture {
        mut core,
        step: initial,
    } = CaptureCore::start(RunId::new(1), at(0)).expect("valid capture startup");
    let rules = RuleRegistry::from_state(RegistryState::default())
        .expect("registry")
        .snapshots()
        .load();
    let first = initial.batch.expect("initial batch");
    let settled = core.step(CaptureInput {
        at: at(1),
        rules: Arc::clone(&rules),
        event: CaptureEvent::BatchDiscarded(first),
    });
    assert!(settled.is_ok());
    let next = core
        .step(CaptureInput {
            at: at(2),
            rules: Arc::clone(&rules),
            event: CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
        })
        .expect("valid capture event");
    assert!(
        next.writes.is_empty(),
        "session query alone must not open an interval"
    );
    let next = core
        .step(CaptureInput {
            at: at(2),
            rules: Arc::clone(&rules),
            event: reading(
                ObservationSource::Review,
                window(1, "first reviewed window"),
            ),
        })
        .expect("valid capture event");
    let batch = next.batch.expect("review writes");
    let settled = core.step(CaptureInput {
        at: at(3),
        rules: Arc::clone(&rules),
        event: CaptureEvent::Committed(batch),
    });
    assert!(settled.is_ok());
    assert_eq!(core.committed_batch(), batch);
    let stale = core.step(CaptureInput {
        at: at(4),
        rules,
        event: CaptureEvent::Committed(batch),
    });
    assert!(matches!(
        stale,
        Err(StepCaptureError::InvalidAcknowledgement)
    ));
}

#[test]
fn idle_exception_expiry_does_not_backdate_idle_through_suppressed_time() {
    let mut fixture = Fixture::active();
    let base = IdleSample {
        tick: Duration::from_millis(180_000),
        last_input: LastInput::Tick(0),
        policy: IdlePolicy::default(),
        exceptions: vec![],
    };
    let _ = fixture.send(at(180_000), CaptureEvent::Idle(base.clone()));
    let grant = ExceptionGrant {
        kind: IdleException::KeepTiming,
        started_utc: utc(180_100),
        until_utc: utc(200_000),
    };
    let _ = fixture.send(
        at(180_100),
        CaptureEvent::Idle(IdleSample {
            tick: Duration::from_millis(180_100),
            exceptions: vec![grant],
            ..base.clone()
        }),
    );
    let resumed = fixture.send(
        at(200_000),
        CaptureEvent::Idle(IdleSample {
            tick: Duration::from_millis(200_000),
            exceptions: vec![grant],
            ..base
        }),
    );
    let row = resumed
        .writes
        .iter()
        .find_map(|write| match write {
            CaptureWrite::OpenAvailability(row) => Some(row),
            _ => None,
        })
        .expect("idle reopened");
    assert_eq!(row.start, at(200_000));
    fixture.finish(at(200_100));
}

#[test]
fn privacy_relaxation_does_not_restore_cached_dropped_title_and_expiry_splits_now() {
    let mut fixture = Fixture::active();
    let mut foreground = window(2, "never restore this title");
    if let Foreground::Window { privacy, .. } = &mut foreground {
        privacy.mode = PrivacyMode::Private;
    }
    let _ = fixture.hook(at(10), foreground);
    let _ = fixture.send(
        at(20),
        CaptureEvent::SetTimedState(TimedState {
            policy: TimedPolicy::Privacy(PrivacyMode::Private),
            started: utc(20),
            until: utc(30),
        }),
    );
    let expiry = fixture.send(at(30), CaptureEvent::Wake);
    assert!(expiry.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseInterval {
            reason: IntervalEndReason::PolicyChanged,
            ..
        }
    )));
    assert_eq!(fields(&expiry).level, CaptureLevel::TitleHidden);
    assert!(fields(&expiry).title.is_none());
    assert!(!format!("{expiry:?}").contains("never restore this title"));
    fixture.finish(at(40));
}

#[test]
fn suspend_resume_uses_wall_time_for_midnight_masks_and_unbiased_time_for_foreground() {
    let start = Timestamp {
        utc: utc(86_400_000 - 100),
        mono: mono(0),
    };
    let mut fixture = Fixture::new(start);
    let _ = fixture.send(
        start,
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    let _ = fixture.review(start, window(1, "before sleep"));
    let _ = fixture.send(
        start.advance(Duration::from_millis(10)),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Suspended)),
    );
    let resume = Timestamp {
        utc: utc(2 * 86_400_000 + 100),
        mono: mono(20),
    };
    let step = fixture.send(
        resume,
        CaptureEvent::Stop(StopChange::End(StopReason::Suspended)),
    );
    assert!(step.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseAvailability {
            reason: AvailabilityEndReason::MidnightSplit,
            ..
        }
    )));
    assert!(step.writes.iter().any(|write| matches!(write, CaptureWrite::OpenClockSegment { segment, at } if segment.get() == 2 && *at == resume)));
    let _ = fixture.review(
        resume.advance(Duration::from_millis(1)),
        window(1, "after sleep"),
    );
    fixture.finish(resume.advance(Duration::from_millis(10)));
}

#[test]
fn crash_recovery_uses_each_rows_confirmation_and_splits_long_locked_mask() {
    let start = Timestamp {
        utc: utc(86_400_000 - 100),
        mono: mono(0),
    };
    let row = OpenAvailability {
        id: ids::IdAllocator::test_rowid(1),
        segment: ids::IdAllocator::test_segmentid(1),
        reason: AvailabilityReason::Stopped(StopReason::Locked),
        start,
        idle: None,
    };
    let confirmed = start.advance(Duration::from_millis(2 * 86_400_000_u64));
    let mut persisted = vec![
        CaptureWrite::OpenRun {
            run: RunId::new(1),
            at: start,
        },
        CaptureWrite::OpenClockSegment {
            segment: ids::IdAllocator::test_segmentid(1),
            at: start,
        },
        CaptureWrite::OpenAvailability(row.clone()),
    ];
    let plan = RecoverableRun {
        run: RunId::new(1),
        confirmed,
        next_row: ids::IdAllocator::test_rowid(2),
        intervals: vec![],
        availability: vec![ConfirmedAvailability { row, confirmed }],
        segments: vec![ConfirmedSegment {
            segment: ids::IdAllocator::test_segmentid(1),
            confirmed,
        }],
    }
    .settle();
    assert!(matches!(
        plan.last(),
        Some(CaptureWrite::CloseRun {
            reason: RunEndReason::CrashRecovered,
            ..
        })
    ));
    assert_eq!(
        plan.iter()
            .filter(|write| matches!(write, CaptureWrite::CloseAvailability { .. }))
            .count(),
        3
    );
    persisted.extend(plan);
    assert_conservation(&persisted);
    let mut fixture = Fixture::active();
    let row = fixture
        .writes
        .iter()
        .rev()
        .find_map(|write| match write {
            CaptureWrite::OpenInterval(row) => Some(row.clone()),
            _ => None,
        })
        .expect("foreground row");
    let plan = RecoverableRun {
        run: RunId::new(1),
        confirmed: at(59_000),
        next_row: ids::IdAllocator::test_rowid(100),
        intervals: vec![ConfirmedInterval {
            row,
            confirmed: at(58_000),
        }],
        availability: vec![],
        segments: vec![ConfirmedSegment {
            segment: ids::IdAllocator::test_segmentid(1),
            confirmed: at(59_000),
        }],
    }
    .settle();
    assert!(plan.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseInterval {
            at: point,
            reason: IntervalEndReason::CrashRecovered,
            ..
        } if point.mono == mono(58_000)
    )));
    let _ = fixture.send(at(1), CaptureEvent::Shutdown);
}

#[test]
fn policy_change_during_resume_wait_does_not_reopen_cached_window() {
    let mut fixture = Fixture::active();
    let _ = fixture.send(
        at(10),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Paused)),
    );
    let _ = fixture.send(
        at(20),
        CaptureEvent::Stop(StopChange::End(StopReason::Paused)),
    );
    let policy = fixture.send(
        at(30),
        CaptureEvent::PolicyChanged(PolicyObservation::Refresh),
    );
    assert!(
        interval_opens(&policy)
            .iter()
            .all(|row| matches!(row.fact, IntervalFact::NoForeground(_)))
    );
    let read = fixture.hook(at(40), window(2, "fresh callback read"));
    assert!(matches!(
        interval_opens(&read).last().expect("fresh fact").fact,
        IntervalFact::Window { .. }
    ));
    let _ = fixture.review(at(50), window(2, "reviewed"));
    fixture.finish(at(60));
}

#[test]
fn overload_across_midnight_ends_at_trusted_time_without_fabricated_foreground() {
    let start = Timestamp {
        utc: utc(86_400_000 - 100),
        mono: mono(0),
    };
    let mut fixture = Fixture::new(start);
    let _ = fixture.send(
        start,
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    let _ = fixture.review(start, window(1, "trusted"));
    let overloaded = fixture.send(
        start.advance(Duration::from_millis(200)),
        CaptureEvent::EventOverload,
    );
    assert!(
        !overloaded
            .writes
            .iter()
            .any(|write| matches!(write, CaptureWrite::OpenInterval(_)))
    );
    let _ = fixture.review(
        start.advance(Duration::from_millis(300)),
        window(1, "restored"),
    );
    fixture.finish(start.advance(Duration::from_millis(400)));
}

#[test]
fn backlog_has_one_adaptive_deadline_and_coalescing_preserves_oldest_commit_budget() {
    let mut backlog = WriteBacklog::new();
    assert_eq!(backlog.next_deadline(), None);
    let _ = backlog.push(batch(1, 0, 100, 1), at(100));
    assert_eq!(backlog.next_deadline(), Some(mono(600_100)));
    assert!(backlog.committed(ids::IdAllocator::test_batchid(1)));
    assert_eq!(backlog.next_deadline(), None);
    let mut first = batch(2, 0, 59_000, 0);
    first.writes.push(CaptureWrite::Checkpoint(Checkpoint {
        run: RunId::new(1),
        segment: ids::IdAllocator::test_segmentid(1),
        interval: Some(ids::IdAllocator::test_rowid(1)),
        web: None,
        availability: vec![],
        at: at(59_000),
        commit_by_mono: mono(60_000),
    }));
    let _ = backlog.push(first, at(59_000));
    let mut latest = batch(3, 59_000, 59_100, 0);
    latest.writes.push(CaptureWrite::Checkpoint(Checkpoint {
        run: RunId::new(1),
        segment: ids::IdAllocator::test_segmentid(1),
        interval: Some(ids::IdAllocator::test_rowid(1)),
        web: None,
        availability: vec![],
        at: at(59_100),
        commit_by_mono: mono(60_100),
    }));
    let coalesced = backlog.push(latest, at(59_100));
    assert_eq!(coalesced.coalesced, vec![ids::IdAllocator::test_batchid(2)]);
    assert_eq!(backlog.next_deadline(), Some(mono(60_001)));
    assert_eq!(
        backlog.front().expect("replacement").coverage[0]
            .range
            .start,
        at(0)
    );
}

#[test]
fn overdue_maintenance_marks_unknown_range_instead_of_confirming_an_unreviewed_window() {
    let mut fixture = Fixture::active();
    let step = fixture.send(at(60_001), CaptureEvent::Wake);
    assert!(matches!(
        fixture.core.state(),
        CaptureState::Gap(GapReason::EventOverload)
    ));
    assert!(step.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseInterval {
            at: point,
            reason: IntervalEndReason::CaptureGap,
            ..
        } if point.mono == mono(0)
    )));
    let _ = fixture.review(at(60_010), window(1, "fresh after stall"));
    fixture.finish(at(60_020));
}

#[test]
fn no_interval_is_emitted_until_session_and_fresh_foreground_read_both_arrive() {
    let mut fixture = Fixture::new(at(0));
    let ready = fixture.send(
        at(0),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    assert!(interval_opens(&ready).is_empty());
    let policy = fixture.send(
        at(10),
        CaptureEvent::PolicyChanged(PolicyObservation::Refresh),
    );
    assert!(interval_opens(&policy).is_empty());
    let locked = fixture.send(
        at(20),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    assert!(interval_opens(&locked).is_empty());
    let resumed = fixture.send(
        at(30),
        CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
    );
    assert!(interval_opens(&resumed).is_empty());
    let hook = fixture.hook(at(40), window(1, "fresh callback read"));
    assert!(!interval_opens(&hook).is_empty());
    let reviewed = fixture.review(at(50), window(1, "reviewed"));
    assert!(!interval_opens(&reviewed).is_empty());
    fixture.finish(at(60));
}

#[test]
fn invalid_capture_inputs_leave_every_core_component_unchanged() {
    let mut fixture = Fixture::active();
    let _ = fixture.hook(at(10), window(1, "known state"));
    let cases = [
        CaptureInput {
            at: at(9),
            rules: fixture.rules.snapshots().load(),
            event: CaptureEvent::Wake,
        },
        CaptureInput {
            at: at(11),
            rules: fixture.rules.snapshots().load(),
            event: CaptureEvent::Committed(ids::IdAllocator::test_batchid(u64::MAX)),
        },
        CaptureInput {
            at: Timestamp {
                utc: UtcInstant::new(jiff::Timestamp::MAX),
                mono: mono(11),
            },
            rules: fixture.rules.snapshots().load(),
            event: CaptureEvent::Wake,
        },
    ];
    for (index, input) in cases.into_iter().enumerate() {
        let before = format!("{:?}", fixture.core);
        let error = fixture
            .core
            .step(input)
            .expect_err("invalid work unit must be rejected");
        match index {
            0 => assert!(matches!(error, StepCaptureError::BackwardMonotonicTime)),
            1 => assert!(matches!(error, StepCaptureError::InvalidAcknowledgement)),
            2 => assert!(matches!(error, StepCaptureError::Time { .. })),
            _ => unreachable!("three explicit cases"),
        }
        assert_eq!(
            format!("{:?}", fixture.core),
            before,
            "rejected input {index} changed the core"
        );
    }
    fixture.finish(at(20));
}

#[test]
fn foreground_view_has_actual_boundary_and_only_sanitized_identity_and_title() {
    let mut fixture = Fixture::active();
    let _ = fixture.hook(at(10), window(1, "allowed title"));
    let row = fixture.core.foreground_view().expect("tracking interval");
    assert_eq!(row.start, at(10));
    assert_eq!(row.app, Some(AppIdentity::Exe("c:\\app.exe".into())));
    assert_eq!(row.title.as_deref(), Some("allowed title"));
    fixture.policy(
        &rule(
            "title_hidden",
            "{field='app.exe_name',op='equals',value='app.exe'}",
        ),
        0,
    );
    let _ = fixture.hook(at(20), window(1, "secret title"));
    let row = fixture.core.foreground_view().expect("redacted interval");
    assert_eq!(row.start, at(20));
    assert_eq!(row.app, Some(AppIdentity::Exe("c:\\app.exe".into())));
    assert_eq!(row.title, None);
    fixture.policy(
        &rule(
            "excluded",
            "{field='app.exe_name',op='equals',value='app.exe'}",
        ),
        1,
    );
    let _ = fixture.hook(at(30), window(1, "excluded title"));
    let row = fixture.core.foreground_view().expect("excluded interval");
    assert_eq!(row.start, at(30));
    assert_eq!(row.app, None);
    assert_eq!(row.title, None);
    let _ = fixture.send(
        at(40),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    assert!(fixture.core.foreground_view().is_none());
    fixture.finish(at(50));
}

#[test]
fn offline_web_privacy_drops_titles_immediately_without_changing_non_browser_capture() {
    for condition in [
        "{field='web.domain',op='domain_suffix',value='bank.example'}",
        "{field='web.tab_title',op='contains',value='secret'}",
        "{field='browser.profile_label',op='equals',value='Private'}",
    ] {
        let mut fixture = Fixture::active();
        fixture.policy(&rule("title_hidden", condition), 0);
        assert!(
            fixture
                .rules
                .snapshots()
                .load()
                .privacy()
                .requires_web_privacy()
        );
        let mut browser = window(2, "offline secret");
        if let Foreground::Window { privacy, .. } = &mut browser {
            privacy.browser = BrowserContext::Offline;
        }
        let step = fixture.hook(at(10), browser);
        assert_eq!(fields(&step).level, CaptureLevel::TitleHidden);
        assert_eq!(fields(&step).title, None);
        assert!(!format!("{step:?}").contains("offline secret"));
        let view = fixture
            .core
            .foreground_view()
            .expect("offline browser view");
        assert!(view.app.is_some());
        assert_eq!(view.title, None);
        assert_eq!(view.start, at(10));
        let step = fixture.hook(at(20), window(3, "non-browser title"));
        assert_eq!(fields(&step).level, CaptureLevel::Full);
        assert_eq!(fields(&step).title.as_deref(), Some("non-browser title"));
        fixture.finish(at(30));
    }
    let mut fixture = Fixture::active();
    let mut browser = window(2, "allowed offline title");
    if let Foreground::Window { privacy, .. } = &mut browser {
        privacy.browser = BrowserContext::Offline;
    }
    let step = fixture.hook(at(10), browser);
    assert_eq!(
        fields(&step).title.as_deref(),
        Some("allowed offline title")
    );
    fixture.finish(at(20));
}

#[test]
fn tolerated_drift_midnight_boundaries_stay_inside_the_row() {
    for start in [
        at(1_000),
        Timestamp {
            utc: utc(-2_000),
            mono: mono(0),
        },
    ] {
        let mut fixture = Fixture::new(start);
        let _ = fixture.send(
            start,
            CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
        );
        let _ = fixture.review(start, window(1, "initial"));
        let sample = if start.utc == utc(1_000) {
            Timestamp {
                utc: utc(-500),
                mono: mono(1_100),
            }
        } else {
            Timestamp {
                utc: utc(-100),
                mono: mono(2_500),
            }
        };
        let _ = fixture.hook(sample, window(1, "midnight drift"));
        fixture.finish(Timestamp {
            utc: start
                .utc
                .checked_add(Duration::from_millis(3_000))
                .expect("UTC"),
            mono: start.mono.advance(Duration::from_millis(3_000)),
        });
    }
}

#[test]
fn policy_changes_close_the_old_segment_before_reevaluation() {
    for offset in [-5_000, 5_000] {
        enum PolicyTrigger {
            Explicit,
            RuleEpoch,
        }
        for trigger in [PolicyTrigger::Explicit, PolicyTrigger::RuleEpoch] {
            let mut fixture = Fixture::active();
            if matches!(trigger, PolicyTrigger::RuleEpoch) {
                fixture.policy(
                    &rule(
                        "title_hidden",
                        "{field='app.exe_name',op='equals',value='app.exe'}",
                    ),
                    0,
                );
            }
            let changed = Timestamp {
                utc: utc(offset),
                mono: mono(200),
            };
            let event = if matches!(trigger, PolicyTrigger::RuleEpoch) {
                reading(ObservationSource::Review, window(1, "new rules"))
            } else {
                CaptureEvent::PolicyChanged(PolicyObservation::Refresh)
            };
            let step = fixture.send(changed, event);
            assert!(step.writes.iter().any(|write| matches!(write, CaptureWrite::CloseInterval { at: end, reason: IntervalEndReason::ClockJump, .. } if *end == at(200))), "old interval must close through its segment: {step:?}");
            fixture.finish(changed.advance(Duration::from_millis(10)));
        }
    }
}

#[test]
fn tolerated_backward_utc_orders_waiting_gaps_coverage_and_policy_closes() {
    let mut fixture = Fixture::active();
    let _ = fixture.send(
        at(10),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    let ahead = Timestamp {
        utc: utc(1_100),
        mono: mono(100),
    };
    let _ = fixture.send(
        ahead,
        CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
    );
    let reviewed = fixture.review(at(200), window(2, "review"));
    assert!(
        reviewed
            .coverage
            .iter()
            .all(|span| span.range.end.utc >= span.range.start.utc)
    );
    let _ = fixture.send(
        Timestamp {
            utc: utc(60_000),
            mono: mono(58_000),
        },
        CaptureEvent::EventOverload,
    );
    let checkpoint = fixture.send(at(59_000), CaptureEvent::Wake);
    assert!(
        checkpoint
            .coverage
            .iter()
            .all(|span| span.range.end.utc >= span.range.start.utc)
    );
    let _ = fixture.review(at(59_010), window(1, "recovered"));
    let _ = fixture.send(
        Timestamp {
            utc: utc(60_020),
            mono: mono(59_020),
        },
        CaptureEvent::PolicyChanged(PolicyObservation::Refresh),
    );
    let _ = fixture.send(
        at(59_030),
        CaptureEvent::PolicyChanged(PolicyObservation::Refresh),
    );
    fixture.finish(at(59_040));
}

#[test]
fn admission_rejects_submillisecond_timestamps_and_exception_deadlines() {
    let fractional = UtcInstant::new(jiff::Timestamp::from_nanosecond(1).expect("fractional UTC"));
    assert!(
        CaptureCore::start(
            RunId::new(1),
            Timestamp {
                utc: fractional,
                mono: mono(0)
            }
        )
        .is_err()
    );
    let mut fixture = Fixture::active();
    let sample = IdleSample {
        tick: Duration::ZERO,
        last_input: LastInput::Tick(0),
        policy: IdlePolicy::default(),
        exceptions: vec![ExceptionGrant {
            kind: IdleException::KeepTiming,
            started_utc: utc(0),
            until_utc: fractional,
        }],
    };
    assert!(matches!(
        sample.decide(at(0)),
        Err(AdvanceTimeError::Submillisecond)
    ));
    for input in [
        CaptureInput {
            at: Timestamp {
                utc: fractional,
                mono: mono(1),
            },
            event: CaptureEvent::Wake,
            rules: fixture.rules.snapshots().load(),
        },
        CaptureInput {
            at: at(0),
            event: CaptureEvent::Idle(sample),
            rules: fixture.rules.snapshots().load(),
        },
    ] {
        let before = format!("{:?}", fixture.core);
        assert!(matches!(
            fixture.core.step(input),
            Err(StepCaptureError::Time {
                source: AdvanceTimeError::Submillisecond
            })
        ));
        assert_eq!(format!("{:?}", fixture.core), before);
    }
}

#[test]
fn startup_readiness_uses_the_active_segment_after_clock_reopens() {
    enum StartupEvidence {
        Unavailable,
        LockAndUnlock,
    }
    for change in [ClockChange::Resume, ClockChange::TimeChange] {
        for evidence in [StartupEvidence::Unavailable, StartupEvidence::LockAndUnlock] {
            for reason in [None, Some(StopReason::Locked)] {
                let mut fixture = Fixture::new(at(0));
                let _ = fixture.send(at(10), CaptureEvent::Session(SessionStatus::Unavailable));
                if matches!(evidence, StartupEvidence::LockAndUnlock) {
                    let _ = fixture.send(
                        at(20),
                        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
                    );
                    let _ = fixture.send(
                        at(30),
                        CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
                    );
                }
                let changed = Timestamp {
                    utc: utc(-5_000),
                    mono: mono(100),
                };
                let _ = fixture.send(changed, CaptureEvent::ClockChanged(change));
                let ready = changed.advance(Duration::from_millis(10));
                let step = fixture.send(
                    ready,
                    CaptureEvent::Session(SessionStatus::Ready(reason.into_iter().collect())),
                );
                assert!(step.writes.iter().all(|write| match write {
                    CaptureWrite::OpenAvailability(row) => row.start.mono >= changed.mono,
                    _ => true,
                }));
                let _ =
                    fixture.review(ready.advance(Duration::from_millis(10)), window(1, "ready"));
                fixture.finish(ready.advance(Duration::from_millis(20)));
            }
        }
    }
}

struct DriftSequence {
    seed: u64,
}
impl DriftSequence {
    // Fixed LCG parameters keep every failing sequence reproducible.
    const MULTIPLIER: u64 = 6_364_136_223_846_793_005;
    const INCREMENT: u64 = 1;
    fn next(&mut self) -> u64 {
        self.seed = self
            .seed
            .wrapping_mul(Self::MULTIPLIER)
            .wrapping_add(Self::INCREMENT);
        self.seed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DriftStream {
    Foreground,
    Availability(AvailabilityReason),
    Gap,
}
struct DriftRow {
    segment: SegmentId,
    start: Timestamp,
    stream: DriftStream,
}
#[derive(Default)]
struct DriftAudit {
    rows: std::collections::BTreeMap<RowId, DriftRow>,
    segments: std::collections::BTreeMap<SegmentId, TimeRange>,
    streams:
        std::collections::BTreeMap<SegmentId, std::collections::BTreeMap<DriftStream, Timestamp>>,
}
impl DriftAudit {
    fn check_range(&mut self, segment: SegmentId, stream: DriftStream, range: TimeRange) {
        let bounds = self.segments.get(&segment).expect("known segment");
        assert!(
            range.start.mono >= bounds.start.mono && range.end.mono <= bounds.end.mono,
            "monotonic bounds: {range:?} in {bounds:?}"
        );
        assert!(
            range.start.utc >= bounds.start.utc && range.end.utc <= bounds.end.utc,
            "UTC bounds: {range:?} in {bounds:?}"
        );
        assert!(
            range.end.mono >= range.start.mono && range.end.utc >= range.start.utc,
            "ordered range: {range:?}"
        );
        if let Some(previous) = self
            .streams
            .entry(segment)
            .or_default()
            .insert(stream, range.end)
        {
            assert!(
                previous.mono <= range.start.mono && previous.utc <= range.start.utc,
                "overlap in {stream:?}: {previous:?}, {range:?}"
            );
        }
    }
    fn check(mut self, writes: &[CaptureWrite]) {
        for write in writes {
            match write {
                CaptureWrite::OpenClockSegment { segment, at } => {
                    self.segments.insert(
                        *segment,
                        TimeRange {
                            start: *at,
                            end: *at,
                        },
                    );
                }
                CaptureWrite::CloseClockSegment { segment, at, .. } => {
                    self.segments.get_mut(segment).expect("opened segment").end = *at;
                }
                _ => {}
            }
        }
        for write in writes {
            match write {
                CaptureWrite::OpenInterval(row) => {
                    self.rows.insert(
                        row.id,
                        DriftRow {
                            segment: row.segment,
                            start: row.start,
                            stream: DriftStream::Foreground,
                        },
                    );
                }
                CaptureWrite::OpenAvailability(row) => {
                    self.rows.insert(
                        row.id,
                        DriftRow {
                            segment: row.segment,
                            start: row.start,
                            stream: DriftStream::Availability(row.reason),
                        },
                    );
                }
                CaptureWrite::CloseInterval { id, at, .. }
                | CaptureWrite::CloseAvailability { id, at, .. } => {
                    let row = self.rows.remove(id).expect("opened row");
                    self.check_range(
                        row.segment,
                        row.stream,
                        TimeRange {
                            start: row.start,
                            end: *at,
                        },
                    );
                }
                CaptureWrite::RecordGap(gap) => {
                    self.check_range(gap.segment, DriftStream::Gap, gap.range)
                }
                _ => {}
            }
        }
        assert!(self.rows.is_empty());
    }
}

#[test]
fn seeded_small_drift_sequences_preserve_segment_bounds_order_and_duration() {
    const CASES: u64 = 24;
    const EVENTS: u64 = 400;
    const MAX_STEP_MS: u64 = 400;
    const SEED: u64 = 0x52ed_bac4;
    let tolerance = i64::try_from(limits::CLOCK_DRIFT.as_millis()).expect("tolerance");
    let offset_count = u64::try_from(tolerance * 2 + 1).expect("offset range");
    for case in 0..CASES {
        let mut sequence = DriftSequence { seed: SEED + case };
        let origin = Timestamp {
            utc: utc(-1_500),
            mono: mono(0),
        };
        let mut fixture = Fixture::new(origin);
        let _ = fixture.send(
            origin,
            CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
        );
        let _ = fixture.review(origin, window(1, "initial"));
        let mut now = origin;
        let mut anchor = origin;
        let mut last_input = 0;
        for _ in 0..EVENTS {
            now.mono = now
                .mono
                .advance(Duration::from_millis(sequence.next() % MAX_STEP_MS + 1));
            let projected = anchor.project(now.mono);
            let offset = i64::try_from(sequence.next() % offset_count).expect("offset") - tolerance;
            now.utc = utc(i64::try_from(projected.utc).expect("UTC millis") + offset);
            if sequence.next().is_multiple_of(8) {
                last_input = u32::try_from(now.mono.get()).expect("small input tick");
            }
            let event = match sequence.next() % 10 {
                0 => CaptureEvent::PolicyChanged(PolicyObservation::Refresh),
                1 => CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
                2 => CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
                3 => CaptureEvent::EventOverload,
                4 => CaptureEvent::Wake,
                5 => {
                    if sequence.next().is_multiple_of(7) {
                        now.utc = projected
                            .utc
                            .checked_sub(limits::CLOCK_DRIFT + Duration::from_millis(1))
                            .expect("small rollback");
                    }
                    CaptureEvent::ClockChanged(ClockChange::TimeChange)
                }
                6 => CaptureEvent::Idle(IdleSample {
                    tick: Duration::from_millis(now.mono.get()),
                    last_input: LastInput::Tick(last_input),
                    policy: IdlePolicy {
                        threshold: Duration::from_millis(500),
                        version: 1,
                    },
                    exceptions: Vec::new(),
                }),
                _ => reading(
                    ObservationSource::Review,
                    window(sequence.next() % 3 + 1, "drift"),
                ),
            };
            let step = fixture.send(now, event);
            for write in &step.writes {
                if let CaptureWrite::OpenClockSegment { at, .. } = write {
                    anchor = *at;
                }
            }
            assert!(
                step.coverage
                    .iter()
                    .all(|span| span.range.start.utc <= span.range.end.utc
                        && span.range.start.mono <= span.range.end.mono),
                "case {case}: {step:?}"
            );
        }
        let writes = fixture.finish(anchor.project(now.mono.advance(Duration::from_millis(1))));
        DriftAudit::default().check(&writes);
    }
}

#[test]
fn tolerated_drift_uses_sampled_utc_for_policies_and_projected_midnight_for_facts() {
    let origin = Timestamp {
        utc: utc(-1_000),
        mono: mono(0),
    };
    let mut fixture = Fixture::new(origin);
    let _ = fixture.send(
        origin,
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    let _ = fixture.review(origin, window(1, "initial"));
    let _ = fixture.send(
        origin,
        CaptureEvent::SetTimedState(TimedState {
            policy: TimedPolicy::KeepTiming,
            started: origin.utc,
            until: utc(500),
        }),
    );
    let ahead = Timestamp {
        utc: utc(600),
        mono: mono(100),
    };
    let step = fixture.send(ahead, CaptureEvent::Wake);
    assert!(step.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::ClearTimedPolicy(TimedPolicyKind::KeepTiming)
    )));
    assert!(
        step.effects
            .contains(&CaptureEffect::ScheduleTimer(Timer::Arm(mono(1_000)))),
        "midnight must follow the segment's mapping: {step:?}"
    );
    fixture.finish(origin.project(mono(1_100)));
}

#[test]
fn clock_jump_splits_the_old_row_before_closing_its_segment() {
    let mut fixture = Fixture::active();
    let elapsed = limits::UTC_DAY + Duration::from_secs(1);
    let now = at(0).advance(elapsed);
    let changed = Timestamp {
        utc: now.utc.checked_add(Duration::from_secs(3)).expect("jump"),
        ..now
    };
    let step = fixture.send(
        changed,
        CaptureEvent::PolicyChanged(PolicyObservation::Refresh),
    );
    assert!(step.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseInterval {
            reason: IntervalEndReason::MidnightSplit,
            ..
        }
    )));
    fixture.finish(changed.advance(Duration::from_millis(1)));
}

#[test]
fn overloaded_clock_samples_keep_the_gap_from_the_last_trusted_observation() {
    let mut fixture = Fixture::active();
    let changed = Timestamp {
        utc: utc(-5_000),
        mono: mono(100),
    };
    let _ = fixture.send(changed, CaptureEvent::EventOverload);
    let _ = fixture.review(
        changed.advance(Duration::from_millis(10)),
        window(1, "recovered"),
    );
    let writes = fixture.finish(changed.advance(Duration::from_millis(20)));
    let gap_duration: Duration = writes
        .iter()
        .filter_map(|write| match write {
            CaptureWrite::RecordGap(gap) => Some(
                gap.range
                    .end
                    .mono
                    .duration_since(gap.range.start.mono)
                    .expect("ordered gap"),
            ),
            _ => None,
        })
        .sum();
    assert_eq!(gap_duration, Duration::from_millis(110));
}

impl Fixture {
    fn utc_ceiling() -> UtcInstant {
        const NANOS_PER_MILLISECOND: i128 = 1_000_000;
        let limit = UtcInstant::new(jiff::Timestamp::MAX);
        let fraction = limit
            .get()
            .as_nanosecond()
            .rem_euclid(NANOS_PER_MILLISECOND);
        limit
            .checked_sub(Duration::from_nanos(
                u64::try_from(fraction).expect("fraction"),
            ))
            .expect("whole millisecond ceiling")
    }
    fn reject_time(&mut self, now: Timestamp, event: CaptureEvent) {
        let before = format!("{:?}", self.core);
        let result = self.core.step(CaptureInput {
            at: now,
            event,
            rules: self.rules.snapshots().load(),
        });
        assert!(
            matches!(result, Err(StepCaptureError::Time { .. })),
            "expected typed rejection: {result:?}"
        );
        assert_eq!(
            format!("{:?}", self.core),
            before,
            "time rejection changed capture state"
        );
    }
}

#[test]
fn suppression_near_utc_limit_uses_only_monotonic_deadlines() {
    enum GrantSource {
        Sample,
        Policy,
    }
    for source in [GrantSource::Sample, GrantSource::Policy] {
        let mut fixture = Fixture::active();
        let until = Fixture::utc_ceiling();
        let mut exceptions = Vec::new();
        match source {
            GrantSource::Sample => exceptions.push(ExceptionGrant {
                kind: IdleException::KeepTiming,
                started_utc: utc(0),
                until_utc: until,
            }),
            GrantSource::Policy => {
                let _ = fixture.send(
                    at(0),
                    CaptureEvent::SetTimedState(TimedState {
                        policy: TimedPolicy::KeepTiming,
                        started: utc(0),
                        until,
                    }),
                );
            }
        }
        let observed = Timestamp {
            utc: utc(500),
            mono: mono(1_000),
        };
        let sample = IdleSample {
            tick: Duration::from_millis(1_000),
            last_input: LastInput::Tick(1_000),
            policy: IdlePolicy::default(),
            exceptions,
        };
        let step = fixture.send(observed, CaptureEvent::Idle(sample));
        assert!(step.writes.iter().all(|write| !matches!(write, CaptureWrite::OpenAvailability(row) if row.reason == AvailabilityReason::Idle)));
        fixture.finish(at(1_500));
    }
}

#[test]
fn persistence_gap_projection_overflow_is_rejected_without_mutation() {
    let mut fixture = Fixture::active();
    fixture.reject_time(
        at(10),
        CaptureEvent::PersistenceGap {
            reason: GapReason::DatabaseError,
            lost_through: Timestamp {
                utc: utc(0),
                mono: mono(u64::MAX / 2),
            },
        },
    );
    fixture.finish(at(20));
}

#[test]
fn old_segment_calendar_limit_is_rejected_without_mutation() {
    let ceiling = Fixture::utc_ceiling();
    let elapsed = limits::UTC_DAY * 3;
    let anchor = Timestamp {
        utc: ceiling.checked_sub(elapsed).expect("anchor"),
        mono: mono(0),
    };
    for reason in [None, Some(StopReason::Locked)] {
        let mut fixture = Fixture::new(anchor);
        let _ = fixture.send(
            anchor,
            CaptureEvent::Session(SessionStatus::Ready(reason.into_iter().collect())),
        );
        if reason.is_none() {
            let _ = fixture.review(anchor, window(1, "near limit"));
        }
        fixture.reject_time(
            Timestamp {
                utc: anchor.utc,
                mono: anchor.mono.advance(elapsed),
            },
            CaptureEvent::ClockChanged(ClockChange::TimeChange),
        );
    }
}

#[test]
fn keep_timing_near_utc_limit_does_not_require_a_two_hour_cap() {
    let until = Fixture::utc_ceiling();
    let now = Timestamp {
        utc: until.checked_sub(Duration::from_secs(30)).expect("now"),
        mono: mono(0),
    };
    let sample = IdleSample {
        tick: Duration::ZERO,
        last_input: LastInput::Tick(0),
        policy: IdlePolicy::default(),
        exceptions: vec![ExceptionGrant {
            kind: IdleException::KeepTiming,
            started_utc: until
                .checked_sub(Duration::from_secs(60))
                .expect("grant start"),
            until_utc: until,
        }],
    };
    let decision = sample.decide(now).expect("representable keep-timing grant");
    assert_eq!(
        decision.status,
        IdleStatus::Suppressed(IdleException::KeepTiming)
    );
    assert_eq!(decision.next_check_mono, mono(30_000));
}

#[test]
fn drifted_shutdown_closes_the_active_segment_without_reopening_or_review() {
    for offset in [-5_000, 5_000] {
        for stop in [None, Some(StopReason::Locked)] {
            let mut fixture = Fixture::active();
            if let Some(reason) = stop {
                let _ = fixture.send(at(10), CaptureEvent::Stop(StopChange::Begin(reason)));
            }
            let step = fixture.send(
                Timestamp {
                    utc: utc(offset),
                    mono: mono(200),
                },
                CaptureEvent::Shutdown,
            );
            assert!(
                !step
                    .writes
                    .iter()
                    .any(|write| matches!(write, CaptureWrite::OpenClockSegment { .. })),
                "shutdown reopened a segment: {step:?}"
            );
            assert!(!step.effects.contains(&CaptureEffect::ReviewForeground));
            assert!(step.writes.iter().any(|write| matches!(write, CaptureWrite::CloseClockSegment { at: end, reason: ClockEndReason::RunEnd, .. } if *end == at(200))));
            assert!(step.writes.iter().any(|write| match write {
                CaptureWrite::CloseInterval {
                    reason: IntervalEndReason::Shutdown,
                    ..
                } => stop.is_none(),
                CaptureWrite::CloseAvailability {
                    reason: AvailabilityEndReason::Shutdown,
                    ..
                } => stop.is_some(),
                _ => false,
            }));
            assert_conservation(&fixture.writes);
        }
    }
}

#[test]
fn idle_evidence_uses_the_segment_mapping_under_negative_drift() {
    let mut fixture = Fixture::active();
    let elapsed = limits::IDLE_THRESHOLD;
    let projected = at(0).advance(elapsed);
    let observed = Timestamp {
        utc: projected
            .utc
            .checked_sub(Duration::from_millis(1_500))
            .expect("drift"),
        ..projected
    };
    let sample = IdleSample {
        tick: elapsed,
        last_input: LastInput::Tick(0),
        policy: IdlePolicy::default(),
        exceptions: Vec::new(),
    };
    let step = fixture.send(observed, CaptureEvent::Idle(sample));
    let record = step
        .writes
        .iter()
        .find_map(|write| match write {
            CaptureWrite::OpenAvailability(row) if row.reason == AvailabilityReason::Idle => {
                row.idle
            }
            _ => None,
        })
        .expect("idle evidence");
    assert_eq!(record.detected, projected);
    assert_eq!(record.last_input, at(0));
    assert_eq!(
        record
            .start
            .utc
            .duration_since(record.last_input.utc)
            .expect("ordered evidence"),
        record.policy.threshold
    );
    fixture.finish(projected.advance(Duration::from_millis(1)));
}

#[test]
fn remaining_submillisecond_inputs_are_rejected_without_mutation() {
    let fractional = UtcInstant::new(jiff::Timestamp::from_nanosecond(1).expect("fraction"));
    let idle = IdleSample {
        tick: Duration::ZERO,
        last_input: LastInput::Tick(0),
        policy: IdlePolicy::default(),
        exceptions: Vec::new(),
    };
    for event in [
        CaptureEvent::SetTimedState(TimedState {
            policy: TimedPolicy::KeepTiming,
            started: fractional,
            until: utc(10),
        }),
        CaptureEvent::SetTimedState(TimedState {
            policy: TimedPolicy::KeepTiming,
            started: utc(0),
            until: fractional,
        }),
        CaptureEvent::RegisterDeadline {
            owner: SchedulerKind::Idle,
            deadline: Deadline::Utc(fractional),
        },
        CaptureEvent::PersistenceGap {
            reason: GapReason::DatabaseError,
            lost_through: Timestamp {
                utc: fractional,
                mono: mono(0),
            },
        },
        CaptureEvent::Idle(IdleSample {
            tick: Duration::from_nanos(1),
            ..idle.clone()
        }),
        CaptureEvent::Idle(IdleSample {
            policy: IdlePolicy {
                threshold: Duration::from_nanos(1),
                ..IdlePolicy::default()
            },
            ..idle
        }),
    ] {
        let mut fixture = Fixture::active();
        fixture.reject_time(at(0), event);
    }
}

#[test]
fn future_keep_timing_near_limit_is_inactive_before_capture_admission_rejects_it() {
    let mut fixture = Fixture::active();
    let until = Fixture::utc_ceiling();
    let started = until
        .checked_sub(Duration::from_secs(60))
        .expect("future start");
    let _ = fixture.send(
        at(0),
        CaptureEvent::SetTimedState(TimedState {
            policy: TimedPolicy::KeepTiming,
            started,
            until,
        }),
    );
    let sample = IdleSample {
        tick: Duration::from_millis(1_000),
        last_input: LastInput::Tick(1_000),
        policy: IdlePolicy {
            threshold: Duration::ZERO,
            ..IdlePolicy::default()
        },
        exceptions: Vec::new(),
    };
    let step = fixture.send(at(1_000), CaptureEvent::Idle(sample.clone()));
    assert!(step.writes.iter().any(|write| matches!(write, CaptureWrite::OpenAvailability(row) if row.reason == AvailabilityReason::Idle)), "future policy must not suppress idle");
    fixture.reject_time(
        Timestamp {
            utc: started,
            mono: mono(2_000),
        },
        CaptureEvent::Idle(sample),
    );
    fixture.finish(at(3_000));
}

#[test]
fn empty_startup_readiness_after_unlock_has_no_write_batch() {
    let mut fixture = Fixture::new(at(0));
    let _ = fixture.send(
        at(10),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    let _ = fixture.send(
        at(20),
        CaptureEvent::Stop(StopChange::End(StopReason::Locked)),
    );
    let ready = fixture.send(
        at(30),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    assert!(ready.writes.is_empty());
    assert!(ready.batch.is_none());
    let _ = fixture.review(at(40), window(1, "ready"));
    fixture.finish(at(50));
}

#[test]
fn shutdown_ignores_a_new_rule_epoch_when_settling_the_active_rows() {
    let mut fixture = Fixture::active();
    fixture.policy(
        &rule(
            "title_hidden",
            "{field='app.exe_name',op='equals',value='app.exe'}",
        ),
        0,
    );
    let step = fixture.send(
        Timestamp {
            utc: utc(-5_000),
            mono: mono(200),
        },
        CaptureEvent::Shutdown,
    );
    assert!(!step.effects.contains(&CaptureEffect::ReviewForeground));
    assert!(
        step.writes
            .iter()
            .all(|write| !matches!(write, CaptureWrite::OpenInterval(_)))
    );
    assert!(step.writes.iter().any(|write| matches!(write, CaptureWrite::CloseInterval { at: end, reason: IntervalEndReason::Shutdown, .. } if *end == at(200))));
    assert_conservation(&fixture.writes);
}

#[test]
fn destroyed_replaced_and_inactive_windows_release_title_bookkeeping() {
    let mut fixture = Fixture::active();
    let _ = fixture.review(at(1), window(1, "changed"));
    assert_eq!(fixture.core.title_history_count(), 1);
    let _ = fixture.send(
        at(2),
        CaptureEvent::DestroyWindow {
            handle: WindowHandle::new(1),
        },
    );
    assert_eq!(fixture.core.title_history_count(), 0);
    assert_eq!(fixture.core.allowed_window_count(), 0);
    let _ = fixture.review(at(3), window(1, "new generation"));
    let _ = fixture.review(at(4), window(1, "changed again"));
    let mut replacement = window(1, "replacement");
    if let Foreground::Window { facts, .. } = &mut replacement {
        facts.process = ProcessId::new(8);
    }
    let _ = fixture.review(at(5), replacement);
    assert_eq!(fixture.core.title_history_count(), 0);
    assert_eq!(fixture.core.allowed_window_count(), 1);
    let _ = fixture.review(at(6), window(2, "initial"));
    let _ = fixture.review(at(7), window(2, "changed"));
    let _ = fixture.review(at(20_000), window(3, "later"));
    assert_eq!(fixture.core.title_history_count(), 0);
}

#[test]
fn many_windows_without_background_destroy_keep_bookkeeping_bounded() {
    let mut fixture = Fixture::active();
    for handle in 2..=u64::try_from(limits::WINDOW_INSTANCE_CAPACITY * 3).expect("test handles") {
        let _ = fixture.review(at(handle * 2), window(handle, "initial"));
        let _ = fixture.review(at(handle * 2 + 1), window(handle, "changed"));
        assert!(fixture.core.retained_windows() <= limits::WINDOW_INSTANCE_CAPACITY);
        assert!(fixture.core.allowed_window_count() <= limits::WINDOW_INSTANCE_CAPACITY);
        assert!(fixture.core.title_history_count() <= limits::WINDOW_INSTANCE_CAPACITY);
    }
    let reviewed = fixture.review(at(10_000), window(1, "returned after eviction"));
    assert!(reviewed.writes.iter().any(|write| matches!(write, CaptureWrite::ObserveWindow { instance, .. } if instance.id != WindowId::from_persisted(1))));
}

#[test]
fn evicted_handles_receive_generations_above_all_previously_issued_generations() {
    let mut instances = WindowInstances::default();
    let Foreground::Window { mut facts, .. } = window(1, "initial") else {
        panic!("window")
    };
    let mut highest = instances.observe(&facts, at(0)).generation;
    for _ in 0..3 {
        instances.retire(instances.live_id(facts.handle).expect("live"));
        highest = instances.observe(&facts, at(0)).generation;
    }
    let first = instances.live_id(facts.handle).expect("live");
    for handle in 2..=u64::try_from(limits::WINDOW_INSTANCE_CAPACITY + 1).expect("test handles") {
        facts.handle = WindowHandle::new(handle);
        let observed = instances.observe(&facts, at(handle));
        highest = highest.max(observed.generation);
    }
    facts.handle = WindowHandle::new(1);
    facts.app = AppIdentity::Exe("c:\\new.exe".into());
    let reused = instances.observe(&facts, at(10_000));
    assert_ne!(reused.id, first);
    assert!(
        reused.generation > highest,
        "generation must survive HWND cache eviction"
    );
}

#[test]
fn cache_eviction_retires_the_old_live_mapping_and_preserves_current_foreground() {
    let mut fixture = Fixture::active();
    let first = fixture
        .writes
        .iter()
        .find_map(|write| match write {
            CaptureWrite::ObserveWindow { instance, .. } => Some(instance.id),
            _ => None,
        })
        .expect("first window");
    for handle in 2..=u64::try_from(limits::WINDOW_INSTANCE_CAPACITY).expect("capacity") {
        let _ = fixture.review(at(0), window(handle, "same timestamp"));
    }
    let _ = fixture.review(at(0), window(1, "current"));
    let step = fixture.review(
        at(0),
        window(
            u64::try_from(limits::WINDOW_INSTANCE_CAPACITY + 1).expect("new handle"),
            "next",
        ),
    );
    let retired = step
        .writes
        .iter()
        .find_map(|write| match write {
            CaptureWrite::RetireWindow { instance, .. } => Some(*instance),
            _ => None,
        })
        .expect("evicted live instance is retired");
    assert_ne!(
        retired, first,
        "current foreground must be protected from eviction"
    );
    let returned = fixture.review(at(0), window(1, "current"));
    assert!(returned.writes.iter().any(|write| matches!(write, CaptureWrite::ObserveWindow { instance, .. } if instance.id == first)));
}

struct DiscardedWindowObservation {
    instance: WindowId,
    at: Timestamp,
}
impl Fixture {
    fn discard_window_observation(&mut self, handle: u64) -> DiscardedWindowObservation {
        let observed = self.hook(at(10), window(handle, "lost observation"));
        let instance = observed
            .writes
            .iter()
            .find_map(|write| match write {
                CaptureWrite::ObserveWindow { instance, .. } => Some(instance.id),
                _ => None,
            })
            .expect("window observation");
        let mut backlog = WriteBacklog::new();
        let batch = observed
            .into_parts(RunId::new(1))
            .batch
            .expect("observed batch");
        let _ = backlog.push(batch, at(10));
        let now = at(10).advance(limits::BACKLOG_RETENTION);
        let loss = backlog.advance(now);
        assert!(!loss.discarded.is_empty());
        for batch in loss.discarded {
            let _ = self.send(now, CaptureEvent::BatchDiscarded(batch));
        }
        let lost_through = loss
            .gaps
            .iter()
            .map(|gap| gap.range.end)
            .max_by_key(|at| at.mono)
            .expect("loss range");
        let _ = self.send(
            now,
            CaptureEvent::PersistenceGap {
                reason: GapReason::WriteQueueOverload,
                lost_through,
            },
        );
        DiscardedWindowObservation { instance, at: now }
    }
}
#[test]
fn discarded_window_observation_is_not_retired_on_destroy() {
    let mut fixture = Fixture::active();
    let lost = fixture.discard_window_observation(2);
    let step = fixture.send(
        lost.at,
        CaptureEvent::DestroyWindow {
            handle: WindowHandle::new(2),
        },
    );
    assert!(!step.writes.iter().any(|write| matches!(write, CaptureWrite::RetireWindow { instance, .. } if *instance == lost.instance)));
}
#[test]
fn discarded_window_observation_is_not_retired_on_cache_eviction() {
    let mut fixture = Fixture::active();
    let lost = fixture.discard_window_observation(2);
    for handle in 3..=u64::try_from(limits::WINDOW_INSTANCE_CAPACITY + 3).expect("test handles") {
        let step = fixture.review(lost.at, window(handle, "healthy observation"));
        assert!(!step.writes.iter().any(|write| matches!(write, CaptureWrite::RetireWindow { instance, .. } if *instance == lost.instance)));
    }
}
#[test]
fn discarded_current_observation_clears_interval_before_further_work() {
    let mut fixture = Fixture::active();
    let observed = fixture.hook(at(10), window(2, "lost observation"));
    let batch = observed.batch.expect("observed batch");
    let discarded = fixture.send(at(20), CaptureEvent::BatchDiscarded(batch));
    assert!(discarded.writes.is_empty());
    assert!(
        fixture.core.foreground_view().is_none(),
        "an unpersisted interval must not remain current"
    );
    let midnight = u64::try_from(limits::UTC_DAY.as_millis()).expect("day");
    let step = fixture.send(
        at(midnight + 1),
        CaptureEvent::ClockChanged(ClockChange::TimeChange),
    );
    assert!(!step.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::OpenInterval(_) | CaptureWrite::CloseInterval { .. }
    )));
}
#[test]
fn refocused_discarded_window_is_observed_before_its_new_interval() {
    let mut fixture = Fixture::active();
    let lost = fixture.discard_window_observation(2);
    let step = fixture.hook(lost.at, window(2, "fresh observation"));
    let observed = step.writes.iter().position(|write| matches!(write, CaptureWrite::ObserveWindow { instance, .. } if instance.id == lost.instance)).expect("observation re-emitted");
    let opened = step.writes.iter().position(|write| matches!(write, CaptureWrite::OpenInterval(OpenInterval { fact: IntervalFact::Window { instance: Some(instance), .. }, .. }) if *instance == lost.instance)).expect("new interval");
    assert!(observed < opened);
}
#[test]
fn discarding_metadata_update_keeps_committed_window_registration() {
    let mut fixture = Fixture::new(at(0));
    let _ = fixture.send(
        at(0),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    let first = fixture.review(at(0), window(2, "committed"));
    let _ = fixture.send(
        at(0),
        CaptureEvent::Committed(first.batch.expect("first observation")),
    );
    let lost = fixture.discard_window_observation(2);
    let step = fixture.send(
        lost.at,
        CaptureEvent::DestroyWindow {
            handle: WindowHandle::new(2),
        },
    );
    assert!(step.writes.iter().any(|write| matches!(write, CaptureWrite::RetireWindow { instance, .. } if *instance == lost.instance)));
}

#[test]
fn same_window_hook_reobserves_a_discarded_instance_before_opening_an_interval() {
    let mut fixture = Fixture::active();
    let observed = fixture.hook(at(10), window(2, "lost observation"));
    let batch = observed.batch.expect("first observation batch");
    let _ = fixture.send(at(20), CaptureEvent::BatchDiscarded(batch));
    let step = fixture.hook(at(21), window(2, "lost observation"));
    let observation = step
        .writes
        .iter()
        .position(|write| matches!(write, CaptureWrite::ObserveWindow { .. }))
        .expect("observation re-emitted");
    let interval = step
        .writes
        .iter()
        .position(|write| matches!(write, CaptureWrite::OpenInterval(_)))
        .expect("new interval");
    assert!(observation < interval);
}
#[test]
fn discarding_later_metadata_preserves_an_earlier_queued_window_observation() {
    let mut fixture = Fixture::active();
    let first = fixture.hook(at(10), window(2, "first observation"));
    let instance = first
        .writes
        .iter()
        .find_map(|write| match write {
            CaptureWrite::ObserveWindow { instance, .. } => Some(instance.id),
            _ => None,
        })
        .expect("first observation");
    let update = fixture.review(at(20), window(2, "updated observation"));
    let _ = fixture.send(
        at(30),
        CaptureEvent::BatchDiscarded(update.batch.expect("metadata batch")),
    );
    let step = fixture.send(
        at(30),
        CaptureEvent::DestroyWindow {
            handle: WindowHandle::new(2),
        },
    );
    assert!(step.writes.iter().any(|write| matches!(write, CaptureWrite::RetireWindow { instance: retired, .. } if *retired == instance)));
}

fn browser_window(handle: u64, family: BrowserFamily, title: &str) -> Foreground {
    let exe = family.exe_name();
    Foreground::Window {
        facts: Box::new(WindowFacts {
            handle: WindowHandle::new(handle),
            process: ProcessId::new(42),
            process_created_utc: Some(utc(0)),
            class: "BrowserWindow".into(),
            app: AppIdentity::Exe(format!("c:\\browsers\\{exe}")),
            metadata_source: MetadataSource::Process,
            exe_name: Some(exe.into()),
            display_name: "Browser".into(),
            title: Title::readable(title),
        }),
        privacy: PrivacyContext::default(),
    }
}

fn browser_stream(id: i64, family: BrowserFamily) -> BrowserStreamRef {
    BrowserStreamRef {
        id: BrowserStreamKey::new(id),
        family,
    }
}

fn focused_tab_snapshot(domain: Option<&str>, tab_title: &str) -> BrowserSnapshot {
    BrowserSnapshot {
        focus: BrowserFocus::Focused,
        window_id: Some(100),
        window_state: Some(BrowserWindowState::Normal),
        tab: Some(BrowserTab {
            id: 7,
            domain: domain.map(str::to_owned),
            title: Title::readable(tab_title),
            audible: BrowserAudible::Silent,
        }),
    }
}

fn web_opens(step: &CaptureStep) -> Vec<&OpenWebInterval> {
    step.writes
        .iter()
        .filter_map(|write| match write {
            CaptureWrite::OpenWebInterval(row) => Some(row),
            _ => None,
        })
        .collect()
}

fn web_closes(step: &CaptureStep) -> Vec<(RowId, Timestamp, WebEndReason)> {
    step.writes
        .iter()
        .filter_map(|write| match write {
            CaptureWrite::CloseWebInterval { id, at, reason } => Some((*id, *at, *reason)),
            _ => None,
        })
        .collect()
}

fn last_checkpoint(step: &CaptureStep) -> Option<&Checkpoint> {
    step.writes.iter().rev().find_map(CaptureWrite::checkpoint)
}

#[test]
fn browser_unlinked_hides_title_then_restores_on_policy_changed_split_after_link() {
    let mut fixture = Fixture::active();
    let chrome = browser_stream(1, BrowserFamily::Chrome);
    let _ = fixture.send(
        at(5),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("other.example"), "Other"),
        },
    );

    let unlinked = fixture.hook(
        at(10),
        browser_window(2, BrowserFamily::Chrome, "Docs - Google Chrome"),
    );
    let unlinked_fields = fields(&unlinked);
    assert_eq!(unlinked_fields.level, CaptureLevel::TitleHidden);
    assert_eq!(unlinked_fields.title, None);
    assert_eq!(unlinked_fields.title_status, TitleStatus::Redacted);
    assert_eq!(
        unlinked_fields.privacy,
        Some(PrivacyExplanation {
            rule_id: "builtin.web_unlinked@1".into(),
            label: Some(PrivacyLabel::Key("privacy.label.title_hidden".into())),
        })
    );
    assert!(web_opens(&unlinked).is_empty());
    assert_eq!(last_checkpoint(&unlinked).expect("checkpoint").web, None);
    assert!(!format!("{unlinked:?}").contains("Docs"));

    // Re-delivering unchanged browser state produces no writes.
    let noop = fixture.send(
        at(15),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("other.example"), "Other"),
        },
    );
    assert!(noop.writes.is_empty());
    assert!(noop.batch.is_none());

    // Matching browser state restores the window title via a policy_changed split and opens a web row.
    let linked = fixture.send(
        at(20),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("docs.example"), "Docs"),
        },
    );
    assert!(linked.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseInterval {
            reason: IntervalEndReason::PolicyChanged,
            ..
        }
    )));
    let opened_fg = interval_opens(&linked);
    assert_eq!(opened_fg.len(), 1);
    assert_eq!(fields(&linked).level, CaptureLevel::Full);
    assert_eq!(
        fields(&linked).title.as_deref(),
        Some("Docs - Google Chrome")
    );
    let opened_web = web_opens(&linked);
    assert_eq!(opened_web.len(), 1);
    assert_eq!(opened_web[0].interval, opened_fg[0].id);
    assert_eq!(opened_web[0].stream, chrome.id);
    assert_eq!(opened_web[0].domain.as_deref(), Some("docs.example"));
    assert_eq!(opened_web[0].tab_title.as_deref(), Some("Docs"));
    assert_eq!(opened_web[0].tab_title_status, TitleStatus::Ok);
    assert_eq!(opened_web[0].web_level, WebLevel::Full);
    assert_eq!(opened_web[0].privacy, None);
    let monitoring = fixture.core.monitoring_input();
    assert_eq!(monitoring.interval, Some(opened_fg[0].id));
    let foreground = monitoring.foreground.expect("retained foreground");
    assert_eq!(foreground.exe_name.as_deref(), Some("chrome.exe"));
    assert_eq!(foreground.display_name, "Browser");
    assert_eq!(foreground.window_class, "BrowserWindow");
    assert_eq!(foreground.title.as_deref(), Some("Docs - Google Chrome"));
    assert_eq!(foreground.domain.as_deref(), Some("docs.example"));
    assert_eq!(foreground.tab_title.as_deref(), Some("Docs"));
    assert!(!format!("{foreground:?}").contains("Docs"));
    let cp = last_checkpoint(&linked).expect("linked checkpoint");
    assert_eq!(cp.interval, Some(opened_fg[0].id));
    assert_eq!(cp.web, Some(opened_web[0].id));

    // Re-delivering identical linked browser state produces no writes.
    let duplicate = fixture.send(
        at(25),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("docs.example"), "Docs"),
        },
    );
    assert!(duplicate.writes.is_empty());
    assert!(duplicate.batch.is_none());

    fixture.finish(at(30));
}

#[test]
fn browser_web_domain_rules_hide_titles_keep_domain_only_and_skip_special_domains() {
    let mut fixture = Fixture::active();
    fixture.policy(
        "format='quartz-rules/1'\n\
         [set]\nkey='user.capture'\nkind='privacy'\nname='Web privacy'\n\
         [[rule]]\nid='bank_hide'\nlabel='Bank'\npreset='title_hidden'\n\
         when=[{field='web.domain',op='domain_suffix',value='bank.example'}]\n\
         [[rule]]\nid='mail_domain_only'\nlabel='Mail'\nweb='domain_only'\n\
         when=[{field='web.domain',op='equals',value='mail.example'}]\n\
         [[rule]]\nid='vault_none'\nlabel='Vault'\nweb='none'\n\
         when=[{field='web.domain',op='equals',value='vault.example'}]\n\
         [[rule]]\nid='any_valid_domain_hidden'\nlabel='Special check'\npreset='title_hidden'\n\
         when=[{field='web.domain',op='equals',value='flagged.example'}]\n",
        0,
    );
    let chrome = browser_stream(1, BrowserFamily::Chrome);

    // `web.domain` hide rule drops both window title and tab title, keeping domain_only.
    let _ = fixture.send(
        at(10),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("portal.bank.example"), "Secret Balance"),
        },
    );
    let bank = fixture.hook(
        at(12),
        browser_window(2, BrowserFamily::Chrome, "Secret Balance - Google Chrome"),
    );
    assert_eq!(fields(&bank).level, CaptureLevel::TitleHidden);
    assert_eq!(fields(&bank).title, None);
    let bank_web = web_opens(&bank);
    assert_eq!(bank_web.len(), 1);
    assert_eq!(bank_web[0].domain.as_deref(), Some("portal.bank.example"));
    assert_eq!(bank_web[0].tab_title, None);
    assert_eq!(bank_web[0].tab_title_status, TitleStatus::Redacted);
    assert_eq!(bank_web[0].web_level, WebLevel::DomainOnly);
    assert!(bank_web[0].privacy.is_some());
    assert!(!format!("{bank:?}").contains("Secret Balance"));
    let foreground = fixture
        .core
        .monitoring_input()
        .foreground
        .expect("retained foreground");
    assert_eq!(foreground.domain.as_deref(), Some("portal.bank.example"));
    assert!(foreground.title.is_none());
    assert!(foreground.tab_title.is_none());

    // Explicit `domain_only` rule keeps domain and drops window and tab titles.
    let _ = fixture.send(
        at(20),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("mail.example"), "Private Mail"),
        },
    );
    let mail = fixture.hook(
        at(22),
        browser_window(2, BrowserFamily::Chrome, "Private Mail - Google Chrome"),
    );
    assert_eq!(fields(&mail).level, CaptureLevel::TitleHidden);
    assert_eq!(fields(&mail).title, None);
    let mail_web = web_opens(&mail);
    assert_eq!(mail_web.len(), 1);
    assert_eq!(mail_web[0].domain.as_deref(), Some("mail.example"));
    assert_eq!(mail_web[0].tab_title, None);
    assert_eq!(mail_web[0].tab_title_status, TitleStatus::Redacted);
    assert_eq!(mail_web[0].web_level, WebLevel::DomainOnly);

    // `web = 'none'` emits no web row.
    let _ = fixture.send(
        at(30),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("vault.example"), "Vault"),
        },
    );
    let vault = fixture.hook(
        at(32),
        browser_window(2, BrowserFamily::Chrome, "Vault - Google Chrome"),
    );
    assert!(web_opens(&vault).is_empty());
    assert_eq!(last_checkpoint(&vault).expect("checkpoint").web, None);

    // `(internal)` and `(local-file)` leave `web.domain` unset for rule matching.
    fixture.policy(
        "format='quartz-rules/1'\n\
         [set]\nkey='user.capture'\nkind='privacy'\nname='Regex domain'\n\
         [[rule]]\nid='match_any_domain'\nlabel='Any domain'\npreset='title_hidden'\n\
         when=[{field='web.domain',op='regex',value='.+'}]\n",
        1,
    );
    for (time, marker, title) in [
        (40, "(internal)", "Settings"),
        (50, "(local-file)", "notes.html"),
    ] {
        let _ = fixture.send(
            at(time),
            CaptureEvent::BrowserState {
                stream: chrome,
                snapshot: focused_tab_snapshot(Some(marker), title),
            },
        );
        let step = fixture.hook(
            at(time + 2),
            browser_window(
                2,
                BrowserFamily::Chrome,
                &format!("{title} - Google Chrome"),
            ),
        );
        assert_eq!(fields(&step).level, CaptureLevel::Full);
        let opened = web_opens(&step);
        assert_eq!(opened.len(), 1);
        assert_eq!(opened[0].domain.as_deref(), Some(marker));
        assert_eq!(opened[0].tab_title.as_deref(), Some(title));
        assert_eq!(opened[0].web_level, WebLevel::Full);
    }

    fixture.finish(at(60));
}

#[test]
fn browser_private_window_and_excluded_app_emit_no_web_row_and_never_leak_titles() {
    let mut fixture = Fixture::active();
    let chrome = browser_stream(1, BrowserFamily::Chrome);
    let _ = fixture.send(
        at(10),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("private.example"), "Incognito Secret"),
        },
    );

    let mut private_win =
        browser_window(2, BrowserFamily::Chrome, "Incognito Secret - Google Chrome");
    if let Foreground::Window { privacy, .. } = &mut private_win {
        privacy.private_window = SystemSignal::Present;
    }
    let step = fixture.hook(at(12), private_win);
    assert_eq!(fields(&step).level, CaptureLevel::TitleHidden);
    assert_eq!(fields(&step).title, None);
    assert_eq!(
        fields(&step).privacy.as_ref().map(|p| p.rule_id.as_str()),
        Some("builtin.browser_private@1")
    );
    assert!(web_opens(&step).is_empty());
    assert_eq!(last_checkpoint(&step).expect("checkpoint").web, None);
    assert!(!format!("{step:?}").contains("Incognito Secret"));

    // Subsequent browser state cannot lift the sticky private_window floor.
    let later = fixture.send(
        at(15),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("public.example"), "Incognito Secret"),
        },
    );
    assert!(later.writes.is_empty());

    // Excluded browser app emits no web row and drops title.
    fixture.policy(
        &rule(
            "excluded",
            "{field='app.exe_name',op='equals',value='chrome.exe'}",
        ),
        0,
    );
    let _ = fixture.send(
        at(20),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("docs.example"), "Excluded Secret"),
        },
    );
    let excluded = fixture.hook(
        at(22),
        browser_window(3, BrowserFamily::Chrome, "Excluded Secret - Google Chrome"),
    );
    assert_eq!(fields(&excluded).level, CaptureLevel::Excluded);
    assert_eq!(fields(&excluded).title, None);
    assert!(web_opens(&excluded).is_empty());
    assert!(!format!("{excluded:?}").contains("Excluded Secret"));

    fixture.finish(at(30));
}

#[test]
fn browser_web_row_closes_with_foreground_on_midnight_segment_stream_close_and_shutdown() {
    let before_midnight = 86_400_000 - 1_000;
    let mut fixture = Fixture::new(at(before_midnight));
    let _ = fixture.send(
        at(before_midnight),
        CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
    );
    let chrome = browser_stream(1, BrowserFamily::Chrome);
    let _ = fixture.send(
        at(before_midnight),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("docs.example"), "Docs"),
        },
    );
    let opened = fixture.review(
        at(before_midnight),
        browser_window(2, BrowserFamily::Chrome, "Docs - Google Chrome"),
    );
    let first_web_id = web_opens(&opened)[0].id;

    // Midnight split closes the old web row and opens a new one for the next UTC day piece.
    let after_midnight = 86_400_000 + 500;
    let split = fixture.send(at(after_midnight), CaptureEvent::Wake);
    let split_closes = web_closes(&split);
    assert_eq!(
        split_closes,
        vec![(first_web_id, at(86_400_000), WebEndReason::ForegroundEnd)]
    );
    let split_opens = web_opens(&split);
    assert_eq!(split_opens.len(), 1);
    assert_eq!(split_opens[0].start, at(86_400_000));
    let second_web_id = split_opens[0].id;
    assert_eq!(
        last_checkpoint(&split).expect("split checkpoint").web,
        Some(second_web_id)
    );

    // Clock segment split closes the web row so it never crosses segments.
    let resumed = fixture.send(
        at(after_midnight + 500),
        CaptureEvent::ClockChanged(ClockChange::Resume),
    );
    assert_eq!(
        web_closes(&resumed),
        vec![(
            second_web_id,
            at(after_midnight + 500),
            WebEndReason::ForegroundEnd
        )]
    );
    assert_eq!(
        last_checkpoint(&resumed).expect("resume checkpoint").web,
        None
    );

    // Re-open after resume, then close the browser stream -> Disconnected.
    let reopened = fixture.review(
        at(after_midnight + 1_000),
        browser_window(2, BrowserFamily::Chrome, "Docs - Google Chrome"),
    );
    let third_web_id = web_opens(&reopened)[0].id;
    let disconnected = fixture.send(
        at(after_midnight + 1_500),
        CaptureEvent::BrowserStreamClosed { stream: chrome },
    );
    assert_eq!(
        web_closes(&disconnected),
        vec![(
            third_web_id,
            at(after_midnight + 1_500),
            WebEndReason::Disconnected
        )]
    );
    assert!(disconnected.writes.iter().any(|write| matches!(
        write,
        CaptureWrite::CloseInterval {
            reason: IntervalEndReason::PolicyChanged,
            ..
        }
    )));
    assert_eq!(
        last_checkpoint(&disconnected)
            .expect("disconnect checkpoint")
            .web,
        None
    );

    // Reconnect stream and shut down -> Shutdown.
    let reconnected = fixture.send(
        at(after_midnight + 2_000),
        CaptureEvent::BrowserState {
            stream: chrome,
            snapshot: focused_tab_snapshot(Some("docs.example"), "Docs"),
        },
    );
    let fourth_web_id = web_opens(&reconnected)[0].id;
    let shutdown = fixture.send(at(after_midnight + 2_500), CaptureEvent::Shutdown);
    assert_eq!(
        web_closes(&shutdown),
        vec![(
            fourth_web_id,
            at(after_midnight + 2_500),
            WebEndReason::Shutdown
        )]
    );
    assert_conservation(&fixture.writes);
}

#[test]
fn browser_linking_handles_edge_zero_width_chinese_emoji_ambiguity_and_no_stream_offline() {
    let mut fixture = Fixture::active();
    let edge_one = browser_stream(10, BrowserFamily::Edge);
    let edge_two = browser_stream(11, BrowserFamily::Edge);
    let tab_title = "项目规划 🚀 讨论";
    let snap = focused_tab_snapshot(Some("secret-docs.example"), tab_title);

    let _ = fixture.send(
        at(10),
        CaptureEvent::BrowserState {
            stream: edge_one,
            snapshot: snap.clone(),
        },
    );
    let linked = fixture.hook(
        at(12),
        browser_window(
            2,
            BrowserFamily::Edge,
            "项目规划 🚀 讨论 - Work - Microsoft\u{200b} Edge",
        ),
    );
    let opened = web_opens(&linked);
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].stream, edge_one.id);
    assert_eq!(opened[0].domain.as_deref(), Some("secret-docs.example"));
    assert_eq!(opened[0].tab_title.as_deref(), Some(tab_title));
    assert_eq!(opened[0].web_level, WebLevel::Full);
    // OpenWebInterval Debug must redact domain and tab title.
    let web_debug = format!("{:?}", opened[0]);
    assert!(!web_debug.contains("secret-docs.example"));
    assert!(!web_debug.contains("项目规划"));
    assert!(!web_debug.contains("🚀"));

    // Adding a second focused Edge stream with the same title makes linking ambiguous.
    let ambiguous = fixture.send(
        at(20),
        CaptureEvent::BrowserState {
            stream: edge_two,
            snapshot: snap,
        },
    );
    assert_eq!(
        web_closes(&ambiguous),
        vec![(opened[0].id, at(20), WebEndReason::BrowserState)]
    );
    assert_eq!(fields(&ambiguous).level, CaptureLevel::TitleHidden);
    assert_eq!(
        fields(&ambiguous)
            .privacy
            .as_ref()
            .map(|p| p.rule_id.as_str()),
        Some("builtin.web_unlinked@1")
    );
    assert_eq!(last_checkpoint(&ambiguous).expect("checkpoint").web, None);

    // Firefox has no connected stream -> keeps existing Offline behaviour.
    let firefox_allowed = fixture.hook(
        at(30),
        browser_window(
            3,
            BrowserFamily::Firefox,
            "Open Docs \u{2014} Mozilla Firefox",
        ),
    );
    assert_eq!(fields(&firefox_allowed).level, CaptureLevel::Full);
    assert_eq!(
        fields(&firefox_allowed).title.as_deref(),
        Some("Open Docs \u{2014} Mozilla Firefox")
    );
    assert!(web_opens(&firefox_allowed).is_empty());

    // With a web privacy rule, no-stream Firefox discards its title via Offline rule.
    fixture.policy(
        &rule(
            "title_hidden",
            "{field='web.domain',op='domain_suffix',value='bank.example'}",
        ),
        0,
    );
    let firefox_hidden = fixture.hook(
        at(40),
        browser_window(
            3,
            BrowserFamily::Firefox,
            "Offline Secret \u{2014} Mozilla Firefox",
        ),
    );
    assert_eq!(fields(&firefox_hidden).level, CaptureLevel::TitleHidden);
    assert_eq!(fields(&firefox_hidden).title, None);
    assert_eq!(
        fields(&firefox_hidden)
            .privacy
            .as_ref()
            .map(|p| p.rule_id.as_str()),
        Some("builtin.web_context_unknown@1")
    );
    assert!(!format!("{firefox_hidden:?}").contains("Offline Secret"));

    fixture.finish(at(50));
}

#[test]
fn backlog_coalesces_checkpoints_only_when_web_target_matches() {
    let mut backlog = WriteBacklog::new();
    let base = Checkpoint {
        run: RunId::new(1),
        segment: ids::IdAllocator::test_segmentid(1),
        interval: Some(ids::IdAllocator::test_rowid(1)),
        web: Some(ids::IdAllocator::test_rowid(2)),
        availability: vec![],
        at: at(10_000),
        commit_by_mono: mono(11_000),
    };
    let mut first = batch(1, 0, 10_000, 0);
    first.writes.push(CaptureWrite::Checkpoint(base.clone()));
    let _ = backlog.push(first, at(10_000));

    let mut same_target = batch(2, 10_000, 10_100, 0);
    same_target
        .writes
        .push(CaptureWrite::Checkpoint(Checkpoint {
            at: at(10_100),
            commit_by_mono: mono(11_100),
            ..base.clone()
        }));
    let coalesced = backlog.push(same_target, at(10_100));
    assert_eq!(coalesced.coalesced, vec![ids::IdAllocator::test_batchid(1)]);

    let mut different_web = batch(3, 10_100, 10_200, 0);
    different_web
        .writes
        .push(CaptureWrite::Checkpoint(Checkpoint {
            web: None,
            at: at(10_200),
            commit_by_mono: mono(11_200),
            ..base
        }));
    let distinct = backlog.push(different_web, at(10_200));
    assert!(distinct.coalesced.is_empty());
}

#[test]
fn monitoring_input_retains_only_privacy_filtered_fields_and_committed_sequence_requirement() {
    let mut fixture = Fixture::active();
    fixture.policy(
        &rule(
            "title_hidden",
            "{field='app.exe_name',op='equals',value='app.exe'}",
        ),
        0,
    );
    let step = fixture.hook(at(10), window(1, "PRIVATE TITLE"));
    let input = fixture.core.monitoring_input();
    assert!(input.trusted);
    assert!(input.interval.is_some());
    assert!(input.foreground.expect("foreground").title.is_none());
    assert_eq!(input.required_batch, step.batch.expect("batch").get());
    fixture.policy(
        &rule(
            "excluded",
            "{field='app.exe_name',op='equals',value='app.exe'}",
        ),
        1,
    );
    let _ = fixture.hook(at(20), window(1, "PRIVATE TITLE"));
    let excluded = fixture.core.monitoring_input();
    assert!(!excluded.trusted);
    assert!(excluded.foreground.is_none());
    assert!(excluded.interval.is_none());
    assert!(!format!("{excluded:?}").contains("PRIVATE TITLE"));
}

#[test]
fn discarded_browser_observation_requires_review_before_reopening_linked_intervals() {
    let mut fixture = Fixture::active();
    let stream = browser_stream(1, BrowserFamily::Chrome);
    let _ = fixture.send(
        at(5),
        CaptureEvent::BrowserState {
            stream,
            snapshot: focused_tab_snapshot(Some("private.example"), "Private document"),
        },
    );
    let observed = fixture.hook(
        at(10),
        browser_window(2, BrowserFamily::Chrome, "Private document - Google Chrome"),
    );
    let lost_web = web_opens(&observed)
        .first()
        .expect("linked web interval")
        .id;
    let monitoring = fixture.core.monitoring_input();
    let debug = format!("{monitoring:?} {:?}", monitoring.foreground);
    assert!(!debug.contains("Private document"));
    assert!(!debug.contains("private.example"));

    let discarded = fixture.send(
        at(20),
        CaptureEvent::BatchDiscarded(observed.batch.expect("observation batch")),
    );
    assert!(discarded.writes.is_empty());
    let monitoring = fixture.core.monitoring_input();
    assert!(monitoring.interval.is_none());
    assert!(monitoring.foreground.is_none());

    let browser_update = fixture.send(
        at(25),
        CaptureEvent::BrowserState {
            stream,
            snapshot: focused_tab_snapshot(Some("private.example"), "Private document"),
        },
    );
    assert!(browser_update.writes.is_empty());

    let reviewed = fixture.review(
        at(30),
        browser_window(2, BrowserFamily::Chrome, "Private document - Google Chrome"),
    );
    let reopened_web = web_opens(&reviewed)
        .first()
        .expect("reviewed web interval")
        .id;
    assert_ne!(reopened_web, lost_web);
    assert!(web_closes(&reviewed).is_empty());
    let observation = reviewed
        .writes
        .iter()
        .position(|write| matches!(write, CaptureWrite::ObserveWindow { .. }))
        .expect("window registration is re-emitted");
    let foreground = reviewed
        .writes
        .iter()
        .position(|write| matches!(write, CaptureWrite::OpenInterval(_)))
        .expect("foreground interval is reopened");
    let web = reviewed
        .writes
        .iter()
        .position(|write| matches!(write, CaptureWrite::OpenWebInterval(_)))
        .expect("web interval is reopened");
    assert!(observation < foreground && foreground < web);
    assert_eq!(
        last_checkpoint(&reviewed).expect("checkpoint").web,
        Some(reopened_web)
    );
    let monitoring = fixture.core.monitoring_input();
    assert_eq!(
        monitoring.required_batch,
        reviewed.batch.expect("review batch").get()
    );
    assert_eq!(
        monitoring
            .foreground
            .expect("retained foreground")
            .domain
            .as_deref(),
        Some("private.example")
    );

    let shutdown = fixture.send(at(40), CaptureEvent::Shutdown);
    assert_eq!(
        web_closes(&shutdown),
        vec![(reopened_web, at(40), WebEndReason::Shutdown)]
    );
}

#[test]
fn captured_fields_debug_redacts_capture_text() {
    let title = "Private document 私密 https://title.example/private";
    let label = "Private label https://label.example/private";
    for retained in [Some(title.to_owned()), Some(String::new()), None] {
        let fields = CapturedFields {
            level: CaptureLevel::Full,
            title: retained.clone(),
            title_status: TitleStatus::Ok,
            privacy: Some(PrivacyExplanation {
                rule_id: "user.capture/hide@1".into(),
                label: Some(PrivacyLabel::Text(label.into())),
            }),
            web: crate::rules::WebAction::Full,
        };
        for debug in [format!("{fields:?}"), format!("{fields:#?}")] {
            for secret in [
                "Private document",
                "私密",
                "title.example",
                "Private label",
                "label.example",
                "https://",
            ] {
                assert!(
                    !debug.contains(secret),
                    "CapturedFields Debug leaked fixture marker {secret}"
                );
            }
        }
        let debug = format!("{fields:?}");
        assert!(debug.contains(&format!(
            "title_len: {:?}",
            retained.as_ref().map(String::len)
        )));
        assert!(debug.contains(&format!("text_len: {}", label.len())));
        assert!(debug.contains("level: Full"));
        assert!(debug.contains("title_status: Ok"));
        assert!(debug.contains("user.capture/hide@1"));
        assert_eq!(
            fields.title, retained,
            "debug formatting preserves captured fields"
        );
    }
    let builtin = PrivacyLabel::Key("privacy.label.title_hidden".into());
    assert!(format!("{builtin:?}").contains("privacy.label.title_hidden"));
}

#[test]
fn capture_core_debug_redacts_capture_text() {
    let mut fixture = Fixture::active();
    let tab_title = "Private tab https://tab.example/private";
    let window_title =
        format!("{tab_title} - Private window https://window.example/private - Google Chrome");
    let host = "retained-host.example";
    let user_label = "Private rule https://rule-label.example/private";
    let stream = browser_stream(1, BrowserFamily::Chrome);
    let _ = fixture.send(
        at(5),
        CaptureEvent::BrowserState {
            stream,
            snapshot: focused_tab_snapshot(Some(host), tab_title),
        },
    );
    let _ = fixture.send(
        at(6),
        CaptureEvent::BrowserState {
            stream: browser_stream(2, BrowserFamily::Firefox),
            snapshot: focused_tab_snapshot(
                Some("background-host.example"),
                "Private background https://background.example/private",
            ),
        },
    );
    let observed = fixture.hook(
        at(10),
        browser_window(2, BrowserFamily::Chrome, &window_title),
    );
    assert_eq!(
        fields(&observed).title.as_deref(),
        Some(window_title.as_str())
    );
    assert_eq!(
        web_opens(&observed)
            .first()
            .expect("linked web interval")
            .domain
            .as_deref(),
        Some(host)
    );
    let assert_redacted = |core: &CaptureCore| {
        for debug in [format!("{core:?}"), format!("{core:#?}")] {
            for secret in [
                "Private tab",
                "Private window",
                "Private background",
                "Private rule",
                "tab.example",
                "window.example",
                "background.example",
                "rule-label.example",
                host,
                "background-host.example",
                "https://",
            ] {
                assert!(
                    !debug.contains(secret),
                    "CaptureCore Debug leaked fixture marker {secret}"
                );
            }
        }
    };
    assert_redacted(&fixture.core);

    let policy = rule(
        "title_hidden",
        "{field='app.exe_name',op='equals',value='chrome.exe'}",
    )
    .replace("label='Sensitive'", &format!("label='{user_label}'"));
    fixture.policy(&policy, 0);
    let hidden = fixture.hook(
        at(20),
        browser_window(2, BrowserFamily::Chrome, &window_title),
    );
    assert!(fields(&hidden).title.is_none());
    assert_eq!(
        fields(&hidden)
            .privacy
            .as_ref()
            .and_then(|privacy| privacy.label.as_ref()),
        Some(&PrivacyLabel::Text(user_label.into()))
    );
    assert_redacted(&fixture.core);

    let _ = fixture.send(
        at(30),
        CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
    );
    assert_redacted(&fixture.core);
    fixture.finish(at(40));
}
