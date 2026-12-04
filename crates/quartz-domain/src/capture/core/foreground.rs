//! Foreground observations, interval transitions and window registration.

use super::super::{
    AdvanceTimeError, AppIdentity, BatchId, BrowserFamily, CaptureEffect, CaptureGap, CaptureLevel,
    CaptureState, CaptureStep, CaptureWrite, CapturedFields, Foreground, ForegroundView,
    HookTarget, IntervalEndReason, IntervalFact, MetadataRefresh, MonoInstant, NoForegroundReason,
    ObservationSource, OpenInterval, PolicyObservation, PrivacyContext, PrivacyMode, ProcessId,
    SessionKey, TimeRange, Timestamp, TitleActivity, WebEndReason, WindowFacts, WindowHandle,
    WindowId, WindowInstance, WindowInstances,
    browser::BrowserStreams,
    ids::IdAllocator,
    limits,
    phase::{GapSpan, Phase},
    privacy::{CaptureEvaluation, CapturedWeb},
};
use super::{
    batch::{BatchSettlement, WindowRegistrations},
    clock::ClockLedger,
    gaps::GapLedger,
    web::WebCorrelator,
};
use crate::rules::registry::RuleSnapshot;
#[derive(Debug, Clone, Copy)]
pub(super) enum SessionBoundary {
    New,
    Continue(SessionKey),
}

use std::collections::{BTreeMap, VecDeque};

#[derive(Debug)]
pub(super) struct ForegroundReading {
    pub source: ObservationSource,
    pub foreground: Foreground,
    pub at: Timestamp,
}
#[derive(Debug)]
enum Retention {
    Fresh,
    Cached(CapturedFields),
}
#[derive(Debug)]
pub(super) struct EvaluationContext<'a> {
    rules: &'a RuleSnapshot,
    retention: Retention,
}
impl<'a> EvaluationContext<'a> {
    pub(super) fn fresh(rules: &'a RuleSnapshot) -> Self {
        Self {
            rules,
            retention: Retention::Fresh,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TitleFingerprint {
    NoWindow,
    Window([u8; 32]),
}
#[derive(Debug)]
struct ObservedWindow {
    facts: Box<WindowFacts>,
    privacy: PrivacyContext,
    instance: WindowInstance,
    fields: CapturedFields,
    sticky_floor: CapturedFields,
    web: Option<CapturedWeb>,
    fingerprint: [u8; 32],
}
#[derive(Debug)]
enum ObservedForeground {
    Window(Box<ObservedWindow>),
    None(NoForegroundReason),
}
#[derive(Debug)]
struct EvaluatedForeground {
    observed: ObservedForeground,
    pub at: Timestamp,
    pub source: ObservationSource,
    pub retired: Option<WindowId>,
}
impl ForegroundReading {
    fn evaluate(
        self,
        windows: &mut WindowInstances,
        browsers: &BrowserStreams,
        context: EvaluationContext<'_>,
        protected: Option<WindowId>,
    ) -> EvaluatedForeground {
        let mut retired = None;
        let observed = match self.foreground {
            Foreground::None(reason) => ObservedForeground::None(reason),
            Foreground::Window { mut facts, privacy } => {
                let fingerprint = facts.title.fingerprint();
                let observation = windows.observe_with_retirement(&facts, self.at, protected);
                retired = observation.retired;
                let instance = observation.instance;
                let resolved_browser = browsers.resolve(
                    facts.exe_name.as_deref(),
                    facts.title.text(),
                    &privacy.browser,
                );
                let CaptureEvaluation {
                    mut fields,
                    mut sticky_floor,
                    mut web,
                } = facts.capture(&privacy, resolved_browser, context.rules);
                if let Retention::Cached(floor) = context.retention {
                    fields.restrict_to(&floor);
                    sticky_floor.restrict_to(&floor);
                    web = web.and_then(|captured| captured.restrict_to(&floor));
                }
                if sticky_floor.level != CaptureLevel::Full {
                    facts.title.redact();
                }
                ObservedForeground::Window(Box::new(ObservedWindow {
                    facts,
                    privacy,
                    instance,
                    fields,
                    sticky_floor,
                    web,
                    fingerprint,
                }))
            }
        };
        EvaluatedForeground {
            observed,
            at: self.at,
            source: self.source,
            retired,
        }
    }
}
impl EvaluatedForeground {
    fn fact(&self) -> IntervalFact {
        match &self.observed {
            ObservedForeground::None(reason) => IntervalFact::NoForeground(*reason),
            ObservedForeground::Window(row) => IntervalFact::Window {
                instance: (row.fields.level != CaptureLevel::Excluded).then_some(row.instance.id),
                fields: row.fields.clone(),
            },
        }
    }
    fn web(&self) -> Option<&CapturedWeb> {
        match &self.observed {
            ObservedForeground::Window(row) => row.web.as_ref(),
            ObservedForeground::None(_) => None,
        }
    }
    pub(super) fn instance(&self) -> Option<&WindowInstance> {
        match &self.observed {
            ObservedForeground::Window(row) => Some(&row.instance),
            ObservedForeground::None(_) => None,
        }
    }
    fn allowed_instance(&self) -> Option<&WindowInstance> {
        match &self.observed {
            ObservedForeground::Window(row) if row.fields.level != CaptureLevel::Excluded => {
                Some(&row.instance)
            }
            _ => None,
        }
    }
    fn fingerprint(&self) -> TitleFingerprint {
        match &self.observed {
            ObservedForeground::Window(row) => TitleFingerprint::Window(row.fingerprint),
            _ => TitleFingerprint::NoWindow,
        }
    }
}
#[derive(Debug)]
struct CachedWindow {
    facts: Box<WindowFacts>,
    privacy: PrivacyContext,
    instance: WindowId,
    sticky_floor: CapturedFields,
    fingerprint: [u8; 32],
}
#[derive(Debug)]
enum LastForeground {
    Unobserved,
    Window(CachedWindow),
    None(NoForegroundReason),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProcessBinding {
    Unbind,
    Process(ProcessId),
}
#[derive(Debug)]
pub(super) struct ForegroundTracker {
    windows: WindowInstances,
    registrations: WindowRegistrations,
    last: LastForeground,
    binding: Option<ProcessBinding>,
    changes: BTreeMap<WindowId, VecDeque<MonoInstant>>,
}
impl ForegroundTracker {
    pub(super) fn new() -> Self {
        Self {
            windows: WindowInstances::default(),
            registrations: WindowRegistrations::default(),
            last: LastForeground::Unobserved,
            binding: None,
            changes: BTreeMap::new(),
        }
    }
    fn rebind(&mut self, foreground: &Foreground) -> RebindDecision {
        let target = HookTarget::from_foreground(foreground);
        let binding = match target {
            HookTarget::Process { process, .. } => ProcessBinding::Process(process),
            HookTarget::Unbind => ProcessBinding::Unbind,
        };
        if self.binding != Some(binding) {
            self.binding = Some(binding);
            RebindDecision::Rebind(target)
        } else {
            RebindDecision::Unchanged
        }
    }
    pub(super) fn current(&self) -> Option<Foreground> {
        match &self.last {
            LastForeground::Unobserved => None,
            LastForeground::None(reason) => Some(Foreground::None(*reason)),
            LastForeground::Window(row) => Some(Foreground::Window {
                facts: row.facts.clone(),
                privacy: row.privacy.clone(),
            }),
        }
    }
    fn retention(&self) -> Retention {
        match &self.last {
            LastForeground::Window(row) => Retention::Cached(row.sticky_floor.clone()),
            LastForeground::Unobserved | LastForeground::None(_) => Retention::Fresh,
        }
    }
    pub(super) fn metadata_refresh(&self) -> MetadataRefresh {
        match &self.last {
            LastForeground::Window(row) => row.facts.metadata_source.refresh(),
            LastForeground::Unobserved | LastForeground::None(_) => MetadataRefresh::Settled,
        }
    }
    pub(super) fn app(&self) -> Option<&AppIdentity> {
        match &self.last {
            LastForeground::Window(row) => Some(&row.facts.app),
            _ => None,
        }
    }
    pub(super) fn instance(&self) -> Option<WindowId> {
        match &self.last {
            LastForeground::Window(row) => Some(row.instance),
            _ => None,
        }
    }
    fn fingerprint(&self) -> TitleFingerprint {
        match &self.last {
            LastForeground::Window(row) => TitleFingerprint::Window(row.fingerprint),
            _ => TitleFingerprint::NoWindow,
        }
    }
    fn restore_fingerprint(&mut self, fingerprint: TitleFingerprint) {
        if let (LastForeground::Window(row), TitleFingerprint::Window(value)) =
            (&mut self.last, fingerprint)
        {
            row.fingerprint = value;
        }
    }
    pub(super) fn forget(&mut self) {
        self.last = LastForeground::Unobserved;
        self.binding = None;
    }
    pub(super) fn expire_privacy(&mut self) {
        if let LastForeground::Window(row) = &mut self.last {
            row.privacy.mode = PrivacyMode::Normal;
        }
    }
    fn remember(&mut self, observation: EvaluatedForeground) {
        self.last = match observation.observed {
            ObservedForeground::None(reason) => LastForeground::None(reason),
            ObservedForeground::Window(row) => LastForeground::Window(CachedWindow {
                facts: row.facts,
                privacy: row.privacy,
                instance: row.instance.id,
                sticky_floor: row.sticky_floor,
                fingerprint: row.fingerprint,
            }),
        };
    }
    fn retire(&mut self, id: WindowId) {
        self.changes.remove(&id);
    }
    pub(super) fn prune_histories(&mut self, at: MonoInstant) {
        self.changes.retain(|_, changes| {
            while changes
                .front()
                .is_some_and(|time| time.advance(limits::TITLE_STORM_WINDOW) < at)
            {
                changes.pop_front();
            }
            !changes.is_empty()
        });
    }
    #[cfg(test)]
    pub(super) fn history_count(&self) -> usize {
        self.changes.len()
    }
    fn title_activity(&mut self, instance: WindowId, at: MonoInstant) -> TitleActivity {
        self.prune_histories(at);
        let changes = self.changes.entry(instance).or_default();
        changes.push_back(at);
        while changes
            .front()
            .is_some_and(|time| time.advance(limits::TITLE_STORM_WINDOW) < at)
        {
            changes.pop_front();
        }
        if changes.len() > limits::TITLE_STORM_COUNT {
            while changes.len() > limits::TITLE_STORM_COUNT + 1 {
                changes.pop_front();
            }
            TitleActivity::Storm
        } else {
            TitleActivity::Ordinary
        }
    }
}
#[derive(Debug)]
enum RebindDecision {
    Unchanged,
    Rebind(HookTarget),
}
impl HookTarget {
    fn from_foreground(foreground: &Foreground) -> Self {
        match foreground {
            Foreground::Window { facts, .. } => Self::Process {
                window: facts.handle,
                process: facts.process,
            },
            Foreground::None(_) => Self::Unbind,
        }
    }
}

impl ForegroundTracker {
    fn evaluate(
        &mut self,
        reading: ForegroundReading,
        web: &WebCorrelator,
        context: EvaluationContext<'_>,
    ) -> EvaluatedForeground {
        let protected = self.instance();
        reading.evaluate(&mut self.windows, web.streams(), context, protected)
    }
    pub(super) fn live_id(&self, handle: WindowHandle) -> Option<WindowId> {
        self.windows.live_id(handle)
    }
    pub(super) fn destroy(&mut self, id: WindowId, at: Timestamp, step: &mut CaptureStep) {
        self.windows.retire(id);
        self.retire(id);
        self.retire_registration(id, at, step);
    }
    fn retire_registration(&mut self, id: WindowId, at: Timestamp, step: &mut CaptureStep) {
        if self.registrations.retire(id) {
            step.writes
                .push(CaptureWrite::RetireWindow { instance: id, at });
        }
    }
    fn observe(&mut self, instance: &WindowInstance, at: Timestamp, step: &mut CaptureStep) {
        self.registrations.observe(instance.id);
        step.writes.push(CaptureWrite::ObserveWindow {
            instance: instance.clone(),
            at,
        });
    }
    pub(super) fn enqueue(&mut self, batch: BatchId) {
        self.registrations.enqueue(batch);
    }
    pub(super) fn settle(&mut self, batch: BatchId, outcome: BatchSettlement) -> bool {
        let lost = self.registrations.settle(batch, outcome);
        self.instance()
            .is_some_and(|instance| lost.contains(&instance))
    }
    #[cfg(test)]
    pub(super) fn retained_windows(&self) -> usize {
        self.windows.retained_count()
    }
    #[cfg(test)]
    pub(super) fn allowed_window_count(&self) -> usize {
        self.registrations.len()
    }
    pub(super) fn foreground(
        &mut self,
        transition: &mut ForegroundTransition<'_>,
        reading: ForegroundReading,
        context: EvaluationContext<'_>,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        if let RebindDecision::Rebind(target) = self.rebind(&reading.foreground) {
            step.effects.push(CaptureEffect::RebindHooks { target });
        }
        if !transition.phase.ready() || !transition.phase.reasons().is_empty() {
            return Ok(());
        }
        let application = match &reading.foreground {
            Foreground::Window { facts, .. } => Some(&facts.app),
            Foreground::None(_) => None,
        };
        if self.app() != application {
            step.effects.push(CaptureEffect::CheckIdle);
        }
        transition.confirm_foreground_read(reading.at, step)?;
        transition.split_foreground(reading.at, step)?;
        let observed = self.evaluate(reading, transition.web, context);
        let retired = observed.retired;
        let at = observed.at;
        self.prune_histories(at.mono);
        self.apply_foreground(transition, observed, step);
        if let Some(id) = retired {
            self.retire(id);
            self.retire_registration(id, at, step);
        }
        Ok(())
    }
    fn apply_foreground(
        &mut self,
        transition: &mut ForegroundTransition<'_>,
        observed: EvaluatedForeground,
        step: &mut CaptureStep,
    ) {
        let fact = observed.fact();
        let same_window = observed.instance().map(|instance| instance.id) == self.instance();
        let same_title = observed.fingerprint() == self.fingerprint();
        let same_web = transition.web.fields() == observed.web();
        let same = transition
            .phase
            .interval()
            .is_some_and(|row| row.fact == fact)
            && same_window
            && same_title
            && same_web;
        if same && observed.source == ObservationSource::Hook {
            self.remember(observed);
            return;
        }
        if let Some(instance) = observed.allowed_instance() {
            self.observe(instance, observed.at, step);
        }
        if !same {
            let reason = self.foreground_end_reason(transition, &observed);
            if reason == IntervalEndReason::Title
                && let Some(instance) = observed.instance()
            {
                step.title_storm = self.title_activity(instance.id, observed.at.mono);
            }
            transition.close_interval(observed.at, reason, step);
            let web = observed.web().cloned();
            transition.open_interval(fact, web, observed.at, SessionBoundary::New, step);
        }
        self.remember(observed);
    }
    fn foreground_end_reason(
        &self,
        transition: &ForegroundTransition<'_>,
        observed: &EvaluatedForeground,
    ) -> IntervalEndReason {
        let same_window = observed.instance().map(|instance| instance.id) == self.instance();
        let same_title = observed.fingerprint() == self.fingerprint();
        match observed.fact() {
            IntervalFact::NoForeground(_) => IntervalEndReason::NoForeground,
            _ if same_window
                && transition
                    .phase
                    .interval()
                    .is_some_and(|row| matches!(row.fact, IntervalFact::Window { .. })) =>
            {
                if same_title {
                    IntervalEndReason::PolicyChanged
                } else {
                    IntervalEndReason::Title
                }
            }
            _ => IntervalEndReason::Switch,
        }
    }
    pub(super) fn policy_boundary(
        &mut self,
        transition: &mut ForegroundTransition<'_>,
        at: Timestamp,
        foreground: PolicyObservation,
        rules: &RuleSnapshot,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        let old = transition.phase.take_interval();
        let old_web = transition.web.take();
        debug_assert!(old.is_some() || old_web.is_none());
        let cached = matches!(foreground, PolicyObservation::Refresh);
        let retention = if cached {
            self.retention()
        } else {
            Retention::Fresh
        };
        let start = step.writes.len();
        self.reevaluate_policy(transition, at, foreground, rules, retention, step)?;
        if let Some(old) = old {
            let position = step
                .writes
                .get(start..)
                .expect("write boundary is within the current batch")
                .iter()
                .position(|write| matches!(write, CaptureWrite::OpenInterval(_)))
                .map_or(step.writes.len(), |position| start + position);
            let close_at = Timestamp {
                utc: at.utc.max(old.start.utc),
                mono: at.mono.max(old.start.mono),
            };
            step.writes.insert(
                position,
                CaptureWrite::CloseInterval {
                    id: old.id,
                    at: close_at,
                    reason: IntervalEndReason::PolicyChanged,
                },
            );
            WebCorrelator::close_previous(old_web, at, position, step);
        }
        Ok(())
    }
    fn reevaluate_policy(
        &mut self,
        transition: &mut ForegroundTransition<'_>,
        at: Timestamp,
        foreground: PolicyObservation,
        rules: &RuleSnapshot,
        retention: Retention,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        if !transition.phase.ready()
            || !transition.phase.reasons().is_empty()
            || transition.phase.gap().is_some()
        {
            return Ok(());
        }
        let cached = matches!(foreground, PolicyObservation::Refresh);
        if cached && transition.phase.needs_review() {
            transition.phase.wait(at);
        } else if let Some(mut foreground) = match foreground {
            PolicyObservation::Refresh => self.current(),
            PolicyObservation::Observed(foreground) => Some(foreground),
        } {
            if let Foreground::Window { privacy, .. } = &mut foreground
                && let Some(mode) = transition.privacy_mode
            {
                privacy.mode = mode;
            }
            let needs_review = transition.phase.needs_review();
            let fingerprint = self.fingerprint();
            self.foreground(
                transition,
                ForegroundReading {
                    source: ObservationSource::Review,
                    foreground,
                    at,
                },
                EvaluationContext { rules, retention },
                step,
            )?;
            if needs_review {
                transition.phase.request_review();
            }
            if cached {
                self.restore_fingerprint(fingerprint);
            }
        } else {
            transition.open_interval(
                IntervalFact::NoForeground(NoForegroundReason::Empty),
                None,
                at,
                SessionBoundary::New,
                step,
            );
        }
        step.effects.push(CaptureEffect::ReviewForeground);
        Ok(())
    }
    pub(super) fn reevaluate_browser(
        &mut self,
        transition: &mut ForegroundTransition<'_>,
        family: BrowserFamily,
        at: Timestamp,
        rules: &RuleSnapshot,
        web_end: WebEndReason,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        if !transition.phase.ready()
            || !transition.phase.reasons().is_empty()
            || transition.phase.gap().is_some()
            || transition.phase.needs_review()
        {
            return Ok(());
        }
        let Some(open) = transition.phase.interval() else {
            return Ok(());
        };
        let Some(mut foreground) = self.current() else {
            return Ok(());
        };
        let Foreground::Window { facts, privacy } = &mut foreground else {
            return Ok(());
        };
        if facts
            .exe_name
            .as_deref()
            .and_then(BrowserFamily::from_exe_name)
            != Some(family)
        {
            return Ok(());
        }
        if let Some(mode) = transition.privacy_mode {
            privacy.mode = mode;
        }
        let retention = self.retention();
        let fingerprint = self.fingerprint();
        let reading = ForegroundReading {
            source: ObservationSource::Review,
            foreground,
            at,
        };
        let observed = self.evaluate(
            reading,
            transition.web,
            EvaluationContext { rules, retention },
        );
        let fact = observed.fact();
        let same_web = transition.web.fields() == observed.web();
        if open.fact == fact && same_web {
            return Ok(());
        }
        if let Some(instance) = observed.allowed_instance() {
            self.observe(instance, at, step);
        }
        transition.web.close(at, web_end, step);
        transition.close_interval(at, IntervalEndReason::PolicyChanged, step);
        let web = observed.web().cloned();
        transition.open_interval(fact, web, at, SessionBoundary::New, step);
        self.remember(observed);
        self.restore_fingerprint(fingerprint);
        Ok(())
    }
}
/// State borrowed for a foreground interval transition.
pub(super) struct ForegroundTransition<'a> {
    pub phase: &'a mut Phase,
    pub gaps: &'a mut GapLedger,
    pub privacy_mode: Option<PrivacyMode>,
    pub clock: &'a ClockLedger,
    pub ids: &'a mut IdAllocator,
    pub web: &'a mut WebCorrelator,
}
impl ForegroundTransition<'_> {
    pub(super) fn open_interval(
        &mut self,
        fact: IntervalFact,
        web: Option<CapturedWeb>,
        at: Timestamp,
        session: SessionBoundary,
        step: &mut CaptureStep,
    ) {
        let session = match session {
            SessionBoundary::New => self.ids.session(),
            SessionBoundary::Continue(session) => session,
        };
        let row = OpenInterval {
            id: self.ids.row(),
            segment: self.clock.segment(),
            session,
            start: at,
            fact,
        };
        let interval_id = row.id;
        step.writes.push(CaptureWrite::OpenInterval(row.clone()));
        self.phase.open_interval(row);
        if let Some(web) = web {
            self.web.open(web, interval_id, at, self.ids, step);
        }
    }
    pub(super) fn close_interval(
        &mut self,
        at: Timestamp,
        reason: IntervalEndReason,
        step: &mut CaptureStep,
    ) {
        self.web
            .close(at, WebEndReason::from_interval_end(reason), step);
        if let Some(row) = self.phase.take_interval() {
            let at = Timestamp {
                utc: at.utc.max(row.start.utc),
                mono: at.mono.max(row.start.mono),
            };
            step.writes.push(CaptureWrite::CloseInterval {
                id: row.id,
                at,
                reason,
            });
        }
    }
    pub(super) fn split_foreground(
        &mut self,
        at: Timestamp,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        while let Some(row) = &self.phase.interval() {
            let midnight = row.start.next_midnight()?;
            let end = self.clock.ordered_boundary(at)?;
            if midnight > end.utc || midnight <= row.start.utc {
                break;
            }
            let boundary = TimeRange {
                start: row.start,
                end,
            }
            .boundary_at(midnight)?;
            let fact = row.fact.clone();
            let session = row.session;
            let web = self.web.fields().cloned();
            self.close_interval(boundary, IntervalEndReason::MidnightSplit, step);
            self.open_interval(
                fact,
                web,
                boundary,
                SessionBoundary::Continue(session),
                step,
            );
        }
        Ok(())
    }
    pub(super) fn confirm_foreground_read(
        &mut self,
        at: Timestamp,
        step: &mut CaptureStep,
    ) -> Result<(), AdvanceTimeError> {
        self.close_gap(at, step);
        self.gaps.finish_waiting(
            self.phase,
            self.clock.segment(),
            at,
            IntervalEndReason::NoForeground,
        );
        self.gaps.flush_waiting(self.ids, step)?;
        self.phase.reviewed();
        Ok(())
    }
    pub(super) fn close_gap(&mut self, at: Timestamp, step: &mut CaptureStep) {
        if let Some(GapSpan {
            since: start,
            reason,
        }) = self.phase.take_gap()
        {
            let end = Timestamp {
                utc: at.utc.max(start.utc),
                mono: at.mono.max(start.mono),
            };
            step.writes.push(CaptureWrite::RecordGap(CaptureGap {
                segment: self.clock.segment(),
                range: TimeRange { start, end },
                reason,
            }));
        }
    }
}

impl ForegroundTracker {
    pub(super) fn view(&self, phase: &Phase) -> Option<ForegroundView> {
        if !matches!(phase.state(), CaptureState::Tracking(_)) {
            return None;
        }
        let row = phase.interval().expect("tracking has an open interval");
        let IntervalFact::Window { instance, fields } = row.fact else {
            unreachable!("tracking has a window interval");
        };
        let app = instance.map(|id| {
            assert_eq!(
                self.instance(),
                Some(id),
                "current interval uses the tracked window"
            );
            self.app()
                .expect("tracked window has an application identity")
                .clone()
        });
        Some(ForegroundView {
            app,
            title: fields.title,
            start: row.start,
        })
    }
}
