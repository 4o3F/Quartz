//! Database actor; each continuation requires observable flush progress.

use super::{
    COMMIT_HEADROOM, DatabaseCommand, Feedback, MainCommand, MainPort, SendDuringShutdown,
    SendMainCommandError,
};
use crate::{
    core::sources::{ClockReader, ReadClockError},
    persistence::{
        CheckpointCollection, FlushProgress, FlushWritesError, Persistence, PersistenceOutcome,
        PersistenceResult, PersistenceState, QueueShutdown,
    },
    rules::registry::{RegistryResult, RegistryShell, RunRegistryCommandError},
    store::Store,
};
use crossbeam_channel::{Receiver, Sender};
use quartz_domain::{
    capture::{AdvanceTimeError, MonoInstant, Timestamp},
    rules::registry::RegistryCommand,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub(crate) enum RunDatabaseLoopError {
    #[snafu(display("could not refresh committed category references"))]
    RefreshReferences {
        source: crate::store::rules::LoadRulesError,
    },
    #[snafu(display("could not read database worker clock"))]
    Clock { source: ReadClockError },
    #[snafu(display("database command channel disconnected"))]
    Receive,
    #[snafu(display("could not publish database state"))]
    Publish { source: SendMainCommandError },
    #[snafu(display("capture feedback channel disconnected"))]
    Feedback,
    #[snafu(display("{source}"))]
    Stalled { source: FlushWritesError },
    #[snafu(display("query connection could not be returned to the database loop"))]
    Query { source: crate::query::RunQueryError },
    #[snafu(display("could not shut down database worker"))]
    Shutdown { source: Box<ShutdownDatabaseError> },
    #[snafu(display("could not initialize selfreg state"))]
    Selfreg {
        source: Box<crate::core::app::selfreg::Error>,
    },
    #[snafu(display("could not publish monitor plan"))]
    Monitor {
        source: crate::core::app::SelfregAdmissionError,
    },
    #[snafu(display("committed selfreg rule publication failed"))]
    SelfregPublication,
}
impl From<SendMainCommandError> for RunDatabaseLoopError {
    fn from(source: SendMainCommandError) -> Self {
        Self::Publish { source }
    }
}
#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub(crate) enum ShutdownDatabaseError {
    #[snafu(display("database shutdown exceeded its deadline"))]
    Deadline,
    #[snafu(display("could not read shutdown clock"))]
    Clock { source: ReadClockError },
    #[snafu(display("shutdown clock precedes the observed shutdown event"))]
    Time { source: AdvanceTimeError },
    #[snafu(display("could not publish shutdown state"))]
    Publish { source: SendMainCommandError },
    #[snafu(display("database final transaction failed"))]
    Flush {
        source: crate::store::capture::ExecuteCaptureBatchError,
    },
    #[snafu(display("database retained failed writes at shutdown"))]
    RetainedWrites,
    #[snafu(display("{source}"))]
    Stalled { source: FlushWritesError },
    #[snafu(display("could not acknowledge database shutdown"))]
    Feedback,
}
impl From<SendMainCommandError> for ShutdownDatabaseError {
    fn from(source: SendMainCommandError) -> Self {
        Self::Publish { source }
    }
}

/// Tracks whether the one-shot startup title-retention purge has executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StartupPurge {
    Pending,
    Done,
}

pub(super) struct DatabaseLoop {
    pub deadline_requests: Receiver<Vec<super::deadlines::ProtocolDeadline>>,
    pub capture_committed: super::selfreg::CaptureBarrier,
    pub deferred_monitors: std::collections::VecDeque<super::SelfregRequest>,
    pub selfreg: Option<super::selfreg::Selfreg>,
    pub external:
        Option<crate::selfreg_external::Registry<crate::selfreg_external::PlatformSecrets>>,
    pub selfreg_requests: Receiver<super::SelfregRequest>,
    pub selfreg_updates: tokio::sync::watch::Sender<()>,
    pub hotkey_status: super::HotkeyStatus,
    pub toast_feedback: Option<quartz_protocol::selfreg::ToastFeedback>,
    pub monitor: super::MonitorPublisher,
    // Release any active read snapshot before closing the writer connection.
    pub runner: crate::query::runner::QueryRunner,
    pub store: Store,
    pub registry: RegistryShell,
    pub persistence: Persistence,
    pub writes: Receiver<DatabaseCommand>,
    pub user_writes: Receiver<crate::persistence::dispatch::WriteCommand>,
    pub queries: Receiver<crate::query::dispatch::QueryCommand>,
    pub versions: crate::query::versions::VersionPublisher,
    pub feedback: Sender<Feedback>,
    pub main: MainPort,
    pub clock: Arc<dyn ClockReader>,
    pub startup_purge: StartupPurge,
    pub title_purge_queued: Arc<std::sync::atomic::AtomicBool>,
}
enum ExternalAdmission {
    Execute(Box<super::selfreg::Request>),
    Reply(serde_json::Value),
}
enum DatabaseInput {
    Deadlines(Vec<super::deadlines::ProtocolDeadline>),
    Selfreg(super::SelfregRequest),
    Write(Option<DatabaseCommand>),
    Query(crate::query::dispatch::QueryCommand),
    UserWrite(crate::persistence::dispatch::WriteCommand),
    Versions(crate::query::versions::VersionCommand),
}
enum DatabaseProgress {
    Continue,
    Ended,
}
enum DrainProgress {
    Drained,
    Waiting,
}
impl DatabaseLoop {
    fn deadline_commands(
        &mut self,
        mut deadlines: Vec<super::deadlines::ProtocolDeadline>,
    ) -> Result<(), RunDatabaseLoopError> {
        use super::{SelfregIntent, SelfregPublication, selfreg};
        deadlines.sort_by(super::deadlines::ProtocolDeadline::order);
        for deadline in deadlines {
            if self.main.sender.is_stopped() || self.persistence.writer().shutdown().is_some() {
                break;
            }
            if let Some(deadline) = self.persistence.next_deadline()
                && self.wait_duration(deadline)?.is_zero()
            {
                let now = self
                    .now()
                    .map_err(|source| RunDatabaseLoopError::Clock { source })?;
                self.flush_and_publish(now)?;
            }
            let Some(service) = &self.selfreg else {
                continue;
            };
            let snapshot = service
                .snapshot()
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(source),
                })?;
            if !deadline.is_current(&snapshot.ctdp) {
                continue;
            }
            if let super::deadlines::DeadlineOccurrence::Monitor(due) = &deadline.occurrence {
                use quartz_domain::selfreg::signal::{Evidence, Signal, SignalKind, SignalSource};
                let (reply, _receiver) = crossbeam_channel::bounded(1);
                self.selfreg_command(super::SelfregRequest {
                    action: super::SelfregAction::Monitor(Box::new(selfreg::MonitorCandidate {
                        kind: due.kind,
                        task: Some(due.task.clone()),
                        committed_ids: None,
                        barrier: selfreg::CaptureBarrier {
                            run: quartz_domain::capture::RunId::new(due.run),
                            sequence: due.sequence,
                        },
                        first: quartz_domain::capture::RowId::from_persisted(due.first),
                        last: quartz_domain::capture::RowId::from_persisted(due.last),
                        signal: Signal {
                            source: SignalSource::Monitor,
                            kind: SignalKind::ReportSuspected,
                            object: Some(deadline.uuid.clone()),
                            at: due.at,
                            request_uuid: due.request_uuid.clone(),
                            evidence: Evidence::None,
                        },
                        expected_version: snapshot.last_event_id,
                    })),
                    reply,
                })?;
                continue;
            }
            let context =
                self.selfreg_context()
                    .map_err(|source| RunDatabaseLoopError::Selfreg {
                        source: Box::new(source),
                    })?;
            let request = selfreg::Request {
                uuid: deadline.request_uuid(),
                expected_version: snapshot.last_event_id,
                command: selfreg::Command::Deadline(deadline.clone()),
            };
            self.store.limit_write_wait(COMMIT_HEADROOM);
            let result = self.store.with_selfreg_writer(|connection| {
                self.selfreg
                    .as_mut()
                    .ok_or(selfreg::Error::Disabled)?
                    .handle(connection, &mut self.registry, request, &context)
            });
            self.store.limit_write_wait(Duration::MAX);
            let intent = match deadline.occurrence {
                super::deadlines::DeadlineOccurrence::Task { .. } => SelfregIntent::TaskReady,
                super::deadlines::DeadlineOccurrence::Reservation { .. } => SelfregIntent::Notify,
                super::deadlines::DeadlineOccurrence::Monitor(_) => SelfregIntent::Notify,
            };
            let publication = match result {
                Ok(outcome) => outcome
                    .publication
                    .map(|publication| (publication.snapshot, intent)),
                Err(selfreg::Error::NotDue) => Some((snapshot, SelfregIntent::Snapshot)),
                Err(selfreg::Error::StaleDeadline | selfreg::Error::Disabled) => None,
                Err(
                    selfreg::Error::HistoryIncomplete
                    | selfreg::Error::RequestDeleted
                    | selfreg::Error::Ctdp {
                        source:
                            quartz_domain::selfreg::ctdp::Error::Archived
                            | quartz_domain::selfreg::ctdp::Error::UnknownObject,
                    },
                ) => {
                    tracing::info!(object = %deadline.uuid, "discarded selfreg deadline for an unavailable object");
                    None
                }
                Err(source) => {
                    return Err(RunDatabaseLoopError::Selfreg {
                        source: Box::new(source),
                    });
                }
            };
            if let Some((snapshot, intent)) = publication {
                let publication =
                    SelfregPublication::enabled(snapshot, intent).map_err(|source| {
                        RunDatabaseLoopError::Selfreg {
                            source: Box::new(source),
                        }
                    })?;
                self.publish_selfreg(publication)?;
            }
        }
        Ok(())
    }
    fn publish_selfreg(
        &mut self,
        mut publication: super::SelfregPublication,
    ) -> Result<(), RunDatabaseLoopError> {
        publication.settings =
            self.store
                .selfreg_settings()
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(super::selfreg::Error::Storage {
                        source: crate::store::selfreg::Error::Setting { source },
                    }),
                })?;
        if publication.pending_count > 0
            && let Some(snapshot) = &publication.snapshot
        {
            for object in snapshot
                .ctdp
                .chains()
                .keys()
                .chain(snapshot.ctdp.reservations().keys())
            {
                for pending in snapshot.ctdp.pending(object).map_err(|source| {
                    RunDatabaseLoopError::Selfreg {
                        source: Box::new(super::selfreg::Error::Ctdp { source }),
                    }
                })? {
                    match self.store.with_selfreg_writer(|connection| {
                        crate::store::selfreg::notice::read(connection, pending)
                    }) {
                        Ok(Some(observation)) => {
                            publication
                                .toast_observations
                                .insert(pending.metadata.request_uuid.clone(), observation);
                        }
                        Ok(None) => {}
                        Err(error) => tracing::warn!(%error, "could not read notification facts"),
                    }
                }
            }
        }
        let deadlines = if publication.snapshot.is_some() {
            match &self.selfreg {
                Some(service) => self
                    .store
                    .with_selfreg_writer(|connection| service.deadlines(connection))
                    .map_err(|source| RunDatabaseLoopError::Selfreg {
                        source: Box::new(source),
                    })?,
                None => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let monitoring = publication
            .snapshot
            .as_ref()
            .map(|snapshot| {
                super::selfreg::monitor::Plan::build(
                    &mut self.store,
                    snapshot,
                    self.registry.snapshots().load(),
                )
            })
            .transpose()
            .map_err(|source| RunDatabaseLoopError::Selfreg {
                source: Box::new(source),
            })?;
        if monitoring
            .as_ref()
            .is_some_and(super::selfreg::monitor::Plan::is_active)
        {
            self.persistence.enable_monitor_evidence();
        } else {
            self.persistence.disable_monitor_evidence();
        }
        self.monitor
            .publish(super::MonitorPlan {
                monitoring,
                version: publication.version,
                snapshot: publication.snapshot.clone(),
                deadlines,
            })
            .map_err(|source| RunDatabaseLoopError::Monitor { source })?;
        self.main.send(MainCommand::Selfreg(publication))?;
        self.selfreg_updates.send_replace(());
        Ok(())
    }

    fn refresh_monitoring(&mut self) -> Result<(), RunDatabaseLoopError> {
        if let Some(service) = &self.selfreg {
            let snapshot = service
                .snapshot()
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(source),
                })?;
            let publication =
                super::SelfregPublication::enabled(snapshot, super::SelfregIntent::Snapshot)
                    .map_err(|source| RunDatabaseLoopError::Selfreg {
                        source: Box::new(source),
                    })?;
            self.publish_selfreg(publication)?;
        }
        Ok(())
    }

    fn refresh_selfreg(
        &mut self,
    ) -> Result<Option<super::SelfregPublication>, super::selfreg::Error> {
        if self.store.selfreg_enabled()? {
            if self.selfreg.is_none() {
                let service = self
                    .store
                    .with_selfreg_writer(super::selfreg::Selfreg::load)?;
                let snapshot = service.snapshot()?;
                let mut publication =
                    super::SelfregPublication::enabled(snapshot, super::SelfregIntent::Snapshot)?;
                if publication.pending_count > 0 {
                    publication.intent = super::SelfregIntent::Notify;
                }
                self.selfreg = Some(service);
                return Ok(Some(publication));
            }
        } else if let Some(service) = self.selfreg.take() {
            return Ok(Some(super::SelfregPublication::disabled(
                service.snapshot()?.last_event_id,
            )));
        }
        Ok(None)
    }

    fn sync_selfreg(&mut self) -> Result<(), RunDatabaseLoopError> {
        if let Some(publication) =
            self.refresh_selfreg()
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(source),
                })?
        {
            self.publish_selfreg(publication)?;
        }
        Ok(())
    }

    fn selfreg_context(
        &mut self,
    ) -> Result<quartz_domain::selfreg::ctdp::Context, super::selfreg::Error> {
        use crate::query::{RunQueryError, calendar::DayCalendar};
        use quartz_domain::selfreg::{ctdp, signal::UtcMillis};
        let at = self
            .now()
            .map_err(|source| super::selfreg::Error::ReadClock { source })?
            .utc
            .get();
        let offset =
            self.store
                .day_start_offset()
                .map_err(|source| super::selfreg::Error::Storage {
                    source: crate::store::selfreg::Error::Setting { source },
                })?;
        let zone = RunQueryError::system_time_zone(jiff::tz::TimeZone::try_system)
            .map_err(|source| super::selfreg::Error::Context { source })?;
        let date = DayCalendar::current_date_in_zone(at, offset, zone.clone())
            .map_err(|source| super::selfreg::Error::Context { source })?;
        let range = DayCalendar::range_in_zone(date, offset, zone)
            .map_err(|source| super::selfreg::Error::Context { source })?;
        Ok(ctdp::Context {
            at: UtcMillis::new(at.as_millisecond()),
            logical_day: ctdp::LogicalDay {
                date: date.to_string(),
                start: UtcMillis::new(range.start),
                end: UtcMillis::new(range.end),
            },
        })
    }

    fn activate_toast(
        &mut self,
        activation: super::selfreg::toast::Activation,
    ) -> Result<(super::SelfregResponse, Option<super::SelfregPublication>), super::selfreg::Error>
    {
        use super::{
            AdmittedSelfregAction, SelfregIntent, SelfregPublication, SelfregResponse, selfreg,
        };
        use crate::store::selfreg::Enablement;
        let Some(service) = &self.selfreg else {
            tracing::info!("ignored toast activation while selfreg is disabled");
            return Ok((
                SelfregResponse::State {
                    mode: Enablement::Disabled,
                    version: 0,
                },
                None,
            ));
        };
        let snapshot = service.snapshot()?;
        match activation.action {
            selfreg::toast::Action::JudgeFail => {
                let event_id = self.store.with_selfreg_writer(|connection| {
                    crate::store::selfreg::suspect_event_id(
                        connection,
                        &activation.chain,
                        activation.event.as_str(),
                    )
                });
                let request = event_id
                    .map_err(selfreg::Error::from)
                    .and_then(|id| activation.fail_request(id));
                let result = request.and_then(|request| {
                    self.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(request)))
                });
                match result {
                    Ok((response, publication)) => {
                        self.toast_feedback =
                            Some(quartz_protocol::selfreg::ToastFeedback::Handled);
                        let publication = match publication {
                            Some(publication) => publication,
                            None => SelfregPublication::enabled(
                                self.selfreg
                                    .as_ref()
                                    .ok_or(selfreg::Error::Disabled)?
                                    .snapshot()?,
                                SelfregIntent::Snapshot,
                            )?,
                        };
                        return Ok((response, Some(publication)));
                    }
                    Err(
                        selfreg::Error::VersionConflict { .. }
                        | selfreg::Error::Ctdp { .. }
                        | selfreg::Error::Focus {
                            kind:
                                quartz_protocol::ErrorKind::BadRequest
                                | quartz_protocol::ErrorKind::SelfregPreviewStale
                                | quartz_protocol::ErrorKind::VersionConflict { .. },
                        },
                    ) => {}
                    Err(error) => return Err(error),
                }
            }
            selfreg::toast::Action::OpenReview | selfreg::toast::Action::OpenAllow
                if activation.is_pending(&snapshot) =>
            {
                let mut publication =
                    SelfregPublication::enabled(snapshot, SelfregIntent::OpenReview)?;
                let version = publication.version;
                publication.review = Some(activation);
                return Ok((
                    SelfregResponse::State {
                        mode: Enablement::Enabled,
                        version,
                    },
                    Some(publication),
                ));
            }
            selfreg::toast::Action::OpenReview | selfreg::toast::Action::OpenAllow => {}
        }
        tracing::info!("ignored handled or expired toast activation");
        self.toast_feedback = Some(quartz_protocol::selfreg::ToastFeedback::Expired);
        let version = snapshot.last_event_id;
        let mut publication = SelfregPublication::enabled(snapshot, SelfregIntent::ToastExpired)?;
        if matches!(
            activation.action,
            selfreg::toast::Action::OpenReview | selfreg::toast::Action::OpenAllow
        ) {
            publication.review = Some(activation);
        }
        Ok((
            SelfregResponse::State {
                mode: Enablement::Enabled,
                version,
            },
            Some(publication),
        ))
    }

    fn execute_selfreg(
        &mut self,
        action: super::AdmittedSelfregAction,
    ) -> Result<(super::SelfregResponse, Option<super::SelfregPublication>), super::selfreg::Error>
    {
        use super::{
            AdmittedSelfregAction, SelfregIntent, SelfregPublication, SelfregResponse, selfreg,
        };
        use crate::store::selfreg::Enablement;
        match action {
            AdmittedSelfregAction::Tray(request) => {
                let snapshot = self
                    .selfreg
                    .as_ref()
                    .ok_or(selfreg::Error::Disabled)?
                    .snapshot()?;
                let context = self.selfreg_context()?;
                let request = request.prepare(&snapshot, &context)?;
                self.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(request)))
            }
            AdmittedSelfregAction::Toast(call) => {
                let result = self.activate_toast(call.activation);
                if let Some(reply) = call.reply {
                    let body = result
                        .as_ref()
                        .map(|_| serde_json::json!({"accepted":true}))
                        .map_err(|_| {
                            quartz_protocol::ProtocolError::new(
                                quartz_protocol::ErrorKind::Internal,
                            )
                        });
                    let _ = reply.send(body);
                }
                result
            }
            AdmittedSelfregAction::Hotkey(request) => {
                let settings =
                    self.store
                        .selfreg_settings()
                        .map_err(|source| selfreg::Error::Storage {
                            source: crate::store::selfreg::Error::Setting { source },
                        })?;
                let snapshot = self
                    .selfreg
                    .as_ref()
                    .ok_or(selfreg::Error::Disabled)?
                    .snapshot()?;
                let object = request
                    .chain
                    .to_string()
                    .parse()
                    .expect("canonical chain uuid");
                if settings.hotkey_chain.as_ref() != Some(&request.chain)
                    || !snapshot.ctdp.chains().get(&object).is_some_and(|chain| {
                        chain.status == quartz_domain::selfreg::ctdp::DefinitionStatus::Active
                    })
                {
                    return self.execute_selfreg(AdmittedSelfregAction::HotkeyHint);
                }
                let context = self.selfreg_context()?;
                let command = request.prepare(&snapshot, &context)?;
                self.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(command)))
            }
            AdmittedSelfregAction::HotkeyHint => {
                let snapshot = self
                    .selfreg
                    .as_ref()
                    .ok_or(selfreg::Error::Disabled)?
                    .snapshot()?;
                let version = snapshot.last_event_id;
                let publication =
                    SelfregPublication::enabled(snapshot, SelfregIntent::HotkeyChainMissing)?;
                Ok((
                    SelfregResponse::State {
                        mode: Enablement::Enabled,
                        version,
                    },
                    Some(publication),
                ))
            }
            AdmittedSelfregAction::FocusPreview(call) => {
                let crate::ipc::selfreg::focus::PreviewCall { request, reply } = *call;
                let result = self.selfreg_context().and_then(|context| {
                    self.selfreg
                        .as_mut()
                        .ok_or(selfreg::Error::Disabled)?
                        .preview_focus(&mut self.store, &self.registry, request, &context)
                });
                match result {
                    Ok(input) => {
                        self.runner
                            .start_focus(&mut self.store, input, reply)
                            .map_err(|source| selfreg::Error::PolicyQuery { source })?;
                    }
                    Err(error) => {
                        let _ = reply.send(Err(crate::ipc::selfreg::focus::protocol_error(error)));
                    }
                }
                Ok((
                    SelfregResponse::State {
                        mode: Enablement::Enabled,
                        version: 0,
                    },
                    None,
                ))
            }
            AdmittedSelfregAction::PolicyEvaluate(call) => {
                let crate::ipc::selfreg::policy::EvaluateCall { request, reply } = *call;
                let result = self.selfreg_context().and_then(|context| {
                    let zone = crate::query::RunQueryError::system_time_zone(
                        jiff::tz::TimeZone::try_system,
                    )
                    .map_err(|source| selfreg::Error::PolicyQuery { source })?;
                    self.selfreg
                        .as_ref()
                        .ok_or(selfreg::Error::Disabled)?
                        .policy_evaluation(request, &context, zone)
                });
                match result {
                    Ok(input) => {
                        self.runner
                            .start_policy(
                                &mut self.store,
                                self.selfreg.as_ref().ok_or(selfreg::Error::Disabled)?,
                                input,
                                self.registry.snapshots().load(),
                                reply,
                            )
                            .map_err(|source| selfreg::Error::PolicyQuery { source })?;
                    }
                    Err(error) => {
                        let _ = reply.send(Err(crate::ipc::selfreg::focus::protocol_error(error)));
                    }
                }
                Ok((
                    SelfregResponse::State {
                        mode: Enablement::Enabled,
                        version: 0,
                    },
                    None,
                ))
            }
            AdmittedSelfregAction::Read(call) => {
                let crate::ipc::selfreg::ReadCall { request, reply } = *call;
                let result = self
                    .selfreg_context()
                    .map_err(crate::ipc::selfreg::internal)
                    .and_then(|context| {
                        if let crate::ipc::selfreg::ReadRequest::Preview(request) = request {
                            return self
                                .selfreg
                                .as_mut()
                                .ok_or_else(|| {
                                    crate::ipc::selfreg::error(
                                        quartz_protocol::ErrorKind::SelfregDisabled,
                                    )
                                })?
                                .preview_policy(request, &context)
                                .map_err(crate::ipc::selfreg::focus::protocol_error)
                                .and_then(crate::ipc::selfreg::json);
                        }
                        let snapshot = self
                            .selfreg
                            .as_ref()
                            .map(selfreg::Selfreg::snapshot)
                            .transpose()
                            .map_err(crate::ipc::selfreg::internal)?;
                        if let crate::ipc::selfreg::ReadRequest::Snapshot(instance_id) = request {
                            let mut response = crate::ipc::selfreg::read_snapshot(
                                &mut self.store,
                                snapshot.as_deref(),
                                &context,
                                instance_id,
                            )?;
                            response.hotkey_status = self
                                .hotkey_status
                                .lock()
                                .expect("bounded hotkey status lock")
                                .clone();
                            response.toast_feedback = self.toast_feedback;
                            return crate::ipc::selfreg::json(response);
                        }
                        request.execute(&mut self.store, snapshot, &context)
                    });
                let _ = reply.send(result);
                Ok((
                    SelfregResponse::State {
                        mode: if self.selfreg.is_some() {
                            Enablement::Enabled
                        } else {
                            Enablement::Disabled
                        },
                        version: 0,
                    },
                    None,
                ))
            }
            AdmittedSelfregAction::Monitor(candidate) => {
                let request = selfreg::Request {
                    uuid: candidate.signal.request_uuid.clone(),
                    expected_version: candidate.expected_version,
                    command: selfreg::Command::Monitor(candidate),
                };
                self.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(request)))
            }
            AdmittedSelfregAction::SetEnabled(mode) => {
                let publication = match mode {
                    Enablement::Enabled => {
                        let loaded = if self.selfreg.is_none() {
                            Some(self.store.with_selfreg_writer(selfreg::Selfreg::load)?)
                        } else {
                            None
                        };
                        self.store.set_selfreg_enabled(mode)?;
                        if let Some(service) = loaded {
                            let snapshot = service.snapshot()?;
                            self.selfreg = Some(service);
                            let mut publication =
                                SelfregPublication::enabled(snapshot, SelfregIntent::Snapshot)?;
                            if publication.pending_count > 0 {
                                publication.intent = SelfregIntent::Notify;
                            }
                            Some(publication)
                        } else {
                            None
                        }
                    }
                    Enablement::Disabled => {
                        self.store.set_selfreg_enabled(mode)?;
                        while let Some(request) = self.deferred_monitors.pop_front() {
                            let _ = request.reply.try_send(Err(selfreg::Error::Disabled));
                        }
                        self.selfreg
                            .take()
                            .map(|service| {
                                service.snapshot().map(|snapshot| {
                                    SelfregPublication::disabled(snapshot.last_event_id)
                                })
                            })
                            .transpose()?
                    }
                };
                let version = match &publication {
                    Some(publication) => publication.version,
                    None => self
                        .store
                        .with_selfreg_writer(crate::store::selfreg::last_event_id)?,
                };
                Ok((SelfregResponse::State { mode, version }, publication))
            }
            AdmittedSelfregAction::Execute(request) => {
                if self.selfreg.is_none() {
                    return Err(selfreg::Error::Disabled);
                }
                let context = self.selfreg_context()?;
                let service = self.selfreg.as_mut().ok_or(selfreg::Error::Disabled)?;
                let outcome = self.store.with_selfreg_writer(|connection| {
                    service.handle(connection, &mut self.registry, *request, &context)
                })?;
                let publication = outcome
                    .publication
                    .map(|committed| {
                        let mut publication = SelfregPublication::enabled(
                            committed.snapshot,
                            SelfregIntent::Snapshot,
                        )?;
                        publication.reset_notices = committed.reset_notices;
                        if publication.pending_count > 0 {
                            publication.intent = SelfregIntent::Notify;
                        }
                        Ok::<_, selfreg::Error>(publication)
                    })
                    .transpose()?;
                Ok((SelfregResponse::Receipt(outcome.receipt), publication))
            }
            AdmittedSelfregAction::OpenReview => {
                let snapshot = self
                    .selfreg
                    .as_ref()
                    .ok_or(selfreg::Error::Disabled)?
                    .snapshot()?;
                let publication = SelfregPublication::enabled(snapshot, SelfregIntent::OpenReview)?;
                Ok((
                    SelfregResponse::State {
                        mode: Enablement::Enabled,
                        version: publication.version,
                    },
                    Some(publication),
                ))
            }
        }
    }

    fn selfreg_command(
        &mut self,
        mut request: super::SelfregRequest,
    ) -> Result<(), RunDatabaseLoopError> {
        loop {
            if self.main.sender.is_stopped()
                || self.persistence.writer().shutdown().is_some()
                || matches!(self.persistence.state(), PersistenceState::Failed { .. })
            {
                let _ = request.reply.try_send(Err(super::selfreg::Error::Busy));
                return Ok(());
            }
            if self.persistence.state() == PersistenceState::Ready {
                break;
            }
            let now = self
                .now()
                .map_err(|source| RunDatabaseLoopError::Clock { source })?;
            self.flush_and_publish(now)?;
        }
        if !matches!(&request.action, super::SelfregAction::SetEnabled(_)) {
            self.sync_selfreg()?;
        }
        if let super::SelfregAction::Monitor(candidate) = &mut request.action {
            let validation = candidate.validate().and_then(|()| {
                if self.selfreg.is_none() {
                    Err(super::selfreg::Error::Disabled)
                } else if self.capture_committed.run != candidate.barrier.run {
                    Err(super::selfreg::Error::StaleCapture)
                } else {
                    Ok(())
                }
            });
            if let Err(error) = validation {
                let _ = request.reply.try_send(Err(error));
                return Ok(());
            }
            if let Some(task) = &candidate.task {
                let snapshot = self
                    .selfreg
                    .as_ref()
                    .ok_or(RunDatabaseLoopError::Selfreg {
                        source: Box::new(super::selfreg::Error::Disabled),
                    })?
                    .snapshot()
                    .map_err(|source| RunDatabaseLoopError::Selfreg {
                        source: Box::new(source),
                    })?;
                let current = candidate.signal.object.as_ref().and_then(|id| snapshot.ctdp.chains().get(id))
                    .is_some_and(|chain| chain.generation == task.generation && matches!(&chain.phase,
                        quartz_domain::selfreg::ctdp::ChainPhase::Running(session) if session.request_uuid == task.session));
                let metadata_version = self.store.selfreg_metadata_version().map_err(|source| {
                    RunDatabaseLoopError::Selfreg {
                        source: Box::new(source.into()),
                    }
                })?;
                if !current
                    || task.rule_epoch != self.registry.snapshots().load().epoch().get()
                    || task.metadata_version != metadata_version
                {
                    let _ = request
                        .reply
                        .try_send(Err(super::selfreg::Error::StaleMonitor));
                    return Ok(());
                }
                candidate.expected_version = snapshot.last_event_id;
            }
            if candidate.kind == super::selfreg::CaptureFactKind::Availability {
                candidate.committed_ids = self.persistence.availability_evidence(
                    candidate.barrier.run,
                    candidate.first,
                    candidate.last,
                );
            }
            let facts = self
                .store
                .with_selfreg_writer(|connection| match candidate.kind {
                    super::selfreg::CaptureFactKind::Interval => {
                        crate::store::selfreg::capture_evidence(
                            connection,
                            candidate.barrier.run,
                            candidate.first,
                            candidate.last,
                        )
                    }
                    super::selfreg::CaptureFactKind::Availability => {
                        match candidate.committed_ids {
                            Some((first, last)) => crate::store::selfreg::availability_evidence(
                                connection,
                                candidate.barrier.run,
                                first,
                                last,
                            ),
                            None => Ok(None),
                        }
                    }
                })
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(source.into()),
                })?;
            if !self.capture_committed.admits(candidate.barrier) || facts.is_none() {
                if self.deferred_monitors.len() == super::SELFREG_REQUEST_CAPACITY {
                    let _ = request.reply.try_send(Err(super::selfreg::Error::Busy));
                } else {
                    self.deferred_monitors.push_back(request);
                }
                return Ok(());
            }
        }
        use super::{AdmittedSelfregAction, SelfregAction};
        let mut focus = None;
        let mut policy = None;
        let mut external_call = None;
        let action = match request.action {
            SelfregAction::External(call) => {
                let result = self.prepare_external(&call.request);
                match result {
                    Ok(ExternalAdmission::Execute(command)) => {
                        external_call = Some(call);
                        AdmittedSelfregAction::Execute(command)
                    }
                    Ok(ExternalAdmission::Reply(body)) => {
                        let _ = call.reply.send(Ok(body));
                        return Ok(());
                    }
                    Err(error) => {
                        let _ = call.reply.send(Err(error));
                        return Ok(());
                    }
                }
            }
            SelfregAction::Focus(call) => {
                match super::selfreg::Selfreg::wire_request(call.request.clone()) {
                    Ok(command) => {
                        focus = Some(call);
                        AdmittedSelfregAction::Execute(Box::new(command))
                    }
                    Err(error) => {
                        let _ = call
                            .reply
                            .send(Err(crate::ipc::selfreg::focus::protocol_error(error)));
                        return Ok(());
                    }
                }
            }
            SelfregAction::Policy(call) => {
                match super::selfreg::Selfreg::policy_request(call.request.clone()) {
                    Ok(command) => {
                        policy = Some(call);
                        AdmittedSelfregAction::Execute(Box::new(command))
                    }
                    Err(error) => {
                        let _ = call
                            .reply
                            .send(Err(crate::ipc::selfreg::focus::protocol_error(error)));
                        return Ok(());
                    }
                }
            }
            SelfregAction::Tray(request) => AdmittedSelfregAction::Tray(request),
            SelfregAction::Toast(call) => AdmittedSelfregAction::Toast(call),
            SelfregAction::FocusPreview(call) => AdmittedSelfregAction::FocusPreview(call),
            SelfregAction::PolicyEvaluate(call) => AdmittedSelfregAction::PolicyEvaluate(call),
            SelfregAction::Hotkey(request) => AdmittedSelfregAction::Hotkey(request),
            SelfregAction::HotkeyHint => AdmittedSelfregAction::HotkeyHint,
            SelfregAction::Read(call) => AdmittedSelfregAction::Read(call),
            SelfregAction::Execute(request) => AdmittedSelfregAction::Execute(request),
            SelfregAction::SetEnabled(mode) => AdmittedSelfregAction::SetEnabled(mode),
            SelfregAction::OpenReview => AdmittedSelfregAction::OpenReview,
            SelfregAction::Monitor(candidate) => AdmittedSelfregAction::Monitor(candidate),
        };
        self.store.limit_write_wait(COMMIT_HEADROOM);
        let result = self.execute_selfreg(action);
        self.store.limit_write_wait(Duration::MAX);
        match result {
            Ok((response, publication)) => {
                let published = if let Some(publication) = publication {
                    self.publish_selfreg(publication)
                        .and_then(|()| self.publish_versions())
                } else {
                    Ok(())
                };
                if let Some(call) = focus {
                    let value = match &response {
                        super::SelfregResponse::Receipt(receipt) if published.is_ok() => {
                            super::selfreg::focus::response(&call.request, receipt)
                        }
                        _ => Err(crate::ipc::selfreg::error(
                            quartz_protocol::ErrorKind::Internal,
                        )),
                    };
                    let _ = call.reply.send(value);
                }
                if let Some(call) = policy {
                    let value = match &response {
                        super::SelfregResponse::Receipt(receipt) if published.is_ok() => {
                            super::selfreg::policy::response(receipt)
                        }
                        _ => Err(crate::ipc::selfreg::error(
                            quartz_protocol::ErrorKind::Internal,
                        )),
                    };
                    let _ = call.reply.send(value);
                }
                if let Some(call) = external_call {
                    let value = match &response {
                        super::SelfregResponse::Receipt(receipt) if published.is_ok() => {
                            crate::ipc::selfreg::signal::response(&call.request, receipt)
                        }
                        _ => Err(crate::ipc::selfreg::error(
                            quartz_protocol::ErrorKind::Internal,
                        )),
                    };
                    let _ = call.reply.send(value);
                }
                let _ = request.reply.try_send(Ok(response));
                published?;
            }
            Err(error) => {
                let committed_failure =
                    matches!(error, super::selfreg::Error::PublishCommitted { .. });
                if let Some(call) = focus {
                    let _ = call
                        .reply
                        .send(Err(crate::ipc::selfreg::focus::protocol_error(error)));
                } else if let Some(call) = policy {
                    let _ = call
                        .reply
                        .send(Err(crate::ipc::selfreg::focus::protocol_error(error)));
                } else if let Some(call) = external_call {
                    let _ = call
                        .reply
                        .send(Err(crate::ipc::selfreg::focus::protocol_error(error)));
                } else {
                    let _ = request.reply.try_send(Err(error));
                }
                if committed_failure {
                    return Err(RunDatabaseLoopError::SelfregPublication);
                }
            }
        }
        Ok(())
    }

    fn prepare_external(
        &mut self,
        request: &crate::ipc::selfreg::signal::Request,
    ) -> Result<ExternalAdmission, quartz_protocol::ProtocolError> {
        use crate::ipc::selfreg::{error, internal};
        let now = self.now().map_err(internal)?;
        if self.external.is_none() {
            self.external = Some(
                crate::selfreg_external::Registry::new(
                    crate::selfreg_external::PlatformSecrets::default(),
                )
                .map_err(|e| e.protocol_error())?,
            );
        }
        let registry = self
            .external
            .as_mut()
            .ok_or_else(|| error(quartz_protocol::ErrorKind::Internal))?;
        match request {
            crate::ipc::selfreg::signal::Request::Signal { op, envelope } => {
                let verified = self
                    .store
                    .with_selfreg_writer(|conn| {
                        registry.verify(
                            conn,
                            *op,
                            envelope,
                            crate::selfreg_external::AuthTime {
                                utc_ms: now.utc.get().as_millisecond(),
                                mono: now.mono,
                            },
                        )
                    })
                    .map_err(|e| e.protocol_error())?;
                if self.selfreg.is_none() {
                    return Err(error(quartz_protocol::ErrorKind::SelfregDisabled));
                }
                super::selfreg::external::request(verified)
                    .map(|request| ExternalAdmission::Execute(Box::new(request)))
                    .map_err(crate::ipc::selfreg::focus::protocol_error)
            }
            crate::ipc::selfreg::signal::Request::Sources(request) => {
                if self.selfreg.is_none() {
                    return Err(error(quartz_protocol::ErrorKind::SelfregDisabled));
                }
                self.store
                    .with_selfreg_writer(|conn| {
                        request.execute(conn, registry, now.utc.get().as_millisecond())
                    })
                    .map(ExternalAdmission::Reply)
            }
        }
    }

    fn version_command(
        &mut self,
        command: crate::query::versions::VersionCommand,
    ) -> Result<(), RunDatabaseLoopError> {
        if matches!(command, crate::query::versions::VersionCommand::Refresh)
            && self.store.has_committed_metadata()
        {
            self.registry
                .refresh_category_references(&mut self.store)
                .map_err(|source| RunDatabaseLoopError::RefreshReferences { source })?;
        }
        if let Some(offset) = self
            .versions
            .receive(&mut self.store, command)
            .map_err(|source| RunDatabaseLoopError::Query { source })?
        {
            self.main.send(MainCommand::DayOffsetChanged { offset })?;
        }
        Ok(())
    }
    fn publish_versions(&mut self) -> Result<(), RunDatabaseLoopError> {
        let metadata_changed = self.store.has_committed_metadata();
        if metadata_changed {
            self.registry
                .refresh_category_references(&mut self.store)
                .map_err(|source| RunDatabaseLoopError::RefreshReferences { source })?;
        }
        if let Some(offset) = self
            .versions
            .publish(&mut self.store)
            .map_err(|source| RunDatabaseLoopError::Query { source })?
        {
            self.main.send(MainCommand::DayOffsetChanged { offset })?;
        }
        if metadata_changed {
            self.refresh_monitoring()?;
        }
        Ok(())
    }
    fn checkpoint_collection(&self) -> CheckpointCollection {
        if tracing::enabled!(tracing::Level::DEBUG) {
            CheckpointCollection::Collect
        } else {
            CheckpointCollection::Skip
        }
    }
    fn now(&self) -> Result<Timestamp, ReadClockError> {
        self.clock.read()
    }
    fn publish(&mut self, result: PersistenceResult) -> Result<(), RunDatabaseLoopError> {
        let previous = self.capture_committed.sequence;
        for event in &result.feedback {
            if let quartz_domain::capture::CaptureEvent::Committed(batch) = event {
                self.capture_committed.sequence = self.capture_committed.sequence.max(batch.get());
            }
        }
        self.trace_commit_latency(&result);
        self.publish_versions()?;
        if let Some(error) = result.failure() {
            tracing::error!(%error, "capture write failed");
        }
        self.main.send(MainCommand::Persistence(result.state()))?;
        if !result.feedback.is_empty() {
            self.feedback
                .send(Feedback::Events(result.feedback))
                .map_err(|_| RunDatabaseLoopError::Feedback)?;
        }
        if self.capture_committed.sequence > previous {
            self.release_monitors()?;
        }
        Ok(())
    }
    fn release_monitors(&mut self) -> Result<(), RunDatabaseLoopError> {
        let mut pending = std::mem::take(&mut self.deferred_monitors);
        while let Some(request) = pending.pop_front() {
            self.selfreg_command(request)?;
        }
        Ok(())
    }
    fn trace_commit_latency(&self, result: &PersistenceResult) {
        if !tracing::enabled!(tracing::Level::DEBUG) || result.checkpoints.is_empty() {
            return;
        }
        let committed = match self.now() {
            Ok(at) => at.mono,
            Err(error) => {
                tracing::debug!(%error, "could not sample capture commit clock");
                return;
            }
        };
        for point in &result.checkpoints {
            match point.latency_at(committed) {
                Ok(elapsed) => tracing::debug!(
                    run = point.run.get(),
                    batch = point.batch.get(),
                    output_to_commit_ms = %elapsed.as_millis(),
                    confirmed_mono_ms = point.at.mono.get(),
                    commit_by_mono_ms = point.commit_by_mono.get(),
                    committed_mono_ms = committed.get(),
                    "capture batch committed"
                ),
                Err(error) => {
                    tracing::debug!(%error, "could not measure capture commit latency")
                }
            }
        }
    }
    pub(super) fn run(&mut self) -> Result<(), RunDatabaseLoopError> {
        if let Some(request) = self.persistence.writer().shutdown() {
            return self.shutdown(request);
        }
        self.sync_selfreg()?;
        loop {
            if let Some(request) = self.persistence.writer().shutdown() {
                return self.shutdown(request);
            }
            if let DrainProgress::Drained = self.drain_ready()? {
                continue;
            }
            if let Ok(command) = self.writes.try_recv() {
                if let DatabaseProgress::Ended = self.handle_command(Some(command))? {
                    return Ok(());
                }
                continue;
            }
            if let Some(deadline) = self.persistence.next_deadline()
                && self.wait_duration(deadline)?.is_zero()
            {
                if let DatabaseProgress::Ended = self.handle_command(None)? {
                    return Ok(());
                }
                continue;
            }
            if let Ok(command) = self.user_writes.try_recv() {
                self.write_command(command)?;
                continue;
            }
            if let Ok(command) = self.versions.requests.try_recv() {
                self.version_command(command)?;
                continue;
            }
            if let Ok(deadlines) = self.deadline_requests.try_recv() {
                self.deadline_commands(deadlines)?;
                continue;
            }
            if let Ok(request) = self.selfreg_requests.try_recv() {
                self.selfreg_command(request)?;
                continue;
            }
            if self.runner.is_running() {
                self.runner
                    .step(&mut self.store)
                    .map_err(|source| RunDatabaseLoopError::Query { source })?;
                continue;
            }
            if self.startup_purge == StartupPurge::Pending
                && self.persistence.state() == PersistenceState::Ready
            {
                self.startup_purge = StartupPurge::Done;
                self.run_startup_title_purge()?;
                continue;
            }
            match self.wait_for_input()? {
                DatabaseInput::Deadlines(deadlines) => self.deadline_commands(deadlines)?,
                DatabaseInput::Selfreg(request) => self.selfreg_command(request)?,
                DatabaseInput::Write(command) => {
                    if let DatabaseProgress::Ended = self.handle_command(command)? {
                        return Ok(());
                    }
                }
                DatabaseInput::Query(command) => {
                    self.runner
                        .start(&mut self.store, command, &self.registry, || {
                            #[cfg(windows)]
                            {
                                crate::platform::windows::locale::UserLocale::read()
                                    .map(|locale| locale.first_day_of_week)
                                    .map_err(|_| ())
                            }
                            #[cfg(not(windows))]
                            Err(())
                        })
                        .map_err(|source| RunDatabaseLoopError::Query { source })?;
                }
                DatabaseInput::Versions(command) => self.version_command(command)?,
                DatabaseInput::UserWrite(command) => self.write_command(command)?,
            }
        }
    }
    fn drain_ready(&mut self) -> Result<DrainProgress, RunDatabaseLoopError> {
        if matches!(self.persistence.state(), PersistenceState::Ready) {
            return Ok(DrainProgress::Waiting);
        }
        let now = self
            .now()
            .map_err(|source| RunDatabaseLoopError::Clock { source })?;
        if !self.persistence.is_due(now) {
            return Ok(DrainProgress::Waiting);
        }
        self.flush_and_publish(now)?;
        Ok(
            if matches!(self.persistence.state(), PersistenceState::Failed { .. }) {
                DrainProgress::Waiting
            } else {
                DrainProgress::Drained
            },
        )
    }
    fn flush_and_publish(&mut self, now: Timestamp) -> Result<(), RunDatabaseLoopError> {
        let checkpoints = self.checkpoint_collection();
        let result = self
            .persistence
            .flush_with_clock(&mut self.store, now, checkpoints, || self.clock.read())
            .map_err(|source| RunDatabaseLoopError::Clock { source })?;
        Self::ensure_progress(&result)
            .map_err(|source| RunDatabaseLoopError::Stalled { source })?;
        self.publish(result)
    }
    fn ensure_progress(result: &PersistenceResult) -> Result<(), FlushWritesError> {
        match (result.state(), result.progress) {
            (PersistenceState::Buffered { .. }, FlushProgress::None) => Err(FlushWritesError),
            _ => Ok(()),
        }
    }
    fn wait_for_input(&self) -> Result<DatabaseInput, RunDatabaseLoopError> {
        let wait = match self.persistence.next_deadline() {
            Some(deadline) => self.wait_duration(deadline)?,
            None => Duration::MAX,
        };
        crossbeam_channel::select_biased! {
            recv(self.writes) -> command => command.map(|command| DatabaseInput::Write(Some(command))).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.user_writes) -> command => command.map(DatabaseInput::UserWrite).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.versions.requests) -> command => command.map(DatabaseInput::Versions).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.deadline_requests) -> deadlines => deadlines.map(DatabaseInput::Deadlines).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.selfreg_requests) -> request => request.map(DatabaseInput::Selfreg).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.queries) -> command => match command { Ok(command) => Ok(DatabaseInput::Query(command)), Err(_) => self.wait_for_writes() },
            default(wait) => Ok(DatabaseInput::Write(None)),
        }
    }
    fn wait_for_writes(&self) -> Result<DatabaseInput, RunDatabaseLoopError> {
        let wait = match self.persistence.next_deadline() {
            Some(deadline) => self.wait_duration(deadline)?,
            None => Duration::MAX,
        };
        crossbeam_channel::select_biased! {
            recv(self.writes) -> command => command.map(|command| DatabaseInput::Write(Some(command))).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.user_writes) -> command => command.map(DatabaseInput::UserWrite).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.versions.requests) -> command => command.map(DatabaseInput::Versions).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.deadline_requests) -> deadlines => deadlines.map(DatabaseInput::Deadlines).map_err(|_| RunDatabaseLoopError::Receive),
            recv(self.selfreg_requests) -> request => request.map(DatabaseInput::Selfreg).map_err(|_| RunDatabaseLoopError::Receive),
            default(wait) => Ok(DatabaseInput::Write(None)),
        }
    }
    fn wait_duration(&self, deadline: MonoInstant) -> Result<Duration, RunDatabaseLoopError> {
        let now = self
            .now()
            .map_err(|source| RunDatabaseLoopError::Clock { source })?;
        let remaining = Duration::from_millis(deadline.get().saturating_sub(now.mono.get()));
        Ok(match self.persistence.state() {
            PersistenceState::Failed { .. } => remaining,
            _ => remaining.saturating_sub(COMMIT_HEADROOM),
        })
    }
    fn handle_command(
        &mut self,
        command: Option<DatabaseCommand>,
    ) -> Result<DatabaseProgress, RunDatabaseLoopError> {
        if let Some(request) = self.persistence.writer().shutdown() {
            self.shutdown(request)?;
            return Ok(DatabaseProgress::Ended);
        }
        match command {
            Some(DatabaseCommand::Drain) => {
                let now = self
                    .now()
                    .map_err(|source| RunDatabaseLoopError::Clock { source })?;
                let checkpoints = self.checkpoint_collection();
                if self.persistence.is_due(now) {
                    let result = self
                        .persistence
                        .flush_with_clock(&mut self.store, now, checkpoints, || self.clock.read())
                        .map_err(|source| RunDatabaseLoopError::Clock { source })?;
                    self.publish(result)?;
                }
            }
            Some(DatabaseCommand::Registry { command, reply }) => {
                self.registry_command(*command, reply)?
            }
            None => {
                let now = self
                    .now()
                    .map_err(|source| RunDatabaseLoopError::Clock { source })?;
                self.flush_and_publish(now)?;
            }
        }
        Ok(DatabaseProgress::Continue)
    }
    fn write_command(
        &mut self,
        command: crate::persistence::dispatch::WriteCommand,
    ) -> Result<(), RunDatabaseLoopError> {
        if matches!(
            command.request,
            crate::persistence::dispatch::WriteRequest::PurgeExpiredTitles
        ) {
            self.title_purge_queued
                .store(false, std::sync::atomic::Ordering::Release);
        }
        // Commit queued capture prefixes, checking shutdown between transactions.
        loop {
            if self.persistence.writer().shutdown().is_some()
                || matches!(self.persistence.state(), PersistenceState::Failed { .. })
            {
                let _ = command.reply.send(Err(quartz_protocol::ProtocolError::new(
                    quartz_protocol::ErrorKind::Busy,
                )));
                if let Some(wake) = &command.completion {
                    wake.wake();
                }
                return Ok(());
            }
            if self.persistence.state() == PersistenceState::Ready {
                break;
            }
            let now = self
                .now()
                .map_err(|source| RunDatabaseLoopError::Clock { source })?;
            self.flush_and_publish(now)?;
        }
        // Finish any active read snapshot before VACUUM or WAL truncation runs on the writer.
        if command.request.requires_idle_reader() {
            while self.runner.is_running() {
                if self.persistence.writer().shutdown().is_some() {
                    let _ = command.reply.send(Err(quartz_protocol::ProtocolError::new(
                        quartz_protocol::ErrorKind::Busy,
                    )));
                    if let Some(wake) = &command.completion {
                        wake.wake();
                    }
                    return Ok(());
                }
                self.runner
                    .step(&mut self.store)
                    .map_err(|source| RunDatabaseLoopError::Query { source })?;
            }
        }
        // Lock contention must return to capture settlement within its commit headroom.
        self.store.limit_write_wait(COMMIT_HEADROOM);
        let hotkeys_changed = matches!(&command.request, crate::persistence::dispatch::WriteRequest::SettingsSet(update) if update.selfreg.is_some());
        let settings_changed = matches!(
            command.request,
            crate::persistence::dispatch::WriteRequest::SettingsSet(_)
        );
        let mut result = self.execute_write(command.request, command.settings.as_ref());
        self.store.limit_write_wait(Duration::MAX);
        if result.is_ok()
            && !matches!(
                result,
                Ok(
                    crate::persistence::dispatch::WriteResponse::RuleValidation(_)
                        | crate::persistence::dispatch::WriteResponse::DataInfo(_)
                        | crate::persistence::dispatch::WriteResponse::DataBackup(_)
                        | crate::persistence::dispatch::WriteResponse::BrowserStreamRegistered(_)
                )
            )
        {
            self.publish_versions()?;
            if let Some(service) = &mut self.selfreg {
                service.invalidate_focus_previews();
            }
            if matches!(
                result,
                Ok(crate::persistence::dispatch::WriteResponse::Rules(_))
            ) {
                self.refresh_monitoring()?;
                self.feedback
                    .send(Feedback::RulesChanged)
                    .map_err(|_| RunDatabaseLoopError::Feedback)?;
            }
        }
        if settings_changed
            && let Ok(crate::persistence::dispatch::WriteResponse::Settings(response)) = &result
            && let Some(ports) = command.settings
            && let Err(error) =
                (ports.notify)(crate::ipc::UiCommand::SettingsChanged(response.effective))
        {
            tracing::error!(%error, "could not notify main thread of committed settings");
            result = Err(quartz_protocol::ProtocolError::new(
                quartz_protocol::ErrorKind::Internal,
            ));
        }
        if hotkeys_changed && result.is_ok() {
            self.sync_selfreg()?;
            let publication = match &self.selfreg {
                Some(service) => super::SelfregPublication::enabled(
                    service
                        .snapshot()
                        .map_err(|source| RunDatabaseLoopError::Selfreg {
                            source: Box::new(source),
                        })?,
                    super::SelfregIntent::Snapshot,
                )
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(source),
                })?,
                None => super::SelfregPublication::disabled(
                    self.store
                        .with_selfreg_writer(crate::store::selfreg::last_event_id)
                        .map_err(|source| RunDatabaseLoopError::Selfreg {
                            source: Box::new(source.into()),
                        })?,
                ),
            };
            self.publish_selfreg(publication)?;
        }
        let _ = command.reply.send(result);
        if let Some(wake) = &command.completion {
            wake.wake();
        }
        if settings_changed {
            self.sync_selfreg()?;
        }
        Ok(())
    }
    fn run_startup_title_purge(&mut self) -> Result<(), RunDatabaseLoopError> {
        let now = match self.now() {
            Ok(now) => now,
            Err(error) => {
                tracing::warn!(%error, "could not read clock for startup title retention purge");
                return Ok(());
            }
        };
        self.store.limit_write_wait(COMMIT_HEADROOM);
        let result =
            crate::persistence::data::purge_expired_titles_for_store(&mut self.store, now.utc);
        self.store.limit_write_wait(Duration::MAX);
        match result {
            Ok(_) => self.publish_versions()?,
            Err(error) => {
                tracing::error!(%error, "startup title retention purge failed");
            }
        }
        Ok(())
    }
    fn execute_write(
        &mut self,
        request: crate::persistence::dispatch::WriteRequest,
        settings: Option<&crate::persistence::dispatch::SettingsPorts>,
    ) -> Result<crate::persistence::dispatch::WriteResponse, quartz_protocol::ProtocolError> {
        let now = self.now().map_err(|_| {
            quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::Internal)
        })?;
        let mut response =
            request.execute(&mut self.store, now.utc, settings, &mut self.registry)?;
        if matches!(
            &response,
            crate::persistence::dispatch::WriteResponse::DataDeleteRange(_)
        ) && let Some(service) = &mut self.selfreg
        {
            self.store
                .with_selfreg_writer(|conn| service.rebuild(conn))
                .map_err(crate::ipc::selfreg::focus::protocol_error)?;
            let publication = super::SelfregPublication::enabled(
                service
                    .snapshot()
                    .map_err(crate::ipc::selfreg::focus::protocol_error)?,
                super::SelfregIntent::Snapshot,
            )
            .map_err(crate::ipc::selfreg::focus::protocol_error)?;
            self.publish_selfreg(publication).map_err(|_| {
                quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::Internal)
            })?;
        }
        if let crate::persistence::dispatch::WriteResponse::Settings(response) = &mut response
            && let Some(selfreg) = &mut response.selfreg
        {
            selfreg.hotkey_status = self
                .hotkey_status
                .lock()
                .expect("bounded hotkey status lock")
                .clone();
        }
        Ok(response)
    }
    fn registry_command(
        &mut self,
        command: RegistryCommand,
        reply: Sender<Result<RegistryResult, RunRegistryCommandError>>,
    ) -> Result<(), RunDatabaseLoopError> {
        let now = self
            .now()
            .map_err(|source| RunDatabaseLoopError::Clock { source })?;
        let result = self.registry.run(&mut self.store, now.utc, command);
        self.publish_versions()?;
        if result.as_ref().is_ok_and(|result| result.event.is_some()) {
            self.refresh_monitoring()?;
            self.feedback
                .send(Feedback::RulesChanged)
                .map_err(|_| RunDatabaseLoopError::Feedback)?;
        }
        reply.send_during_shutdown(result);
        Ok(())
    }
    fn shutdown(&mut self, request: QueueShutdown) -> Result<(), RunDatabaseLoopError> {
        while let Some(request) = self.deferred_monitors.pop_front() {
            let _ = request.reply.try_send(Err(super::selfreg::Error::Busy));
        }
        while let Ok(request) = self.selfreg_requests.try_recv() {
            let _ = request.reply.try_send(Err(super::selfreg::Error::Busy));
        }
        self.selfreg = None;
        self.flush_shutdown(request)
            .map_err(|source| RunDatabaseLoopError::Shutdown {
                source: Box::new(source),
            })
    }
    fn flush_shutdown(&mut self, request: QueueShutdown) -> Result<(), ShutdownDatabaseError> {
        let clock = Arc::clone(&self.clock);
        self.flush_shutdown_with(request, |persistence, store, now, checkpoints| {
            persistence
                .flush_with_clock(store, now, checkpoints, || clock.read())
                .map_err(|source| ShutdownDatabaseError::Clock { source })
        })
    }
    fn flush_shutdown_with(
        &mut self,
        request: QueueShutdown,
        mut flush: impl FnMut(
            &mut Persistence,
            &mut Store,
            Timestamp,
            CheckpointCollection,
        ) -> Result<PersistenceResult, ShutdownDatabaseError>,
    ) -> Result<(), ShutdownDatabaseError> {
        loop {
            if Instant::now() >= request.deadline {
                return Err(ShutdownDatabaseError::Deadline);
            }
            let now = self
                .now()
                .map_err(|source| ShutdownDatabaseError::Clock { source })?;
            now.mono
                .duration_since(request.at.mono)
                .map_err(|source| ShutdownDatabaseError::Time { source })?;
            self.store
                .limit_write_wait(request.deadline.saturating_duration_since(Instant::now()));
            let checkpoints = self.checkpoint_collection();
            let result = flush(&mut self.persistence, &mut self.store, now, checkpoints)?;
            Self::ensure_progress(&result)
                .map_err(|source| ShutdownDatabaseError::Stalled { source })?;
            if let DatabaseProgress::Ended = self.settle_shutdown(result, request.deadline)? {
                return Ok(());
            }
        }
    }
    fn settle_shutdown(
        &self,
        result: PersistenceResult,
        deadline: Instant,
    ) -> Result<DatabaseProgress, ShutdownDatabaseError> {
        self.trace_commit_latency(&result);
        self.main
            .send_during_shutdown(MainCommand::Persistence(result.state()));
        if Instant::now() >= deadline {
            return Err(ShutdownDatabaseError::Deadline);
        }
        match result.outcome {
            PersistenceOutcome::Ready => {
                self.feedback
                    .send_deadline(Feedback::Ended, deadline)
                    .map_err(|error| match error {
                        crossbeam_channel::SendTimeoutError::Timeout(_) => {
                            ShutdownDatabaseError::Deadline
                        }
                        crossbeam_channel::SendTimeoutError::Disconnected(_) => {
                            ShutdownDatabaseError::Feedback
                        }
                    })?;
                Ok(DatabaseProgress::Ended)
            }
            PersistenceOutcome::Buffered { .. } => Ok(DatabaseProgress::Continue),
            PersistenceOutcome::Failed { error, .. } => {
                Err(ShutdownDatabaseError::Flush { source: error })
            }
            PersistenceOutcome::RetainedFailure { .. } => {
                Err(ShutdownDatabaseError::RetainedWrites)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::app::{AdmittedSelfregAction, CONTROL_CAPACITY, SHUTDOWN_TIMEOUT},
        data_directory::DataDirectory,
        store::capture::{RunMetadata, WindowsSessionId},
    };
    use crossbeam_channel::bounded;
    use quartz_domain::capture::UtcInstant;

    struct TestClock(Timestamp);
    impl ClockReader for TestClock {
        fn read(&self) -> Result<Timestamp, ReadClockError> {
            Ok(self.0)
        }
    }
    struct Fixture {
        _versions: crate::query::versions::VersionPort,
        database: DatabaseLoop,
        _directory: tempfile::TempDir,
        _commands: super::super::MainReceiver,
        _feedback: Receiver<Feedback>,
    }
    const CATEGORY_UUID: &str = "00000000-0000-4000-8000-000000000123";

    #[test]
    fn selfreg_wire_snapshots_pin_patched_read_response() {
        use crate::ipc::selfreg::{ReadCall, ReadRequest};
        use quartz_protocol::{
            selfreg::ToastFeedback,
            settings::{HotkeyAction, HotkeyBinding, HotkeyRegistration, HotkeyRegistrationResult},
        };

        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../../quartz-protocol/tests/fixtures/selfreg-read.json"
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
                *db.hotkey_status.lock().expect("hotkey status") = hotkeys;
                db.toast_feedback = feedback;
                let context = db.selfreg_context().expect("logical day");
                let (reply, mut received) = tokio::sync::oneshot::channel();
                db.execute_selfreg(super::super::AdmittedSelfregAction::Read(Box::new(
                    ReadCall {
                        request: ReadRequest::Snapshot(quartz_protocol::InstanceId(
                            "snapshot-test".into(),
                        )),
                        reply,
                    },
                )))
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

    #[test]
    fn monitor_barrier_defers_until_committed_and_resolves_database_fact_ids() {
        use super::super::{SelfregAction, SelfregRequest, selfreg};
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
        assert_eq!(db.deferred_monitors.len(), 1);
        assert!(matches!(
            response.try_recv(),
            Err(crossbeam_channel::TryRecvError::Empty)
        ));
        db.store.with_selfreg_writer(|connection| connection.batch_execute(
            "INSERT INTO capture_runs(id,device_id,win_session_id,app_version,started_utc_ms,confirmed_utc_ms) VALUES(1,'test',7,'test',0,0);
             INSERT INTO clock_segments(id,run_id,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(1,1,0,0,0,0);
             INSERT INTO intervals(id,run_id,sequence,clock_segment_id,kind,no_foreground_reason,title_status,capture_level,session_key,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(41,1,7,1,2,1,2,1,7,0,0,0,0);"
        )).expect("committed evidence");
        db.capture_committed.sequence = 1;
        db.release_monitors().expect("still below barrier");
        assert_eq!(db.deferred_monitors.len(), 1);
        assert!(response.try_recv().is_err());
        db.capture_committed.sequence = 2;
        db.release_monitors().expect("release");
        response.try_recv().expect("reply").expect("reported");
        assert!(db.deferred_monitors.is_empty());
        let snapshot = db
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
        use super::super::selfreg;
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
        let service = db.selfreg.as_ref().expect("service");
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
        let service = db.selfreg.as_mut().expect("service");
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
        use super::super::{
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
        assert!(db.deferred_monitors.is_empty());
        assert!(
            db.selfreg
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
        assert_eq!(db.deferred_monitors.len(), 1);
        db.store.with_selfreg_writer(|connection| connection.batch_execute(
            "INSERT INTO capture_runs(id,device_id,win_session_id,app_version,started_utc_ms,confirmed_utc_ms) VALUES(1,'test',7,'test',0,0);
             INSERT INTO clock_segments(id,run_id,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(1,1,0,0,0,0);
             INSERT INTO intervals(id,run_id,sequence,clock_segment_id,kind,no_foreground_reason,title_status,capture_level,session_key,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(41,1,7,1,2,1,2,1,7,0,0,0,0);"
        )).expect("committed fact");
        db.capture_committed.sequence = 2;
        db.release_monitors().expect("write suspicion");
        let snapshot = db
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
                .as_ref()
                .expect("service")
                .snapshot()
                .expect("snapshot"),
            snapshot
        );
    }

    impl Fixture {
        fn category_body(&self) -> serde_json::Value {
            serde_json::json!({"entity":{"uuid":CATEGORY_UUID,"parent_uuid":null,"name":"研究","color":"cat.8","tendency":"focus"}})
        }
        fn ipc(
            &mut self,
            op: quartz_protocol::Op,
            body: serde_json::Value,
        ) -> Result<serde_json::Value, quartz_protocol::ProtocolError> {
            use crate::ipc::{Action, AllowedRoles, ConnectionSession, StatusPublisher};
            use quartz_protocol::{Envelope, Request, RequestId, ResponseOutcome};
            let status = StatusPublisher::new(quartz_protocol::InstanceId("category-test".into()));
            let status = status.subscribe();
            let mut session = ConnectionSession::new(AllowedRoles::Quartz);
            let hello = quartz_protocol::Hello {
                proto: quartz_protocol::ProtoRange::new(
                    quartz_protocol::PROTOCOL_VERSION,
                    quartz_protocol::PROTOCOL_VERSION,
                )
                .expect("protocol"),
                client_version: quartz_protocol::ClientVersion("test".into()),
                role: quartz_protocol::HelloRole::Ui {
                    ui: quartz_protocol::UiHello {
                        state: quartz_protocol::UiState::Visible,
                    },
                },
            };
            assert!(matches!(
                session.receive(
                    Envelope::Request(Request {
                        id: RequestId(1),
                        op: quartz_protocol::Op::Hello,
                        body: serde_json::to_value(hello).expect("hello")
                    }),
                    &status.borrow().status
                ),
                Action::Reply(quartz_protocol::Response {
                    outcome: ResponseOutcome::Ok { .. },
                    ..
                })
            ));
            let envelope = Envelope::Request(Request {
                id: RequestId(2),
                op,
                body,
            });
            let bytes = quartz_protocol::encode_json(&envelope).expect("encode request");
            let request = quartz_protocol::decode_json(&bytes).expect("decode request");
            let action = session.receive(request, &status.borrow().status);
            let result = match action {
                Action::Write { id, request } => {
                    assert_eq!(id, RequestId(2));
                    let channel = crate::persistence::dispatch::WriteChannel::new();
                    let mut reply = channel
                        .port
                        .submit(request)
                        .expect("admit category request");
                    self.database
                        .write_command(channel.receiver.try_recv().expect("database request"))
                        .expect("database loop");
                    reply
                        .try_recv()
                        .expect("database reply")
                        .map(|response| serde_json::to_value(response).expect("wire response"))
                }
                Action::Reply(response) => match response.outcome {
                    ResponseOutcome::Err { error } => Err(error),
                    ResponseOutcome::Ok { body } => Ok(body),
                },
                _ => panic!("expected category or annotation dispatch"),
            };
            let response = quartz_protocol::Response {
                id: Some(RequestId(2)),
                outcome: match result {
                    Ok(body) => ResponseOutcome::Ok { body },
                    Err(error) => ResponseOutcome::Err { error },
                },
            };
            let bytes = quartz_protocol::encode_json(&response).expect("encode response");
            let response: quartz_protocol::Response =
                quartz_protocol::decode_json(&bytes).expect("decode response");
            match response.outcome {
                ResponseOutcome::Ok { body } => Ok(body),
                ResponseOutcome::Err { error } => Err(error),
            }
        }
        fn import_category(
            &mut self,
            key: &str,
            reference: &str,
        ) -> Result<RegistryResult, RunRegistryCommandError> {
            let text = format!(
                "format='quartz-rules/1'\n[set]\nkey='{key}'\nkind='classification'\nname='Test rules'\nparent='builtin.classification'\n[[rule]]\nid='test'\nlabel='Test rule'\ncategory='{reference}'\nwhen=[{{field='app.exe_name',op='equals',value='test.exe'}}]\n"
            );
            let (reply, received) = bounded(1);
            self.database
                .registry_command(
                    RegistryCommand::Import {
                        key: key.parse().expect("key"),
                        file: "test.toml".into(),
                        text,
                        base_version: 0,
                    },
                    reply,
                )
                .expect("registry dispatch");
            let result = received.recv().expect("registry response");
            if result.as_ref().is_ok_and(|result| result.event.is_some()) {
                assert!(matches!(
                    self._feedback.try_recv(),
                    Ok(Feedback::RulesChanged)
                ));
            }
            result
        }
        fn subscribe_category_day(&mut self) {
            use std::future::Future;
            let port = self._versions.clone();
            let date = "1970-01-01".parse().expect("date");
            {
                let subscription = port.set_days(std::collections::BTreeSet::from([date]));
                let mut subscription = std::pin::pin!(subscription);
                let mut context = std::task::Context::from_waker(std::task::Waker::noop());
                assert!(subscription.as_mut().poll(&mut context).is_pending());
                self.database
                    .version_command(
                        self.database
                            .versions
                            .requests
                            .try_recv()
                            .expect("subscription request"),
                    )
                    .expect("service day subscription");
                assert!(matches!(
                    subscription.poll(&mut context),
                    std::task::Poll::Ready(Ok(_))
                ));
            }
            let mut subscription = std::pin::pin!(port.set_summary_day(date));
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(subscription.as_mut().poll(&mut context).is_pending());
            self.database
                .version_command(
                    self.database
                        .versions
                        .requests
                        .try_recv()
                        .expect("tray subscription request"),
                )
                .expect("service tray subscription");
            assert!(matches!(
                subscription.poll(&mut context),
                std::task::Poll::Ready(Ok(_))
            ));
            self._versions.updates.borrow_and_update();
        }
        fn assert_category_publication(&mut self) {
            assert!(
                self._versions
                    .updates
                    .has_changed()
                    .expect("publisher open"),
                "committed change reaches day and tray input"
            );
            self._versions.updates.borrow_and_update();
            self.database
                .publish_versions()
                .expect("repeat publication");
            assert!(
                !self
                    ._versions
                    .updates
                    .has_changed()
                    .expect("publisher open"),
                "committed change is consumed once"
            );
        }
    }

    #[test]
    fn shutdown_acknowledges_capture_when_the_main_notification_queue_is_full() {
        let fixture = Fixture::new();
        fixture
            .database
            .main
            .send(MainCommand::PolicyChanged)
            .expect("saturate main queue");
        let mut result = stalled_result();
        result.outcome = PersistenceOutcome::Ready;
        assert!(matches!(
            fixture
                .database
                .settle_shutdown(result, Instant::now() + SHUTDOWN_TIMEOUT),
            Ok(DatabaseProgress::Ended)
        ));
        assert!(matches!(
            fixture
                ._feedback
                .try_recv()
                .expect("capture shutdown acknowledgement"),
            Feedback::Ended
        ));
    }

    #[test]
    fn slow_failure_uses_completion_clock_and_leaves_other_channels_serviceable() {
        use crate::store::capture::test_support::{Inspection, at};
        use quartz_domain::capture::{
            CaptureCore, CaptureEvent, CaptureInput, RunId, SessionStatus, StopChange, StopReason,
        };
        struct TransactionClock {
            reads: std::sync::atomic::AtomicUsize,
        }
        impl ClockReader for TransactionClock {
            fn read(&self) -> Result<Timestamp, ReadClockError> {
                Ok(at(
                    if self
                        .reads
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                        == 0
                    {
                        1000
                    } else {
                        3000
                    },
                ))
            }
        }
        let mut fixture = Fixture::new();
        let mut started = CaptureCore::start(RunId::new(1), at(0)).expect("capture");
        let _ = fixture
            .database
            .persistence
            .accept(started.step.into_parts(RunId::new(1)), at(0));
        let initial = fixture.database.persistence.flush(
            &mut fixture.database.store,
            at(0),
            CheckpointCollection::Skip,
        );
        assert!(initial.failure().is_none());
        let ready = started
            .core
            .step(CaptureInput {
                at: at(0),
                rules: fixture.database.registry.snapshots().load(),
                event: CaptureEvent::Session(SessionStatus::Ready(Default::default())),
            })
            .expect("session");
        let _ = fixture
            .database
            .persistence
            .accept(ready.into_parts(RunId::new(1)), at(0));
        let initial = fixture.database.persistence.flush(
            &mut fixture.database.store,
            at(0),
            CheckpointCollection::Skip,
        );
        assert!(initial.failure().is_none());
        let stopped = started
            .core
            .step(CaptureInput {
                at: at(1),
                rules: fixture.database.registry.snapshots().load(),
                event: CaptureEvent::Stop(StopChange::Begin(StopReason::Locked)),
            })
            .expect("stopped boundary");
        let _ = fixture
            .database
            .persistence
            .accept(stopped.into_parts(RunId::new(1)), at(1));
        fixture.database.writes = crossbeam_channel::never();
        let mut inspection = Inspection::open(fixture._directory.path());
        inspection.inject_write_failure();
        fixture.database.clock = Arc::new(TransactionClock {
            reads: Default::default(),
        });
        assert!(
            matches!(fixture.database.drain_ready(), Ok(DrainProgress::Waiting)),
            "failure must return to channel servicing"
        );
        assert_eq!(
            fixture.database.persistence.next_deadline(),
            Some(at(3100).mono)
        );
        assert!(
            !fixture.database.persistence.is_due(at(3000)),
            "no back-to-back failure retries"
        );
        let writes = crate::ipc::WriteChannel::new();
        let mut response = writes
            .port
            .submit(crate::persistence::dispatch::WriteRequest::BumpMetadata {
                outcome: crate::persistence::dispatch::TestCommit::Commit,
            })
            .expect("admit user write");
        fixture
            .database
            .write_command(writes.receiver.try_recv().expect("write"))
            .expect("service write");
        assert_eq!(
            response
                .try_recv()
                .expect("prompt reply")
                .expect_err("failed persistence is busy")
                .kind,
            quartz_protocol::ErrorKind::Busy
        );
        let queries = crate::query::dispatch::QueryChannel::new();
        fixture.database.queries = queries.receiver;
        let reply = queries
            .port
            .submit_rule_read(crate::rules::read::ReadRequest::Tree(
                quartz_protocol::rules::RuleSetsTreeRequest {
                    kind: quartz_protocol::rules::RuleKind::Privacy,
                },
            ))
            .expect("admit read");
        let DatabaseInput::Query(command) = fixture
            .database
            .wait_for_input()
            .expect("read remains serviceable")
        else {
            panic!("query must precede future retry");
        };
        fixture
            .database
            .runner
            .start(
                &mut fixture.database.store,
                command,
                &fixture.database.registry,
                || Ok(quartz_protocol::state::Weekday::Monday),
            )
            .expect("service read");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("reply runtime");
        runtime
            .block_on(reply.receive())
            .expect("read-only rule query still completes");
        inspection.restore_writes();
    }

    impl Fixture {
        fn take_rule_publication(&mut self) {
            assert!(matches!(
                self._feedback.try_recv(),
                Ok(Feedback::RulesChanged)
            ));
            assert!(
                self._feedback.is_empty(),
                "exactly one capture notification"
            );
        }
        fn rule_text(key: &str, kind: &str, parent: &str) -> String {
            format!(
                "format='quartz-rules/1'\n[set]\nkey='{key}'\nkind='{kind}'\nname='Rules'\nparent='{parent}'\n"
            )
        }
    }
    #[test]
    fn privacy_edits_save_and_take_effect_without_preview() {
        let mut fixture = Fixture::new();
        let before = fixture.database.registry.snapshots().load();
        let text = Fixture::rule_text("user.privacy", "privacy", "builtin.privacy")
            + "[[rule]]\nid='hide'\nlabel='Hide'\npreset='title_hidden'\nwhen=[{field='app.exe_name',op='equals',value='secret.exe'}]\n";
        let saved = fixture
            .ipc(
                quartz_protocol::Op::RuleSetsEdit,
                serde_json::json!({"key":"user.privacy","base_version":0,"text":text}),
            )
            .expect("privacy edit saves without receipt");
        assert_eq!(
            saved["sets"],
            serde_json::json!([{"key":"user.privacy","version":1,"deleted":false}])
        );
        fixture.take_rule_publication();
        assert!(
            fixture
                ._versions
                .updates
                .has_changed()
                .expect("version publisher")
        );
        let after = fixture.database.registry.snapshots().load();
        assert_ne!(before.hashes().privacy, after.hashes().privacy);
        let mut fields = quartz_domain::rules::FieldSnapshot::default();
        fields.text.insert(
            quartz_domain::rules::Field::ExeName,
            quartz_domain::text::NfcText::new("secret.exe"),
        );
        assert_eq!(
            after.privacy().evaluate(&fields).privacy.window_title,
            quartz_domain::rules::Action::Drop
        );
    }

    impl Fixture {
        fn rule_digest(&mut self) -> quartz_protocol::query::QueryVersions {
            crate::rules::read::ReadInputs {
                snapshot: self.database.registry.snapshots().load(),
                metadata_version: self.database.store.rule_read_metadata().expect("metadata"),
            }
            .versions()
        }
        fn assert_rule_failure(
            &mut self,
            op: quartz_protocol::Op,
            body: serde_json::Value,
            kind: quartz_protocol::ErrorKind,
        ) {
            let snapshot = self.database.registry.snapshots().load();
            let stored = self
                .database
                .store
                .rule_sets()
                .load()
                .expect("stored rules");
            let digest = self.rule_digest();
            assert_eq!(
                self.ipc(op, body).expect_err("rejected mutation").kind,
                kind
            );
            assert!(Arc::ptr_eq(
                &snapshot,
                &self.database.registry.snapshots().load()
            ));
            let after = self
                .database
                .store
                .rule_sets()
                .load()
                .expect("unchanged rules");
            assert_eq!(after.sets.len(), stored.sets.len());
            for (key, before) in stored.sets {
                let after = &after.sets[&key];
                assert_eq!(after.current.set, before.current.set);
                assert_eq!(after.current.version, before.current.version);
                assert_eq!(after.current.enabled, before.current.enabled);
                assert_eq!(after.current.sibling_order, before.current.sibling_order);
                assert_eq!(after.deletion, before.deletion);
                assert_eq!(after.versions, before.versions);
            }
            assert_eq!(self.rule_digest(), digest);
            assert!(self._feedback.is_empty());
            assert!(!self._versions.updates.has_changed().expect("publisher"));
        }
        fn save_rule(&mut self, key: &str, kind: &str, parent: &str) {
            self.ipc(quartz_protocol::Op::RuleSetsEdit, serde_json::json!({"key":key,"base_version":0,"text":Self::rule_text(key,kind,parent)})).expect("save set");
            self.take_rule_publication();
            self._versions.updates.borrow_and_update();
        }
    }
    #[test]
    fn failed_rule_transactions_roll_back_and_publish_nothing() {
        use diesel::{Connection, connection::SimpleConnection};
        use quartz_protocol::{ErrorKind, Op};
        let mut fixture = Fixture::new();
        fixture.save_rule("user.a", "classification", "builtin.classification");
        fixture.subscribe_category_day();
        let path = fixture._directory.path().join("quartz.db");
        let mut connection =
            diesel::sqlite::SqliteConnection::establish(path.to_str().expect("database path"))
                .expect("isolated connection");
        connection.batch_execute("CREATE TRIGGER reject_rule_revision BEFORE INSERT ON rule_set_versions WHEN NEW.set_id=(SELECT id FROM rule_sets WHERE key='user.a') BEGIN SELECT RAISE(ABORT, 'fixture failure'); END;").expect("fail revision insert");
        fixture.assert_rule_failure(
            Op::RuleSetsSetEnabled,
            serde_json::json!({"key":"user.a","base_version":1,"enabled":false}),
            ErrorKind::Internal,
        );
        connection
            .batch_execute("DROP TRIGGER reject_rule_revision")
            .expect("restore writes");
        fixture
            .ipc(
                Op::RuleSetsSetEnabled,
                serde_json::json!({"key":"user.a","base_version":1,"enabled":false}),
            )
            .expect("retry uncommitted request");
        fixture.take_rule_publication();
    }
    #[test]
    fn classification_commits_publish_once_and_toggle_effective_subtrees() {
        use quartz_domain::rules::{Field, FieldSnapshot};
        use quartz_protocol::Op;
        let mut fixture = Fixture::new();
        fixture.save_rule("user.parent", "classification", "builtin.classification");
        let text = Fixture::rule_text("user.child", "classification", "user.parent")
            + "[[rule]]\nid='test'\nlabel='Test'\ncategory='builtin:learning'\nwhen=[{field='app.exe_name',op='equals',value='test.exe'}]\n";
        fixture.subscribe_category_day();
        let before = fixture.database.registry.snapshots().load();
        fixture
            .ipc(
                Op::RuleSetsEdit,
                serde_json::json!({"key":"user.child","base_version":0,"text":text}),
            )
            .expect("child classification");
        fixture.take_rule_publication();
        fixture.assert_category_publication();
        let snapshot = fixture.database.registry.snapshots().load();
        assert_ne!(snapshot.epoch(), before.epoch());
        assert_eq!(
            fixture
                .database
                .store
                .rule_sets()
                .load()
                .expect("commit visible")
                .sets[&"user.child".parse().expect("key")]
                .current
                .version,
            1
        );
        let fields = FieldSnapshot {
            text: std::collections::BTreeMap::from([(
                Field::ExeName,
                quartz_domain::text::NfcText::new("test.exe"),
            )]),
            domain: None,
        };
        assert!(snapshot.classification().classify(&fields).is_some());
        fixture
            .ipc(
                Op::RuleSetsSetEnabled,
                serde_json::json!({"key":"user.parent","base_version":1,"enabled":false}),
            )
            .expect("disable parent");
        fixture.take_rule_publication();
        fixture.assert_category_publication();
        assert!(
            fixture
                .database
                .registry
                .snapshots()
                .load()
                .classification()
                .classify(&fields)
                .is_none()
        );
        fixture
            .ipc(
                Op::RuleSetsSetEnabled,
                serde_json::json!({"key":"user.parent","base_version":2,"enabled":true}),
            )
            .expect("enable parent");
        fixture.take_rule_publication();
        fixture.assert_category_publication();
        assert!(
            fixture
                .database
                .registry
                .snapshots()
                .load()
                .classification()
                .classify(&fields)
                .is_some()
        );
    }

    #[test]
    fn invalid_rule_text_returns_bounded_structured_diagnostics_without_publishing() {
        use crate::rules::MAX_RULE_RESPONSE_BYTES;
        use quartz_protocol::{ErrorKind, Op, rules::MAX_RULE_DIAGNOSTICS};
        let mut fixture = Fixture::new();
        let snapshot = fixture.database.registry.snapshots().load();
        let mut text =
            Fixture::rule_text("user.invalid", "classification", "builtin.classification");
        for index in 0..=MAX_RULE_DIAGNOSTICS {
            text.push_str(&format!("[[rule]]\nid='rule{index}'\nlabel='Rule'\ncategory='builtin:learning'\nwhen=[{{field='unavailable',op='equals',value='fixture-private-marker'}}]\n"));
        }
        let error = fixture
            .ipc(
                Op::RuleSetsEdit,
                serde_json::json!({"key":"user.invalid","base_version":0,"text":text}),
            )
            .expect_err("invalid fields");
        let wire = serde_json::to_vec(&error).expect("error frame");
        assert!(wire.len() <= MAX_RULE_RESPONSE_BYTES);
        assert!(
            !String::from_utf8(wire)
                .expect("JSON")
                .contains("fixture-private-marker")
        );
        let ErrorKind::RuleValidationFailed {
            diagnostics,
            truncated,
        } = error.kind
        else {
            panic!("structured diagnostics required")
        };
        assert_eq!(diagnostics.len(), MAX_RULE_DIAGNOSTICS);
        assert!(truncated);
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code == "E-RULE-FIELD"
                    && diagnostic.location.is_some()
                    && diagnostic.params.is_empty())
        );
        assert!(Arc::ptr_eq(
            &snapshot,
            &fixture.database.registry.snapshots().load()
        ));
        assert!(fixture._feedback.is_empty());
    }

    #[test]
    fn committed_category_is_immediately_usable_and_archive_retains_existing_references() {
        use quartz_protocol::{ErrorKind, Op};
        let mut fixture = Fixture::new();
        fixture
            .ipc(Op::CategoriesCreate, fixture.category_body())
            .expect("create");
        fixture
            .import_category("user.by-name", "研究")
            .expect("import new name immediately");
        fixture
            .import_category("user.by-uuid", CATEGORY_UUID)
            .expect("import new UUID immediately");
        let annotation = serde_json::json!({"entities":[{"uuid":"00000000-0000-4000-8000-000000000200","kind":"offline_activity","start_utc_ms":0,"end_utc_ms":1000,"category":{"kind":"uuid","uuid":CATEGORY_UUID}}]});
        let saved = fixture
            .ipc(Op::AnnotationsCreate, annotation.clone())
            .expect("annotate new category immediately");
        let rule_hashes = fixture
            .database
            .registry
            .snapshots()
            .load()
            .hashes()
            .clone();
        fixture
            .ipc(
                Op::CategoriesArchive,
                serde_json::json!({"uuid":CATEGORY_UUID,"archived":true}),
            )
            .expect("archive");
        assert_eq!(
            fixture.database.registry.snapshots().load().hashes(),
            &rule_hashes
        );
        fixture
            .import_category("user.archived-name", "研究")
            .expect_err("new rule rejects archived name");
        fixture
            .import_category("user.archived-uuid", CATEGORY_UUID)
            .expect_err("new rule rejects archived UUID");
        let mut rejected = annotation.clone();
        rejected["entities"][0]["uuid"] = serde_json::json!("00000000-0000-4000-8000-000000000201");
        assert_eq!(
            fixture
                .ipc(Op::AnnotationsCreate, rejected)
                .expect_err("new annotation rejects archive")
                .kind,
            ErrorKind::BadRequest
        );
        assert_eq!(
            fixture
                .ipc(Op::AnnotationsCreate, annotation)
                .expect("load original annotation by retry"),
            saved
        );
        let stored = fixture
            .database
            .store
            .rule_sets()
            .load()
            .expect("retained rule history");
        assert!(
            stored
                .sets
                .contains_key(&"user.by-name".parse().expect("key"))
        );
        assert!(
            stored
                .sets
                .contains_key(&"user.by-uuid".parse().expect("key"))
        );
        let builtin = quartz_domain::categories::builtin_uuid(
            quartz_domain::categories::BuiltinCategory::Development,
        );
        fixture
            .ipc(
                Op::CategoriesArchive,
                serde_json::json!({"uuid":builtin.0,"archived":true}),
            )
            .expect("archive builtin");
        let reopened = RegistryShell::open(
            &mut fixture.database.store,
            UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("restart retains rules including archived builtin references");
        assert_eq!(reopened.snapshots().load().hashes(), &rule_hashes);
        assert!(
            !reopened
                .core()
                .state()
                .references
                .resolve_category("builtin:development")
                .is_ok()
        );
        assert!(
            !reopened
                .core()
                .state()
                .references
                .resolve_category(CATEGORY_UUID)
                .is_ok()
        );
        fixture
            .ipc(
                Op::CategoriesArchive,
                serde_json::json!({"uuid":CATEGORY_UUID,"archived":false}),
            )
            .expect("restore");
        fixture
            .import_category("user.restored", "研究")
            .expect("restored name immediately available");
    }

    #[test]
    fn committed_day_offset_wakes_main_once_and_updates_query_versions() {
        let mut fixture = Fixture::new();
        fixture
            .database
            .publish_versions()
            .expect("initial versions");
        fixture
            .database
            .store
            .test_day_offset_write(240)
            .expect("committed offset");
        fixture
            .database
            .publish_versions()
            .expect("publish changed offset");
        assert!(matches!(
            fixture._commands.try_recv().expect("main notified"),
            MainCommand::DayOffsetChanged { offset } if offset.minutes() == 240
        ));
        fixture
            .database
            .publish_versions()
            .expect("unchanged versions");
        assert!(
            fixture._commands.try_recv().is_err(),
            "unchanged offset does not notify main"
        );
        fixture
            .database
            .store
            .test_day_offset_write(0)
            .expect("restore midnight");
        fixture
            .database
            .publish_versions()
            .expect("publish restored offset");
        assert!(matches!(
            fixture._commands.try_recv().expect("main notified"),
            MainCommand::DayOffsetChanged { offset } if offset == crate::query::calendar::DayStartOffset::MIDNIGHT
        ));
    }
    impl Fixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().expect("data directory");
            let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
            let opened = Persistence::open(
                &mut store,
                RunMetadata {
                    device_id: "test-device".into(),
                    win_session_id: WindowsSessionId::new(7),
                    app_version: "test".into(),
                },
            )
            .expect("persistence");
            let (_, writes) = bounded(CONTROL_CAPACITY);
            let (feedback, received_feedback) = bounded(CONTROL_CAPACITY);
            let channel = crate::core::app::MainChannel::new(CONTROL_CAPACITY);
            let sender = channel.sender;
            let commands = channel.receiver;
            store.seed_categories().expect("builtin categories");
            let registry = RegistryShell::open(&mut store, UtcInstant::try_from(0).expect("UTC"))
                .expect("registry");
            let crate::query::versions::VersionChannel {
                publisher: versions,
                port,
            } = crate::query::versions::VersionPublisher::open(&mut store, registry.snapshots())
                .expect("versions");
            Self {
                _versions: port,
                database: DatabaseLoop {
                    deadline_requests: crossbeam_channel::never(),
                    capture_committed: super::super::selfreg::CaptureBarrier {
                        run: quartz_domain::capture::RunId::new(1),
                        sequence: 0,
                    },
                    deferred_monitors: Default::default(),
                    selfreg: None,
                    external: None,
                    selfreg_requests: crossbeam_channel::never(),
                    selfreg_updates: tokio::sync::watch::channel(()).0,
                    hotkey_status: Default::default(),
                    toast_feedback: None,
                    monitor: super::super::MonitorPublisher::channel().0,
                    registry,
                    queries: crossbeam_channel::never(),
                    user_writes: crossbeam_channel::never(),
                    versions,
                    store,
                    runner: Default::default(),
                    persistence: opened.persistence,
                    writes,
                    feedback,
                    main: MainPort {
                        sender,
                        wake: Arc::new(|| {}),
                    },
                    clock: Arc::new(TestClock(Timestamp {
                        utc: UtcInstant::try_from(0).expect("UTC"),
                        mono: MonoInstant::from_millis(0),
                    })),
                    startup_purge: StartupPurge::Done,
                    title_purge_queued: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                },
                _directory: directory,
                _commands: commands,
                _feedback: received_feedback,
            }
        }
        fn shutdown_request(&self, deadline: Instant) -> QueueShutdown {
            QueueShutdown {
                at: self.database.now().expect("clock"),
                deadline,
            }
        }
    }
    fn stalled_result() -> PersistenceResult {
        PersistenceResult {
            feedback: Vec::new(),
            effects: Vec::new(),
            outcome: PersistenceOutcome::Buffered { commands: 1 },
            progress: FlushProgress::None,
            checkpoints: Vec::new(),
        }
    }
    #[test]
    fn inconsistent_shutdown_plan_returns_stalled_after_one_attempt() {
        let mut fixture = Fixture::new();
        let request = fixture.shutdown_request(Instant::now() + SHUTDOWN_TIMEOUT);
        let mut attempts = 0;
        let result = fixture.database.flush_shutdown_with(request, |_, _, _, _| {
            attempts += 1;
            Ok(stalled_result())
        });
        assert!(matches!(result, Err(ShutdownDatabaseError::Stalled { .. })));
        assert_eq!(attempts, 1);
    }
    #[test]
    fn shutdown_deadline_prevents_another_flush() {
        let mut fixture = Fixture::new();
        let request = fixture.shutdown_request(Instant::now());
        let result = fixture.database.flush_shutdown_with(request, |_, _, _, _| {
            panic!("expired shutdown cannot flush")
        });
        assert!(matches!(result, Err(ShutdownDatabaseError::Deadline)));
    }
    #[test]
    fn stalled_drain_cannot_continue_the_event_loop() {
        assert!(DatabaseLoop::ensure_progress(&stalled_result()).is_err());
        let mut committed = stalled_result();
        committed.progress = FlushProgress::Committed { commands: 1 };
        assert!(DatabaseLoop::ensure_progress(&committed).is_ok());
    }

    #[test]
    fn commit_wait_reserves_headroom_and_never_waits_past_the_deadline() {
        let fixture = Fixture::new();
        let now = fixture.database.now().expect("scripted clock");
        let deadline = now
            .mono
            .checked_add(quartz_domain::capture::limits::BATCH_WAIT)
            .expect("commit deadline");
        assert_eq!(
            fixture
                .database
                .wait_duration(deadline)
                .expect("commit wait"),
            quartz_domain::capture::limits::BATCH_WAIT - COMMIT_HEADROOM
        );
        assert_eq!(
            fixture
                .database
                .wait_duration(now.mono)
                .expect("due commit"),
            Duration::ZERO
        );
        let near_deadline = now
            .mono
            .checked_add(COMMIT_HEADROOM - Duration::from_millis(1))
            .expect("near deadline");
        assert_eq!(
            fixture
                .database
                .wait_duration(near_deadline)
                .expect("headroom already reached"),
            Duration::ZERO
        );
    }

    #[test]
    fn user_write_flushes_capture_before_commit_and_reply() {
        use crate::persistence::dispatch::{TestCommit, WriteChannel, WriteRequest};
        use quartz_domain::capture::{CaptureCore, RunId};
        let mut fixture = Fixture::new();
        let at = fixture.database.now().expect("clock");
        let run = RunId::new(1);
        let started = CaptureCore::start(run, at).expect("capture");
        let _ = fixture
            .database
            .persistence
            .accept(started.step.into_parts(run), at);
        assert!(matches!(
            fixture.database.persistence.state(),
            PersistenceState::Buffered { .. }
        ));
        let channel = WriteChannel::new();
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let notify = Arc::clone(&wakes);
        let port = channel.port.with_completion_wake(Arc::new(move || {
            notify.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }));
        let received = port
            .submit(WriteRequest::BumpMetadata {
                outcome: TestCommit::Commit,
            })
            .expect("admit write");
        fixture
            .database
            .write_command(channel.receiver.try_recv().expect("queued write"))
            .expect("dispatch write");
        assert_eq!(
            wakes.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "wake main after reply"
        );
        received
            .blocking_recv()
            .expect("reply channel")
            .expect("committed");
        assert_eq!(
            fixture.database.persistence.state(),
            PersistenceState::Ready,
            "capture commits before user reply"
        );
        assert!(matches!(
            fixture
                ._commands
                .try_recv()
                .expect("capture commit published"),
            MainCommand::Persistence(PersistenceState::Ready)
        ));
    }
    #[test]
    fn committed_user_write_invalidates_outstanding_focus_previews() {
        use crate::persistence::dispatch::{TestCommit, WriteCommand, WriteRequest};
        let mut fixture = Fixture::new();
        let db = &mut fixture.database;
        db.store
            .set_selfreg_enabled(crate::store::selfreg::Enablement::Enabled)
            .expect("enable");
        db.sync_selfreg().expect("load");
        let service = db.selfreg.as_mut().expect("service");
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
            db.selfreg.as_ref().expect("service").focus_preview_count(),
            0,
            "a committed user write may rewrite previewed facts"
        );
    }

    #[test]
    fn shutdown_rejects_user_write_before_draining_capture() {
        use crate::persistence::dispatch::{TestCommit, WriteCommand, WriteRequest};
        use quartz_domain::capture::{CaptureCore, RunId};
        let mut fixture = Fixture::new();
        let at = fixture.database.now().expect("clock");
        let run = RunId::new(1);
        let started = CaptureCore::start(run, at).expect("capture");
        let _ = fixture
            .database
            .persistence
            .accept(started.step.into_parts(run), at);
        let request = fixture.shutdown_request(Instant::now() + SHUTDOWN_TIMEOUT);
        fixture.database.persistence.writer().finish(request);
        let (reply, received) = tokio::sync::oneshot::channel();
        fixture
            .database
            .write_command(WriteCommand {
                completion: None,
                settings: None,
                request: WriteRequest::BumpMetadata {
                    outcome: TestCommit::Commit,
                },
                reply,
            })
            .expect("reject write");
        assert_eq!(
            received
                .blocking_recv()
                .expect("reply")
                .expect_err("shutdown wins")
                .kind,
            quartz_protocol::ErrorKind::Busy
        );
        assert!(
            matches!(
                fixture.database.persistence.state(),
                PersistenceState::Buffered { .. }
            ),
            "shutdown owns the final capture drain"
        );
        assert!(fixture._commands.is_empty());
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
        let request = super::super::selfreg::Request {
            uuid: uuid.clone(),
            expected_version: 0,
            command: super::super::selfreg::Command::Ctdp(ctdp::Command::User(ctdp::UserCommand {
                request_uuid: uuid,
                action: ctdp::UserAction::CreateChain(definition),
            })),
        };
        let db = &mut fixture.database;
        db.store
            .with_selfreg_writer(|conn| {
                db.selfreg.as_mut().expect("service").handle(
                    conn,
                    &mut db.registry,
                    request,
                    &context,
                )
            })
            .expect("create");
        let before = db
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
            .as_ref()
            .expect("service")
            .snapshot()
            .expect("snapshot");
        assert!(after.last_event_id > before);
        assert!(after.incomplete.contains(&object));
        assert!(fixture._commands.try_iter().any(|command| matches!(command, MainCommand::Selfreg(publication) if publication.version == after.last_event_id)));
    }

    #[test]
    fn data_ops_execute_over_ipc_and_delete_publishes_version_updates() {
        use quartz_domain::capture::limits::UTC_DAY_MS;
        use quartz_protocol::{
            ErrorKind, Op,
            data::{
                BackupEntry, BackupKind, DataCompactResponse, DataDeleteRangeResponse,
                DataInfoResponse,
            },
        };
        let mut fixture = Fixture::new();
        // 1970-01-04T12:00:00Z ensures 1970-01-01..1970-01-03 is fully finished in any time zone.
        fixture.database.clock = Arc::new(TestClock(Timestamp {
            utc: UtcInstant::try_from(3 * UTC_DAY_MS + 12 * 3_600_000).expect("clock"),
            mono: MonoInstant::from_millis(0),
        }));
        fixture.subscribe_category_day();

        let annotation = serde_json::json!({
            "entities": [{
                "uuid": "00000000-0000-4000-8000-000000000321",
                "kind": "note",
                "start_utc_ms": UTC_DAY_MS - 3_600_000,
                "end_utc_ms": UTC_DAY_MS + 3_600_000,
                "label": "boundary note"
            }]
        });
        fixture
            .ipc(Op::AnnotationsCreate, annotation)
            .expect("create boundary note");
        fixture.assert_category_publication();

        let backup: BackupEntry = serde_json::from_value(
            fixture
                .ipc(Op::DataBackup, serde_json::json!({}))
                .expect("manual backup"),
        )
        .expect("backup response");
        assert_eq!(backup.kind, BackupKind::Manual);
        assert_eq!(backup.file_name, "manual-19700104T120000Z.db");
        assert_eq!(
            fixture
                .ipc(Op::DataBackup, serde_json::json!({}))
                .expect_err("duplicate manual backup refused")
                .kind,
            ErrorKind::BackupExists
        );

        let info: DataInfoResponse = serde_json::from_value(
            fixture
                .ipc(Op::DataInfo, serde_json::json!({}))
                .expect("data info"),
        )
        .expect("info response");
        assert!(info.database_bytes > 0);
        assert!(info.backups.contains(&backup));

        let deleted: DataDeleteRangeResponse = serde_json::from_value(
            fixture
                .ipc(
                    Op::DataDeleteRange,
                    serde_json::json!({"start_date": "1970-01-01", "end_date": "1970-01-03"}),
                )
                .expect("delete range"),
        )
        .expect("delete response");
        assert_eq!(deleted.deleted_ms, 0);
        assert!(!deleted.versions.0.is_empty());
        fixture.assert_category_publication();

        assert_eq!(
            fixture
                .ipc(
                    Op::DataDeleteRange,
                    serde_json::json!({"start_date": "1970-01-04", "end_date": "1970-01-06"}),
                )
                .expect_err("today/future cannot be deleted")
                .kind,
            ErrorKind::BadRequest
        );

        let compact: DataCompactResponse = serde_json::from_value(
            fixture
                .ipc(Op::DataCompact, serde_json::json!({}))
                .expect("compact"),
        )
        .expect("compact response");
        assert!(compact.before_bytes > 0);
        assert!(compact.after_bytes > 0);
    }
}
