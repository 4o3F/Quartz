use super::{CaptureBarrier, CaptureFactKind, Error, MonitorTaskRef, Snapshot};
use crate::{
    core::app::deadlines::{
        AppDeadlines, DeadlineGeneration, DeadlineKey, DeadlineOccurrence, ProtocolDeadline,
        SelfregPurpose,
    },
    store::Store,
};
use quartz_domain::selfreg::{
    ctdp::{self, MonitorCondition},
    signal::{ObjectId, RequestId, UtcMillis},
};
use quartz_domain::{
    capture::{
        AdvanceTimeError, AvailabilityReason, Deadline, MonitoringForeground, MonitoringInput,
        MonoInstant, RowId, StopReason, Timestamp,
    },
    categories::{CategoryTendency, CategoryUuid, IncludeArchivedCategories},
    rules::{
        CompiledRules, Field, FieldSnapshot, PrecedentCaps, PrecedentUsage,
        registry::{PrecedentBinding, RuleSnapshot},
    },
    text::NfcText,
};
use quartz_protocol::selfreg::ChainId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Scope {
    object: ObjectId,
    session: RequestId,
    generation: u64,
}
#[derive(Debug, Clone)]
struct Task {
    scope: Scope,
    object_id: ChainId,
    settings: ctdp::MonitorSettings,
    started: UtcMillis,
}
#[derive(Clone)]
pub struct Plan {
    pub version: i64,
    rules: Arc<RuleSnapshot>,
    metadata_version: i64,
    categories: BTreeMap<CategoryUuid, CategoryTendency>,
    tasks: Vec<Task>,
    #[cfg(any(test, feature = "test-support"))]
    pub sessions: BTreeMap<Scope, Option<RequestId>>,
    #[cfg(not(any(test, feature = "test-support")))]
    sessions: BTreeMap<Scope, Option<RequestId>>,
}
impl std::fmt::Debug for Plan {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MonitorPlan")
            .field("version", &self.version)
            .field("tasks", &self.tasks.len())
            .finish_non_exhaustive()
    }
}
impl Plan {
    pub fn build(
        store: &mut Store,
        snapshot: &Snapshot,
        rules: Arc<RuleSnapshot>,
    ) -> Result<Self, Error> {
        let mut plan = Self {
            version: snapshot.last_event_id,
            rules,
            metadata_version: 0,
            categories: BTreeMap::new(),
            tasks: Vec::new(),
            sessions: BTreeMap::new(),
        };
        for (object, chain) in snapshot.ctdp.chains() {
            if !snapshot.operable(object) {
                continue;
            }
            if chain.definition.observability != ctdp::Observability::OnComputer {
                continue;
            }
            let (session, running) = match &chain.phase {
                ctdp::ChainPhase::Running(session) => (session, true),
                ctdp::ChainPhase::AwaitingJudgment(session) => (session, false),
                ctdp::ChainPhase::Ready => continue,
            };
            let object_id = store.selfreg().chain_id(object)?;
            let report = store
                .selfreg()
                .last_suspected_report(object_id, &session.request_uuid)?;
            let scope = Scope {
                object: object.clone(),
                session: session.request_uuid.clone(),
                generation: chain.generation,
            };
            plan.sessions.insert(scope.clone(), report);
            if running {
                plan.tasks.push(Task {
                    scope,
                    object_id,
                    settings: chain.definition.monitor.clone(),
                    started: session.started_at,
                });
            }
        }
        if !plan.tasks.is_empty() {
            let listing = store
                .category_listing(IncludeArchivedCategories::Include)
                .map_err(|source| Error::MonitorCategories { source })?;
            plan.metadata_version = listing.metadata_version;
            plan.categories = listing
                .entities
                .into_iter()
                .map(|entity| (entity.uuid, entity.values.tendency))
                .collect();
        }
        Ok(plan)
    }
    pub fn is_active(&self) -> bool {
        !self.tasks.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Due {
    pub task: MonitorTaskRef,
    pub run: u64,
    pub sequence: u64,
    pub kind: CaptureFactKind,
    pub first: u64,
    pub last: u64,
    pub at: UtcMillis,
    pub request_uuid: RequestId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
enum Reason {
    Distraction,
    Locked,
    Away,
}
#[derive(Debug, Clone)]
struct Pending {
    reason: Reason,
    due: MonoInstant,
    first: RowId,
    last: RowId,
    kind: CaptureFactKind,
    at: UtcMillis,
    request: RequestId,
}
#[derive(Debug, Clone)]
enum Episode {
    Clear,
    Pending(Pending),
    Submitted(RequestId),
    Reported,
}
#[derive(Debug, Clone)]
struct Entry {
    seen: Option<RequestId>,
    episode: Episode,
    usage: BTreeMap<String, RuleUsage>,
    observed: Option<MonoInstant>,
    exhausted: Option<MonoInstant>,
}
#[derive(Debug, Clone)]
struct RuleUsage {
    caps: PrecedentCaps,
    usage: PrecedentUsage,
    matching: bool,
}
impl Entry {
    fn allowance(
        &mut self,
        rules: Option<&CompiledRules>,
        fields: Option<&FieldSnapshot>,
        now: MonoInstant,
    ) -> Option<u64> {
        let elapsed = self
            .observed
            .map_or(0, |at| now.get().saturating_sub(at.get()));
        let prior_budget = self
            .usage
            .values()
            .filter(|u| u.matching)
            .map(|u| u.usage.remaining(u.caps))
            .max();
        let exhausted = prior_budget
            .filter(|budget| *budget > 0 && *budget <= elapsed)
            .and_then(|budget| {
                self.observed
                    .map(|at| MonoInstant::from_millis(at.get().saturating_add(budget)))
            });
        for value in self.usage.values_mut().filter(|u| u.matching) {
            value.usage.consume(value.caps, elapsed);
        }
        let mut matched = BTreeMap::new();
        if let (Some(rules), Some(fields)) = (rules, fields) {
            matched.extend(rules.matching_precedents(fields));
        }
        for (key, value) in &mut self.usage {
            value.matching = matched.contains_key(key);
            if !value.matching {
                value.usage.interrupt();
            }
        }
        for (key, caps) in matched {
            let value = self.usage.entry(key).or_insert_with(|| RuleUsage {
                caps,
                usage: PrecedentUsage::default(),
                matching: true,
            });
            value.matching = true;
        }
        let budget = self
            .usage
            .values()
            .filter(|u| u.matching)
            .map(|u| u.usage.remaining(u.caps))
            .max();
        self.exhausted = if budget == Some(0) {
            self.exhausted.or(exhausted).or(Some(now))
        } else {
            None
        };
        self.observed = Some(now);
        budget
    }
}
#[derive(Debug)]
pub(crate) struct Monitor {
    plan: Plan,
    entries: BTreeMap<Scope, Entry>,
}
impl Monitor {
    pub(in crate::core::app) fn new(plan: Plan, deadlines: &mut AppDeadlines) -> Self {
        let mut monitor = Self {
            plan: plan.clone(),
            entries: BTreeMap::new(),
        };
        monitor.configure(plan, deadlines);
        monitor
    }
    pub fn is_active(&self) -> bool {
        self.plan.is_active()
    }
    pub(in crate::core::app) fn configure(&mut self, plan: Plan, deadlines: &mut AppDeadlines) {
        let revision_changed = self.plan.rules.epoch() != plan.rules.epoch()
            || self.plan.metadata_version != plan.metadata_version;
        let active: BTreeSet<_> = plan.tasks.iter().map(|task| task.scope.clone()).collect();
        for task in &self.plan.tasks {
            if !active.contains(&task.scope) {
                deadlines.cancel(key(task));
            }
        }
        self.entries
            .retain(|scope, _| plan.sessions.contains_key(scope));
        for (scope, report) in &plan.sessions {
            let entry = self.entries.entry(scope.clone()).or_insert_with(|| Entry {
                seen: report.clone(),
                usage: BTreeMap::new(),
                observed: None,
                exhausted: None,
                episode: if report.is_some() {
                    Episode::Reported
                } else {
                    Episode::Clear
                },
            });
            if entry.seen != *report {
                entry.seen = report.clone();
                entry.episode = Episode::Reported;
            } else if revision_changed
                && matches!(&entry.episode, Episode::Submitted(request) if report.as_ref() != Some(request))
            {
                entry.episode = Episode::Clear;
            }
        }
        self.plan = plan;
    }
    pub(in crate::core::app) fn stop(self, deadlines: &mut AppDeadlines) {
        for task in &self.plan.tasks {
            deadlines.cancel(key(task));
        }
    }
    pub(in crate::core::app) fn observe(
        &mut self,
        input: MonitoringInput,
        now: Timestamp,
        barrier: CaptureBarrier,
        deadlines: &mut AppDeadlines,
    ) -> Result<Vec<ProtocolDeadline>, AdvanceTimeError> {
        if self.plan.tasks.is_empty() {
            return Ok(Vec::new());
        }
        let mut fields = input.foreground.as_ref().map(monitoring_fields);
        if let Some(fields) = &mut fields {
            let extracted = self.plan.rules.extraction().extract(fields).fields;
            for (field, value) in [
                (Field::Document, extracted.document),
                (Field::Project, extracted.project),
                (Field::Profile, extracted.profile),
                (Field::NormalizedTitle, extracted.normalized_title),
            ] {
                if let Some(value) = value {
                    fields.text.insert(field, NfcText::new(&value));
                }
            }
        }
        let tendency = fields
            .as_ref()
            .and_then(|fields| self.plan.rules.classification().classify(fields))
            .and_then(|matched| self.plan.categories.get(&matched.category))
            .copied();
        let mut result = Vec::new();
        for task in &self.plan.tasks {
            let entry = self
                .entries
                .get_mut(&task.scope)
                .expect("plan creates entries for active sessions");
            let rules = PrecedentBinding::new(
                task.object_id,
                i64::try_from(task.scope.generation).unwrap_or(-1),
            )
            .ok()
            .and_then(|binding| self.plan.rules.precedents(binding));
            let budget =
                entry.allowance(rules, fields.as_ref().filter(|_| input.trusted), now.mono);
            let allowed = budget.is_some_and(|budget| budget > 0);
            let mut suspicion = if input.trusted && !allowed {
                suspicious(task, &input, now, tendency)?
            } else {
                None
            };
            if let (Some(exhausted), Some((reason, _, _, due))) = (entry.exhausted, &mut suspicion)
            {
                let cap_grace = exhausted.checked_add(task.settings.grace)?;
                *due = if *reason == Reason::Distraction {
                    cap_grace
                } else {
                    (*due).max(cap_grace)
                };
            }
            if allowed || (input.trusted && suspicion.is_none() && fields.is_some()) {
                entry.episode = Episode::Clear;
                deadlines.cancel(key(task));
                if let Some(budget) = budget.filter(|budget| *budget > 0 && *budget < u64::MAX) {
                    deadlines.register(
                        key(task),
                        Deadline::Mono(now.mono.checked_add(Duration::from_millis(budget))?),
                    );
                }
                continue;
            }
            let Some((reason, row, kind, due)) = suspicion else {
                if matches!(entry.episode, Episode::Pending(_)) {
                    entry.episode = Episode::Clear;
                }
                deadlines.cancel(key(task));
                continue;
            };
            if matches!(entry.episode, Episode::Reported | Episode::Submitted(_)) {
                deadlines.cancel(key(task));
                continue;
            }
            let pending = match &entry.episode {
                Episode::Pending(pending) if pending.reason == reason => {
                    let mut pending = pending.clone();
                    pending.last = row;
                    if kind == CaptureFactKind::Availability {
                        pending.first = row;
                    }
                    pending
                }
                _ => {
                    let at = UtcMillis::new(now.utc.get().as_millisecond());
                    let bytes = serde_json::to_vec(&(
                        task.scope.object.clone(),
                        task.scope.session.clone(),
                        task.scope.generation,
                        reason,
                        barrier.run.get(),
                        row.get(),
                        at,
                    ))
                    .expect("monitor identity contains only scalar fields");
                    let hash = quartz_domain::text::encode_hex(&Sha256::digest(bytes));
                    let request = format!(
                        "{}-{}-{}-{}-{}",
                        &hash[..8],
                        &hash[8..12],
                        &hash[12..16],
                        &hash[16..20],
                        &hash[20..32]
                    )
                    .parse()
                    .expect("hash produces a canonical uuid");
                    Pending {
                        reason,
                        due,
                        first: row,
                        last: row,
                        kind,
                        at,
                        request,
                    }
                }
            };
            if now.mono < pending.due {
                deadlines.register(key(task), Deadline::Mono(pending.due));
                entry.episode = Episode::Pending(pending);
            } else {
                deadlines.cancel(key(task));
                let due = Due {
                    task: MonitorTaskRef {
                        session: task.scope.session.clone(),
                        generation: task.scope.generation,
                        rule_epoch: self.plan.rules.epoch().get(),
                        metadata_version: self.plan.metadata_version,
                    },
                    run: barrier.run.get(),
                    sequence: input.required_batch.max(barrier.sequence),
                    kind: pending.kind,
                    first: pending.first.get(),
                    last: pending.last.get(),
                    at: pending.at,
                    request_uuid: pending.request.clone(),
                };
                result.push(ProtocolDeadline::new(
                    task.object_id,
                    task.scope.object.clone(),
                    task.scope.generation,
                    UtcMillis::new(now.utc.get().as_millisecond()),
                    DeadlineOccurrence::Monitor(Box::new(due)),
                ));
                entry.episode = Episode::Submitted(pending.request);
            }
        }
        Ok(result)
    }
}

fn monitoring_fields(foreground: &MonitoringForeground) -> FieldSnapshot {
    let mut snapshot = FieldSnapshot::default();
    for (field, value) in [
        (Field::ExeName, foreground.exe_name.as_deref()),
        (Field::IdentityKey, Some(foreground.identity_key.as_str())),
        (Field::DisplayName, Some(foreground.display_name.as_str())),
        (Field::WindowClass, Some(foreground.window_class.as_str())),
        (Field::RawTitle, foreground.title.as_deref()),
        (Field::TabTitle, foreground.tab_title.as_deref()),
    ] {
        if let Some(value) = value {
            snapshot.text.insert(field, NfcText::new(value));
        }
    }
    snapshot.domain = foreground
        .domain
        .as_deref()
        .and_then(|domain| quartz_domain::domain_name::DomainName::parse(domain).ok());
    snapshot
}

fn key(task: &Task) -> DeadlineKey {
    DeadlineKey::Selfreg {
        object: task.object_id,
        purpose: SelfregPurpose::MonitorGrace,
        generation: DeadlineGeneration::new(task.scope.generation),
    }
}
fn suspicious(
    task: &Task,
    input: &MonitoringInput,
    now: Timestamp,
    tendency: Option<CategoryTendency>,
) -> Result<Option<(Reason, RowId, CaptureFactKind, MonoInstant)>, AdvanceTimeError> {
    let elapsed = now
        .utc
        .get()
        .as_millisecond()
        .saturating_sub(task.started.get())
        .max(0) as u64;
    let task_start = MonoInstant::from_millis(now.mono.get().saturating_sub(elapsed));
    let mut found = Vec::new();
    for condition in &task.settings.conditions {
        match condition {
            MonitorCondition::Distraction
                if tendency == Some(CategoryTendency::Distraction)
                    && input.availability.is_empty() =>
            {
                if let Some(row) = input.interval {
                    found.push((
                        Reason::Distraction,
                        row,
                        CaptureFactKind::Interval,
                        now.mono.checked_add(task.settings.grace)?,
                    ));
                }
            }
            MonitorCondition::Locked { after } | MonitorCondition::Away { after } => {
                let reason = if matches!(condition, MonitorCondition::Locked { .. }) {
                    Reason::Locked
                } else {
                    Reason::Away
                };
                for row in &input.availability {
                    let matches = match reason {
                        Reason::Locked => {
                            row.reason == AvailabilityReason::Stopped(StopReason::Locked)
                        }
                        Reason::Away => matches!(
                            row.reason,
                            AvailabilityReason::Idle
                                | AvailabilityReason::Stopped(StopReason::Disconnected)
                        ),
                        Reason::Distraction => false,
                    };
                    if matches {
                        found.push((
                            reason,
                            row.id,
                            CaptureFactKind::Availability,
                            row.start
                                .mono
                                .max(task_start)
                                .checked_add(*after)?
                                .checked_add(task.settings.grace)?,
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    found.sort_by_key(|(_, _, _, due)| *due);
    Ok(found.into_iter().next())
}

#[cfg(test)]
mod tests;
