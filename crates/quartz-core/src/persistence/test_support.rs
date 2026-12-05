//! Capture fixture backed by the process persistence queue.
use crate::persistence::{CheckpointCollection, Persistence};
use quartz_data::DataDirectory;
use quartz_data::store::capture::test_support::{at, foreground, metadata};
use quartz_data::store::capture::*;
use quartz_data::store::{
    Store,
    test_support::{IntervalsRow, WebIntervalsRow},
};
use quartz_domain::capture::*;
use quartz_domain::rules::registry::{RegistryState, RuleRegistry};
use std::{collections::BTreeSet, sync::Arc};
/// Capture state driven through the production persistence queue.
pub struct CaptureFixture {
    pub _directory: tempfile::TempDir,
    pub store: Store,
    pub(crate) shell: Persistence,
    pub core: CaptureCore,
    pub rules: Arc<quartz_domain::rules::registry::RuleSnapshot>,
}
impl CaptureFixture {
    pub fn new(start: Timestamp) -> Self {
        let directory = tempfile::tempdir().expect("temp database");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("open database");
        let opened = Persistence::open(&mut store, metadata()).expect("initial recovery");
        assert_eq!(opened.startup.next_run, RunId::new(1));
        let mut shell = opened.persistence;
        let StartedCapture { core, step } = CaptureCore::start(RunId::new(1), start).expect("core");
        let result = shell.accept(step.into_parts(RunId::new(1)), start);
        assert!(result.feedback.is_empty());
        let initial = shell.flush(&mut store, start, CheckpointCollection::Skip);
        assert!(initial.failure().is_none());
        let rules = RuleRegistry::from_state(RegistryState::default())
            .expect("rules")
            .snapshots()
            .load();
        let mut fixture = Self {
            _directory: directory,
            store,
            shell,
            core,
            rules,
        };
        for feedback in initial.feedback {
            let _ = fixture.step(start, feedback);
        }
        fixture
    }
    pub fn step(&mut self, now: Timestamp, event: CaptureEvent) -> CaptureParts {
        self.core
            .step(CaptureInput {
                at: now,
                rules: self.rules.clone(),
                event,
            })
            .expect("scripted event")
            .into_parts(RunId::new(1))
    }
    pub fn persist(&mut self, now: Timestamp, event: CaptureEvent) {
        let parts = self.step(now, event);
        let accepted = self.shell.accept(parts, now);
        assert!(accepted.feedback.is_empty());
        let result = self
            .shell
            .flush(&mut self.store, now, CheckpointCollection::Skip);
        assert!(result.failure().is_none(), "{:?}", result.failure());
        for feedback in result.feedback {
            let _ = self.step(now, feedback);
        }
    }
    pub fn discard_window_observation(&mut self, handle: u64) -> Timestamp {
        let parts = self.step(at(10), foreground(handle, "discarded observation"));
        assert!(self.shell.accept(parts, at(10)).feedback.is_empty());
        let now = at(10)
            .checked_advance(limits::BACKLOG_RETENTION)
            .expect("retention");
        let expired = self
            .shell
            .flush(&mut self.store, now, CheckpointCollection::Skip);
        assert!(expired.failure().is_none());
        assert!(
            expired
                .feedback
                .iter()
                .any(|event| matches!(event, CaptureEvent::PersistenceGap { .. }))
        );
        for feedback in expired.feedback {
            let parts = self.step(now, feedback);
            assert!(self.shell.accept(parts, now).feedback.is_empty());
        }
        now
    }
    pub fn hide_web_field(&mut self, field: quartz_domain::rules::Field) {
        use quartz_domain::rules::registry::RegistryCommand;
        let mut registry = RuleRegistry::from_state(RegistryState::default()).expect("rules");
        let field = field.as_str();
        let decision = registry.decide(RegistryCommand::Apply {
            key: "user.capture".parse().expect("rule set key"),
            file: "capture-test.toml".into(),
            text: format!("format='quartz-rules/1'\n[set]\nkey='user.capture'\nkind='privacy'\nname='Privacy tests'\n[[rule]]\nid='hide'\nlabel='Sensitive'\npreset='title_hidden'\nwhen=[{{field='{field}',op='equals',value='secret.example'}}]\n"),
            base_version: 0,
        }).into_parts();
        decision.reply.expect("valid privacy rule");
        registry
            .committed(decision.outcome.expect("rule commit token"))
            .expect("install privacy rule");
        self.rules = registry.snapshots().load();
        assert!(self.rules.privacy().requires_web_privacy());
    }
    pub fn ready(&mut self, now: Timestamp) {
        self.persist(
            now,
            CaptureEvent::Session(SessionStatus::Ready(BTreeSet::new())),
        );
        self.persist(now, foreground(1, "first"));
    }
    pub fn recovered_foreground(&mut self) -> IntervalFact {
        let mut keys = CaptureKeys::default();
        let metadata = metadata();
        let mut runs = self
            .store
            .capture(&mut keys, &metadata)
            .load_recoverable()
            .expect("load persisted intervals");
        assert_eq!(runs.len(), 1, "one recoverable run");
        let mut run = runs.pop().expect("recoverable run");
        assert_eq!(run.intervals.len(), 1, "one open foreground interval");
        run.intervals.pop().expect("open interval").row.fact
    }
    pub fn intervals(&mut self) -> Vec<IntervalsRow> {
        quartz_data::store::test_support::capture::intervals(&mut self.store)
            .expect("interval rows")
    }
    pub fn web_intervals(&mut self) -> Vec<WebIntervalsRow> {
        quartz_data::store::test_support::capture::web_intervals(&mut self.store)
            .expect("web interval rows")
    }
}
impl CaptureFixture {
    pub fn into_directory(self) -> tempfile::TempDir {
        self._directory
    }
}

impl std::fmt::Debug for CaptureFixture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaptureFixture").finish_non_exhaustive()
    }
}
