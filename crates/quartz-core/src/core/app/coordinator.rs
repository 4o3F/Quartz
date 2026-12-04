//! Application decisions driven by observations, user actions, and write outcomes.

pub mod notifications;
pub mod tray;

use super::{
    SelfregIntent, SelfregPublication,
    annotation::{AnnotationChoice, IdleAvailability, IdlePeriod, QuickAnnotation},
    ports::status::{LogicalDayTransition, RefreshLogicalDay},
    selfreg::{toast, tray as selfreg_tray},
};
use crate::persistence::{
    PersistenceState,
    dispatch::{AnnotationWrite, WriteRequest},
};
use quartz_domain::capture::{CaptureState, ForegroundView};
use quartz_schema::{
    selfreg::{
        ChainGeneration, ProtocolObjectId, SelfregOpenReview, SelfregRequestUuid, SelfregVersion,
    },
    settings::{SelfregUpdate, SettingsSetRequest},
};

/// Identifies independently tracked writes submitted by the platform executor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteKind {
    Annotation,
    Chain,
}

/// Observations and user actions handled by the application coordinator.
#[derive(Debug)]
pub enum Event {
    Idle(IdleAvailability),
    Capture(Box<CaptureUpdate>),
    Persistence(PersistenceState),
    Annotate {
        choice: AnnotationChoice,
        now_ms: i64,
    },
    WriteFinished {
        kind: WriteKind,
        succeeded: bool,
    },
    Selfreg(Box<SelfregPublication>),
    SwitchChain(ProtocolObjectId),
    TrayWrite(selfreg_tray::Target),
    Review(toast::Activation),
    Hotkey {
        action: quartz_schema::settings::HotkeyAction,
        chain: Option<ProtocolObjectId>,
    },
    Timed(super::ports::timed::TimedCommand),
    LogicalDay(LogicalDayTransition),
}

/// Work for the platform adapter to execute in the returned order.
#[derive(Debug)]
pub enum MainEffect {
    SubmitWrite {
        kind: WriteKind,
        request: WriteRequest,
    },
    SubmitSelfreg(super::SelfregAction),
    SubmitTimed(super::ports::timed::TimedCommand),
    SubmitReview(toast::Activation),
    PublishCapture {
        foreground: Option<ForegroundView>,
        timed: quartz_schema::timed::TimedPolicies,
    },
    PublishStatus,
    PublishSelfreg,
    RefreshTray,
    OpenUi,
    PurgeTitles,
}

/// Ordered calendar refresh work for the platform adapter.
#[derive(Debug)]
pub enum LogicalDayEffect {
    ResetTimeZone,
    RefreshVersions,
    RequestLogicalDay(RefreshLogicalDay),
}

/// Capture state and publication data supplied by the capture worker.
#[derive(Debug)]
pub struct CaptureUpdate {
    pub state: CaptureState,
    pub foreground: Option<ForegroundView>,
    pub timed: quartz_schema::timed::TimedPolicies,
}

/// Sampled application and hook state used to compose tray appearance.
#[derive(Debug)]
pub struct TrayInput {
    pub now_ms: i64,
    pub opening: bool,
    pub hooks_degraded: bool,
    pub stop_reason: Option<quartz_schema::status::StopReason>,
    pub timed: quartz_schema::timed::TimedPolicies,
    pub locale: Option<quartz_schema::state::LocaleSettings>,
}

/// The visible application state for the native tray adapter.
#[derive(Debug)]
pub struct TrayPresentation {
    pub state: tray::TrayState,
    pub selfreg: Option<SelfregPublication>,
    pub idle: Option<IdlePeriod>,
}

/// Owns annotation requests, publication ordering, and the next UI destination.
#[derive(Debug)]
pub struct Coordinator {
    capture: Option<CaptureState>,
    persistence: PersistenceState,
    annotation: QuickAnnotation,
    annotation_pending: Option<IdlePeriod>,
    selfreg: Option<SelfregPublication>,
    pending_review: Option<SelfregOpenReview>,
    embedding: bool,
}

impl Default for Coordinator {
    fn default() -> Self {
        Self {
            capture: None,
            persistence: PersistenceState::Ready,
            annotation: QuickAnnotation::default(),
            annotation_pending: None,
            selfreg: None,
            pending_review: None,
            embedding: false,
        }
    }
}

impl Coordinator {
    /// Starts a toast activation session without a resident UI.
    pub fn begin_embedding(&mut self) {
        self.embedding = true;
    }
    /// Whether startup is serving a toast activation session.
    pub fn is_embedding(&self) -> bool {
        self.embedding
    }
    /// Explicit UI activation restores the configured resident policy.
    pub fn end_embedding(&mut self) -> bool {
        std::mem::take(&mut self.embedding)
    }
    /// Applies the temporary resident override while handling toast activation.
    pub fn resident_policy(
        &self,
        desired: quartz_schema::settings::ResidentEnabled,
    ) -> quartz_schema::settings::ResidentEnabled {
        if self.embedding {
            quartz_schema::settings::ResidentEnabled::Disabled
        } else {
            desired
        }
    }

    /// Last worker capture state used to publish status after persistence changes.
    pub fn capture(&self) -> Option<&CaptureState> {
        self.capture.as_ref()
    }
    /// Last observed persistence state.
    pub fn persistence(&self) -> PersistenceState {
        self.persistence
    }

    /// Returns the last accepted publication, including disabled publications.
    pub fn selfreg(&self) -> Option<&SelfregPublication> {
        self.selfreg.as_ref()
    }

    /// Hides the annotation action while a write is awaiting its outcome.
    pub fn idle(&self, now_ms: i64) -> Option<IdlePeriod> {
        if self.annotation_pending.is_some() {
            None
        } else {
            self.annotation.visible(now_ms)
        }
    }

    /// Composes warnings, timed policies, self-regulation badges, and annotation visibility.
    pub fn tray(&self, input: TrayInput) -> TrayPresentation {
        use crate::tray_tooltip::TrayTooltip;
        let tooltip = if input.opening {
            TrayTooltip::Opening
        } else {
            TrayTooltip::Ready
        };
        let mut state = tray::TrayState::from_status(input.stop_reason, tooltip)
            .with_timed(input.timed, input.locale);
        if input.hooks_degraded {
            state.icon = tray::TrayIconState::Warning;
        }
        state.badge = tray::indicator(self.selfreg()).badge();
        TrayPresentation {
            state,
            selfreg: self.selfreg.clone().filter(|publication| {
                publication.settings.enabled == quartz_schema::settings::SelfregEnabled::Enabled
            }),
            idle: self.idle(input.now_ms),
        }
    }

    /// Consumes a destination only when an authenticated UI can receive it.
    pub fn take_review(&mut self) -> Option<SelfregOpenReview> {
        self.pending_review.take()
    }

    /// Plans calendar refresh work, resetting the zone before refreshing dependent state.
    pub fn refresh_logical_day(&self, change: RefreshLogicalDay) -> Vec<LogicalDayEffect> {
        let mut effects = Vec::new();
        if matches!(change, RefreshLogicalDay::ResetZone) {
            effects.extend([
                LogicalDayEffect::ResetTimeZone,
                LogicalDayEffect::RefreshVersions,
            ]);
        }
        effects.push(LogicalDayEffect::RequestLogicalDay(change));
        effects
    }

    /// Applies one input and prepares ordered effects, including request identities.
    pub fn handle(&mut self, event: Event) -> Vec<MainEffect> {
        match event {
            Event::Idle(change) => self.annotation.observe(change),
            Event::Capture(update) => {
                self.capture = Some(update.state);
                return vec![MainEffect::PublishCapture {
                    foreground: update.foreground,
                    timed: update.timed,
                }];
            }
            Event::Persistence(state) => {
                self.persistence = state;
                return vec![MainEffect::PublishStatus];
            }
            Event::Annotate { choice, now_ms } => {
                if let Some(period) = self.idle(now_ms) {
                    let Some(uuid) = request_uuid() else {
                        return Vec::new();
                    };
                    let uuid = quartz_schema::annotations::AnnotationId(uuid);
                    self.annotation_pending = Some(period);
                    return vec![MainEffect::SubmitWrite {
                        kind: WriteKind::Annotation,
                        request: WriteRequest::Annotations(AnnotationWrite::Create(
                            choice.request(period, uuid),
                        )),
                    }];
                }
            }
            Event::WriteFinished {
                kind: WriteKind::Annotation,
                succeeded,
            } => {
                if let Some(period) = self.annotation_pending.take()
                    && succeeded
                {
                    self.annotation.completed(period);
                }
            }
            Event::WriteFinished {
                kind: WriteKind::Chain,
                ..
            } => {}
            Event::Selfreg(publication) => {
                if self
                    .selfreg
                    .as_ref()
                    .is_some_and(|previous| publication.version < previous.version)
                {
                    return vec![MainEffect::RefreshTray];
                }
                let open = publication.intent == SelfregIntent::OpenReview
                    || (publication.intent == SelfregIntent::ToastExpired
                        && publication.review.is_some());
                if open {
                    self.pending_review = Some(review_target(&publication));
                }
                self.selfreg = Some(*publication);
                let mut effects = vec![MainEffect::PublishSelfreg, MainEffect::RefreshTray];
                if open {
                    effects.push(MainEffect::OpenUi);
                }
                return effects;
            }
            Event::SwitchChain(object) => {
                return vec![MainEffect::SubmitWrite {
                    kind: WriteKind::Chain,
                    request: WriteRequest::SettingsSet(SettingsSetRequest {
                        selfreg: Some(SelfregUpdate {
                            hotkey_chain: Some(Some(object)),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                }];
            }
            Event::TrayWrite(target) => {
                if target.action == selfreg_tray::Action::Abandon {
                    let Ok(version) = u64::try_from(target.version) else {
                        return Vec::new();
                    };
                    self.pending_review = Some(SelfregOpenReview::Abandon {
                        object: ProtocolObjectId(target.object.into()),
                        generation: ChainGeneration(target.generation),
                        version: SelfregVersion(version),
                    });
                    return vec![MainEffect::OpenUi];
                }
                let Some(uuid) = request_uuid() else {
                    return Vec::new();
                };
                return vec![MainEffect::SubmitSelfreg(super::SelfregAction::Tray(
                    Box::new(selfreg_tray::TrayRequest {
                        target,
                        uuid: uuid.into(),
                    }),
                ))];
            }
            Event::Review(activation) => return vec![MainEffect::SubmitReview(activation)],
            Event::Timed(command) => return vec![MainEffect::SubmitTimed(command)],
            Event::Hotkey { action, chain } => {
                let Some(uuid) = request_uuid() else {
                    return Vec::new();
                };
                let request = match chain {
                    Some(chain) => super::SelfregAction::Hotkey(Box::new(
                        super::selfreg::hotkeys::HotkeyRequest {
                            action,
                            chain,
                            uuid: uuid.into(),
                        },
                    )),
                    None => super::SelfregAction::HotkeyHint,
                };
                return vec![MainEffect::SubmitSelfreg(request)];
            }
            Event::LogicalDay(LogicalDayTransition::Changed) => {
                return vec![MainEffect::PurgeTitles];
            }
            Event::LogicalDay(_) => {}
        }
        Vec::new()
    }
}

fn request_uuid() -> Option<quartz_schema::Uuid> {
    match quartz_schema::Uuid::new_v4() {
        Ok(uuid) => Some(uuid),
        Err(error) => {
            tracing::warn!(%error, "could not create request identity");
            None
        }
    }
}

/// Selects the earliest logical-day, prewarm, or resident-UI deadline.
pub fn next_wait(
    logical_day: Option<std::time::Duration>,
    prewarm: Option<std::time::Duration>,
    resident: Option<std::time::Duration>,
) -> Option<std::time::Duration> {
    [logical_day, prewarm, resident].into_iter().flatten().min()
}

fn review_target(publication: &SelfregPublication) -> SelfregOpenReview {
    if publication.intent == SelfregIntent::ToastExpired {
        return SelfregOpenReview::Handled;
    }
    publication
        .review
        .as_ref()
        .and_then(|review| {
            Some(SelfregOpenReview::Pending {
                preselect_allow: review.action == toast::Action::OpenAllow,
                object: ProtocolObjectId(review.chain.clone().into()),
                generation: ChainGeneration(review.generation),
                event_uuid: SelfregRequestUuid(review.event.clone().into()),
                version: SelfregVersion(u64::try_from(review.version).ok()?),
            })
        })
        .unwrap_or(SelfregOpenReview::PendingList)
}

#[cfg(test)]
mod tests {
    use super::notifications::{Notification, Notifications};
    use super::*;
    use quartz_domain::{
        capture::{AvailabilityEndReason, MonoInstant, RowId, Timestamp, UtcInstant},
        selfreg::{
            common, ctdp,
            signal::{Evidence, ObjectId, RequestId, Signal, SignalKind, SignalSource, UtcMillis},
        },
    };
    use quartz_schema::settings::{SelfregEnabled, SelfregSettings};
    use std::sync::Arc;
    #[test]
    fn hotkeys_prepare_fresh_requests_and_missing_chains_keep_the_hint() {
        let mut coordinator = Coordinator::default();
        let chain = ProtocolObjectId(
            "20000000-0000-0000-0000-000000000001"
                .parse()
                .expect("chain"),
        );
        let mut identities = Vec::new();
        for _ in 0..2 {
            let effects = coordinator.handle(Event::Hotkey {
                action: quartz_schema::settings::HotkeyAction::Start,
                chain: Some(chain.clone()),
            });
            let Some(MainEffect::SubmitSelfreg(super::super::SelfregAction::Hotkey(request))) =
                effects.first()
            else {
                panic!("hotkey effect");
            };
            assert_eq!(request.chain, chain);
            assert_eq!(request.action, quartz_schema::settings::HotkeyAction::Start);
            identities.push(request.uuid.clone());
        }
        assert_ne!(identities.first(), identities.get(1));
        assert!(matches!(
            coordinator
                .handle(Event::Hotkey {
                    action: quartz_schema::settings::HotkeyAction::Start,
                    chain: None
                })
                .as_slice(),
            [MainEffect::SubmitSelfreg(
                super::super::SelfregAction::HotkeyHint
            )]
        ));
    }

    #[test]
    fn tray_review_and_timed_commands_preserve_their_payloads() {
        let mut coordinator = Coordinator::default();
        let activation = toast::Activation {
            action: toast::Action::OpenAllow,
            event: "10000000-0000-0000-0000-000000000001"
                .parse()
                .expect("event"),
            chain: "20000000-0000-0000-0000-000000000001"
                .parse()
                .expect("chain"),
            generation: 3,
            version: 7,
        };
        assert!(
            matches!(coordinator.handle(Event::Review(activation.clone())).as_slice(), [MainEffect::SubmitReview(actual)] if actual == &activation)
        );
        let command = super::super::ports::timed::TimedCommand::Resume;
        assert!(
            matches!(coordinator.handle(Event::Timed(command)).as_slice(), [MainEffect::SubmitTimed(actual)] if *actual == command)
        );
    }

    fn publication() -> SelfregPublication {
        let object: ObjectId = "20000000-0000-0000-0000-000000000001"
            .parse()
            .expect("chain");
        let definition: ctdp::ChainDefinition = serde_json::from_value(serde_json::json!({
            "version": 1, "id": object, "name": "private chain name",
            "marker": "private marker", "task": {"kind":"open"}, "observability":"on_computer"
        }))
        .expect("definition");
        let mut context = common::Context {
            at: UtcMillis::new(0),
            logical_day: common::LogicalDay {
                date: "1970-01-01".parse().expect("logical date"),
                start: UtcMillis::new(0),
                end: UtcMillis::new(86400000),
            },
        };
        let uuid = |n| {
            format!("10000000-0000-0000-0000-{n:012x}")
                .parse::<RequestId>()
                .expect("uuid")
        };
        let mut snapshot = crate::core::app::selfreg::Snapshot::default();
        for (at, command) in [
            (
                0,
                ctdp::Command::User(ctdp::UserCommand {
                    request_uuid: uuid(1),
                    action: ctdp::UserAction::CreateChain(definition),
                }),
            ),
            (
                1000,
                ctdp::Command::User(ctdp::UserCommand {
                    request_uuid: uuid(2),
                    action: ctdp::UserAction::Start {
                        object: object.clone(),
                        goal: Some("private title and goal".into()),
                        unit_type: None,
                    },
                }),
            ),
            (
                16000,
                ctdp::Command::Signal(Signal {
                    source: SignalSource::User,
                    kind: SignalKind::ReportSuspected,
                    object: Some(object),
                    at: UtcMillis::new(16000),
                    request_uuid: uuid(3),
                    evidence: Evidence::None,
                }),
            ),
        ] {
            context.at = UtcMillis::new(at);
            for event in ctdp::decide(&snapshot.ctdp, &command, &context).expect("decide") {
                snapshot.ctdp = ctdp::apply(&snapshot.ctdp, &event).expect("apply");
                snapshot.last_event_id += 1;
            }
        }
        SelfregPublication {
            reset_notices: Vec::new(),
            toast_observations: Default::default(),
            review: None,
            settings: SelfregSettings {
                enabled: SelfregEnabled::Enabled,
                ..Default::default()
            },
            version: snapshot.last_event_id,
            snapshot: Some(Arc::new(snapshot)),
            pending_count: 1,
            intent: SelfregIntent::Notify,
        }
    }

    fn at(ms: i64) -> Timestamp {
        Timestamp {
            utc: UtcInstant::try_from(ms).expect("UTC"),
            mono: MonoInstant::from_millis(u64::try_from(ms).expect("positive time")),
        }
    }
    fn idle(coordinator: &mut Coordinator, start: i64, end: i64) {
        let id = RowId::from_persisted(u64::try_from(start + 1).expect("positive row id"));
        coordinator.handle(Event::Idle(IdleAvailability::Opened {
            id,
            start: at(start),
        }));
        coordinator.handle(Event::Idle(IdleAvailability::Closed {
            id,
            at: at(end),
            reason: AvailabilityEndReason::Resumed,
        }));
    }
    fn annotate(coordinator: &mut Coordinator, now_ms: i64) -> Vec<MainEffect> {
        coordinator.handle(Event::Annotate {
            choice: AnnotationChoice::Rest,
            now_ms,
        })
    }
    #[test]
    fn annotation_outcomes_preserve_retry_and_do_not_clear_new_idle_period() {
        let mut coordinator = Coordinator::default();
        idle(&mut coordinator, 0, 900_000);
        assert_eq!(annotate(&mut coordinator, 900_000).len(), 1);
        assert!(coordinator.idle(900_000).is_none());
        assert!(annotate(&mut coordinator, 900_000).is_empty());
        coordinator.handle(Event::WriteFinished {
            kind: WriteKind::Annotation,
            succeeded: false,
        });
        assert!(coordinator.idle(900_000).is_some());
        annotate(&mut coordinator, 900_000);
        idle(&mut coordinator, 1_000_000, 1_900_000);
        coordinator.handle(Event::WriteFinished {
            kind: WriteKind::Annotation,
            succeeded: true,
        });
        assert_eq!(
            coordinator
                .idle(1_900_000)
                .expect("new prompt")
                .start_utc_ms,
            1_000_000
        );
        annotate(&mut coordinator, 1_900_000);
        coordinator.handle(Event::WriteFinished {
            kind: WriteKind::Annotation,
            succeeded: true,
        });
        assert!(coordinator.idle(1_900_000).is_none());
    }
    #[test]
    fn publications_route_current_review_only_and_keep_route_until_ui_delivery() {
        let mut coordinator = Coordinator::default();
        let mut publication = publication();
        publication.intent = SelfregIntent::OpenReview;
        assert!(matches!(
            coordinator
                .handle(Event::Selfreg(Box::new(publication.clone())))
                .as_slice(),
            [
                MainEffect::PublishSelfreg,
                MainEffect::RefreshTray,
                MainEffect::OpenUi
            ]
        ));
        let mut stale = publication.clone();
        stale.version -= 1;
        stale.intent = SelfregIntent::ToastExpired;
        assert!(matches!(
            coordinator
                .handle(Event::Selfreg(Box::new(stale)))
                .as_slice(),
            [MainEffect::RefreshTray]
        ));
        assert_eq!(
            coordinator.take_review(),
            Some(SelfregOpenReview::PendingList)
        );
        assert!(coordinator.take_review().is_none());
        publication.review = Some(toast::Activation {
            action: toast::Action::OpenAllow,
            event: "10000000-0000-0000-0000-000000000001"
                .parse()
                .expect("event"),
            chain: "20000000-0000-0000-0000-000000000001"
                .parse()
                .expect("object"),
            generation: 3,
            version: publication.version,
        });
        coordinator.handle(Event::Selfreg(Box::new(publication.clone())));
        assert!(matches!(
            coordinator.take_review(),
            Some(SelfregOpenReview::Pending {
                preselect_allow: true,
                generation: ChainGeneration(3),
                ..
            })
        ));
        publication.intent = SelfregIntent::ToastExpired;
        coordinator.handle(Event::Selfreg(Box::new(publication)));
        assert_eq!(coordinator.take_review(), Some(SelfregOpenReview::Handled));
    }
    #[test]
    fn abandon_opens_confirmation_without_writing_and_other_actions_still_submit() {
        let mut coordinator = Coordinator::default();
        let target = selfreg_tray::Target {
            action: selfreg_tray::Action::Abandon,
            object: "20000000-0000-0000-0000-000000000001"
                .parse()
                .expect("object"),
            generation: 4,
            version: 9,
        };
        assert!(matches!(
            coordinator
                .handle(Event::TrayWrite(target.clone()))
                .as_slice(),
            [MainEffect::OpenUi]
        ));
        assert_eq!(
            coordinator.take_review(),
            Some(SelfregOpenReview::Abandon {
                object: ProtocolObjectId(target.object.clone().into()),
                generation: ChainGeneration(4),
                version: SelfregVersion(9),
            })
        );
        let target = selfreg_tray::Target {
            action: selfreg_tray::Action::Complete,
            ..target
        };
        assert!(
            matches!(coordinator.handle(Event::TrayWrite(target.clone())).as_slice(), [MainEffect::SubmitSelfreg(super::super::SelfregAction::Tray(actual))] if actual.target == target)
        );
        let object = ProtocolObjectId(target.object.into());
        let effects = coordinator.handle(Event::SwitchChain(object.clone()));
        assert!(
            matches!(effects.first().expect("chain effect"), MainEffect::SubmitWrite { kind: WriteKind::Chain, request: WriteRequest::SettingsSet(request) } if request.selfreg.as_ref().expect("selfreg").hotkey_chain == Some(Some(object)))
        );
    }
    #[test]
    fn logical_day_cleanup_runs_only_for_rollover_and_zone_refresh_preserves_order() {
        let mut coordinator = Coordinator::default();
        assert!(
            coordinator
                .handle(Event::LogicalDay(LogicalDayTransition::Unchanged))
                .is_empty()
        );
        assert!(matches!(
            coordinator
                .handle(Event::LogicalDay(LogicalDayTransition::Changed))
                .as_slice(),
            [MainEffect::PurgeTitles]
        ));
        assert!(matches!(
            coordinator
                .refresh_logical_day(RefreshLogicalDay::ResetZone)
                .as_slice(),
            [
                LogicalDayEffect::ResetTimeZone,
                LogicalDayEffect::RefreshVersions,
                LogicalDayEffect::RequestLogicalDay(RefreshLogicalDay::ResetZone)
            ]
        ));
    }
    #[test]
    fn notification_delivery_retries_failures_deduplicates_success_and_redacts_debug() {
        let publication = publication();
        let mut notifications = Notifications::default();
        let plan = notifications.plan(&publication);
        assert!(
            plan.iter()
                .any(|effect| matches!(effect, Notification::Violation { .. }))
        );
        assert!(
            notifications
                .plan(&publication)
                .iter()
                .any(|effect| matches!(effect, Notification::Violation { .. })),
            "no acknowledgement retries delivery"
        );
        let debug = format!("{plan:?}");
        assert!(!debug.contains("private chain name"));
        assert!(!debug.contains("private title and goal"));
        for effect in plan {
            notifications.completed(effect);
        }
        assert!(
            !notifications
                .plan(&publication)
                .iter()
                .any(|effect| matches!(effect, Notification::Violation { .. }))
        );
        notifications.completed(Notification::Clear);
        assert!(
            notifications
                .plan(&publication)
                .iter()
                .any(|effect| matches!(effect, Notification::Violation { .. }))
        );
    }
    #[test]
    fn tray_composition_preserves_hook_warning_tooltip_and_pending_badge_priority() {
        let mut coordinator = Coordinator::default();
        coordinator.handle(Event::Selfreg(Box::new(publication())));
        let presentation = coordinator.tray(TrayInput {
            now_ms: 0,
            opening: true,
            hooks_degraded: true,
            stop_reason: None,
            timed: quartz_schema::timed::TimedPolicies {
                pause_until_utc_ms: Some(100),
                ..Default::default()
            },
            locale: None,
        });
        assert_eq!(presentation.state.icon, tray::TrayIconState::Warning);
        assert_eq!(
            presentation.state.tooltip,
            crate::tray_tooltip::TrayTooltip::Paused {
                until_utc_ms: 100,
                hour_cycle: None
            }
        );
        assert!(presentation.selfreg.is_some());
        assert_eq!(
            presentation.state.badge,
            crate::tray_tooltip::SelfregIndicator::Pending { count: 1 }.badge()
        );
    }
    #[test]
    fn next_wait_uses_earliest_deadline_and_sleeps_indefinitely_without_deadlines() {
        use std::time::Duration;
        assert_eq!(next_wait(None, None, None), None);
        for earliest in 0..3 {
            let mut waits = [Some(Duration::from_secs(60)); 3];
            *waits.get_mut(earliest).expect("deadline slot") = Some(Duration::from_secs(2));
            assert_eq!(
                next_wait(
                    *waits.first().expect("logical day"),
                    *waits.get(1).expect("prewarm"),
                    *waits.get(2).expect("resident")
                ),
                Some(Duration::from_secs(2))
            );
            *waits.get_mut(earliest).expect("deadline slot") = Some(Duration::ZERO);
            assert_eq!(
                next_wait(
                    *waits.first().expect("logical day"),
                    *waits.get(1).expect("prewarm"),
                    *waits.get(2).expect("resident")
                ),
                Some(Duration::ZERO)
            );
        }
        assert_eq!(
            next_wait(None, Some(Duration::from_secs(3)), None),
            Some(Duration::from_secs(3))
        );
    }
}
