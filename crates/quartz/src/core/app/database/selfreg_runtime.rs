use crate::core::app;
use crate::core::app::database_loop::{DatabaseContext, RunDatabaseLoopError};
use crate::persistence::PersistenceState;
use app::{COMMIT_HEADROOM, MainCommand};
use quartz_domain::selfreg::signal::ObjectId;
use std::time::Duration;

pub(in crate::core::app) struct SelfregRuntime {
    selfreg: Option<app::selfreg::Selfreg>,
    external: Option<crate::selfreg_external::Registry<crate::selfreg_external::PlatformSecrets>>,
    deferred_monitors: std::collections::VecDeque<app::SelfregRequest>,
    capture_committed: app::selfreg::CaptureBarrier,
    hotkey_status: app::HotkeyStatus,
    toast_feedback: Option<quartz_protocol::selfreg::ToastFeedback>,
    monitor: app::MonitorPublisher,
    selfreg_updates: tokio::sync::watch::Sender<()>,
}

enum ExternalAdmission {
    Execute(Box<app::selfreg::Request>),
    Reply(serde_json::Value),
}

impl SelfregRuntime {
    pub(in crate::core::app) fn new(
        capture_committed: app::selfreg::CaptureBarrier,
        selfreg_updates: tokio::sync::watch::Sender<()>,
        hotkey_status: app::HotkeyStatus,
        monitor: app::MonitorPublisher,
    ) -> Self {
        Self {
            selfreg: None,
            external: None,
            deferred_monitors: Default::default(),
            capture_committed,
            hotkey_status,
            toast_feedback: None,
            monitor,
            selfreg_updates,
        }
    }
    pub(in crate::core::app) fn handle_deadlines(
        &mut self,
        mut deadlines: Vec<app::deadlines::ProtocolDeadline>,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        use app::{SelfregIntent, SelfregPublication, selfreg};
        deadlines.sort_by(app::deadlines::ProtocolDeadline::order);
        for deadline in deadlines {
            if database.main.sender.is_stopped()
                || database.persistence.writer().shutdown().is_some()
            {
                break;
            }
            if let Some(deadline) = database.persistence.next_deadline()
                && database.wait_duration(deadline)?.is_zero()
            {
                let now = database
                    .now()
                    .map_err(|source| RunDatabaseLoopError::Clock { source })?;
                database.flush_and_publish(self, now)?;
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
            if let app::deadlines::DeadlineOccurrence::Monitor(due) = &deadline.occurrence {
                use quartz_domain::selfreg::signal::{Evidence, Signal, SignalKind, SignalSource};
                let (reply, _receiver) = crossbeam_channel::bounded(1);
                self.handle_request(
                    app::SelfregRequest {
                        action: app::SelfregAction::Monitor(Box::new(selfreg::MonitorCandidate {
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
                    },
                    database,
                )?;
                continue;
            }
            let context =
                self.selfreg_context(database)
                    .map_err(|source| RunDatabaseLoopError::Selfreg {
                        source: Box::new(source),
                    })?;
            let request = selfreg::Request {
                uuid: deadline.request_uuid(),
                expected_version: snapshot.last_event_id,
                command: selfreg::Command::Deadline(deadline.clone()),
            };
            database.store.limit_write_wait(COMMIT_HEADROOM);
            let result = database.store.with_selfreg_writer(|connection| {
                self.selfreg
                    .as_mut()
                    .ok_or(selfreg::Error::Disabled)?
                    .handle(connection, database.registry, request, &context)
            });
            database.store.limit_write_wait(Duration::MAX);
            let intent = match deadline.occurrence {
                app::deadlines::DeadlineOccurrence::Task { .. } => SelfregIntent::TaskReady,
                app::deadlines::DeadlineOccurrence::Reservation { .. } => SelfregIntent::Notify,
                app::deadlines::DeadlineOccurrence::Monitor(_) => SelfregIntent::Notify,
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
                self.publish_selfreg(publication, database)?;
            }
        }
        Ok(())
    }

    fn publish_selfreg(
        &mut self,
        mut publication: app::SelfregPublication,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        publication.settings =
            database
                .store
                .selfreg_settings()
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(app::selfreg::Error::Storage {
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
                        source: Box::new(app::selfreg::Error::Ctdp { source }),
                    }
                })? {
                    match database.store.with_selfreg_writer(|connection| {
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
                Some(service) => database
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
                app::selfreg::monitor::Plan::build(
                    database.store,
                    snapshot,
                    database.registry.snapshots().load(),
                )
            })
            .transpose()
            .map_err(|source| RunDatabaseLoopError::Selfreg {
                source: Box::new(source),
            })?;
        if monitoring
            .as_ref()
            .is_some_and(app::selfreg::monitor::Plan::is_active)
        {
            database.persistence.enable_monitor_evidence();
        } else {
            database.persistence.disable_monitor_evidence();
        }
        self.monitor
            .publish(app::MonitorPlan {
                monitoring,
                version: publication.version,
                snapshot: publication.snapshot.clone(),
                deadlines,
            })
            .map_err(|source| RunDatabaseLoopError::Monitor { source })?;
        database.main.send(MainCommand::Selfreg(publication))?;
        self.selfreg_updates.send_replace(());
        Ok(())
    }

    pub(in crate::core::app) fn refresh_monitoring(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        if let Some(service) = &self.selfreg {
            let snapshot = service
                .snapshot()
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(source),
                })?;
            let publication =
                app::SelfregPublication::enabled(snapshot, app::SelfregIntent::Snapshot).map_err(
                    |source| RunDatabaseLoopError::Selfreg {
                        source: Box::new(source),
                    },
                )?;
            self.publish_selfreg(publication, database)?;
        }
        Ok(())
    }

    fn refresh_selfreg(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<Option<app::SelfregPublication>, app::selfreg::Error> {
        if database.store.selfreg_enabled()? {
            if self.selfreg.is_none() {
                let service = database
                    .store
                    .with_selfreg_writer(app::selfreg::Selfreg::load)?;
                let snapshot = service.snapshot()?;
                let mut publication =
                    app::SelfregPublication::enabled(snapshot, app::SelfregIntent::Snapshot)?;
                if publication.pending_count > 0 {
                    publication.intent = app::SelfregIntent::Notify;
                }
                self.selfreg = Some(service);
                return Ok(Some(publication));
            }
        } else if let Some(service) = self.selfreg.take() {
            return Ok(Some(app::SelfregPublication::disabled(
                service.snapshot()?.last_event_id,
            )));
        }
        Ok(None)
    }

    pub(in crate::core::app) fn sync_selfreg(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        if let Some(publication) =
            self.refresh_selfreg(database)
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(source),
                })?
        {
            self.publish_selfreg(publication, database)?;
        }
        Ok(())
    }

    fn selfreg_context(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<quartz_domain::selfreg::ctdp::Context, app::selfreg::Error> {
        use crate::query::{RunQueryError, calendar::DayCalendar};
        use quartz_domain::selfreg::{ctdp, signal::UtcMillis};
        let at = database
            .now()
            .map_err(|source| app::selfreg::Error::ReadClock { source })?
            .utc
            .get();
        let offset =
            database
                .store
                .day_start_offset()
                .map_err(|source| app::selfreg::Error::Storage {
                    source: crate::store::selfreg::Error::Setting { source },
                })?;
        let zone = RunQueryError::system_time_zone(jiff::tz::TimeZone::try_system)
            .map_err(|source| app::selfreg::Error::Context { source })?;
        let date = DayCalendar::current_date_in_zone(at, offset, zone.clone())
            .map_err(|source| app::selfreg::Error::Context { source })?;
        let range = DayCalendar::range_in_zone(date, offset, zone)
            .map_err(|source| app::selfreg::Error::Context { source })?;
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
        activation: app::selfreg::toast::Activation,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(app::SelfregResponse, Option<app::SelfregPublication>), app::selfreg::Error> {
        use crate::store::selfreg::Enablement;
        use app::{
            AdmittedSelfregAction, SelfregIntent, SelfregPublication, SelfregResponse, selfreg,
        };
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
                let event_id = database.store.with_selfreg_writer(|connection| {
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
                    self.execute_selfreg(
                        AdmittedSelfregAction::Execute(Box::new(request)),
                        database,
                    )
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
        action: app::AdmittedSelfregAction,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(app::SelfregResponse, Option<app::SelfregPublication>), app::selfreg::Error> {
        use crate::store::selfreg::Enablement;
        use app::{
            AdmittedSelfregAction, SelfregIntent, SelfregPublication, SelfregResponse, selfreg,
        };
        match action {
            AdmittedSelfregAction::Tray(request) => {
                let snapshot = self
                    .selfreg
                    .as_ref()
                    .ok_or(selfreg::Error::Disabled)?
                    .snapshot()?;
                let context = self.selfreg_context(database)?;
                let request = request.prepare(&snapshot, &context)?;
                self.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(request)), database)
            }
            AdmittedSelfregAction::Toast(call) => {
                let result = self.activate_toast(call.activation, database);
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
                let settings = database.store.selfreg_settings().map_err(|source| {
                    selfreg::Error::Storage {
                        source: crate::store::selfreg::Error::Setting { source },
                    }
                })?;
                let snapshot = self
                    .selfreg
                    .as_ref()
                    .ok_or(selfreg::Error::Disabled)?
                    .snapshot()?;
                let object = ObjectId::from(request.chain.0.clone());
                if settings.hotkey_chain.as_ref() != Some(&request.chain)
                    || !snapshot.ctdp.chains().get(&object).is_some_and(|chain| {
                        chain.status == quartz_domain::selfreg::ctdp::DefinitionStatus::Active
                    })
                {
                    return self.execute_selfreg(AdmittedSelfregAction::HotkeyHint, database);
                }
                let context = self.selfreg_context(database)?;
                let command = request.prepare(&snapshot, &context)?;
                self.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(command)), database)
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
                let result = self.selfreg_context(database).and_then(|context| {
                    self.selfreg
                        .as_mut()
                        .ok_or(selfreg::Error::Disabled)?
                        .preview_focus(database.store, database.registry, request, &context)
                });
                match result {
                    Ok(input) => {
                        database
                            .runner
                            .start_focus(database.store, input, reply)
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
                let result = self.selfreg_context(database).and_then(|context| {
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
                        database
                            .runner
                            .start_policy(
                                database.store,
                                self.selfreg.as_ref().ok_or(selfreg::Error::Disabled)?,
                                input,
                                database.registry.snapshots().load(),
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
                    .selfreg_context(database)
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
                                database.store,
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
                        request.execute(database.store, snapshot, &context)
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
                self.execute_selfreg(AdmittedSelfregAction::Execute(Box::new(request)), database)
            }
            AdmittedSelfregAction::SetEnabled(mode) => {
                let publication = match mode {
                    Enablement::Enabled => {
                        let loaded = if self.selfreg.is_none() {
                            Some(database.store.with_selfreg_writer(selfreg::Selfreg::load)?)
                        } else {
                            None
                        };
                        database.store.set_selfreg_enabled(mode)?;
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
                        database.store.set_selfreg_enabled(mode)?;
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
                    None => database
                        .store
                        .with_selfreg_writer(crate::store::selfreg::last_event_id)?,
                };
                Ok((SelfregResponse::State { mode, version }, publication))
            }
            AdmittedSelfregAction::Execute(request) => {
                if self.selfreg.is_none() {
                    return Err(selfreg::Error::Disabled);
                }
                let context = self.selfreg_context(database)?;
                let service = self.selfreg.as_mut().ok_or(selfreg::Error::Disabled)?;
                let outcome = database.store.with_selfreg_writer(|connection| {
                    service.handle(connection, database.registry, *request, &context)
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

    pub(in crate::core::app) fn handle_request(
        &mut self,
        mut request: app::SelfregRequest,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        loop {
            if database.main.sender.is_stopped()
                || database.persistence.writer().shutdown().is_some()
                || matches!(
                    database.persistence.state(),
                    PersistenceState::Failed { .. }
                )
            {
                let _ = request.reply.try_send(Err(app::selfreg::Error::Busy));
                return Ok(());
            }
            if database.persistence.state() == PersistenceState::Ready {
                break;
            }
            let now = database
                .now()
                .map_err(|source| RunDatabaseLoopError::Clock { source })?;
            database.flush_and_publish(self, now)?;
        }
        if !matches!(&request.action, app::SelfregAction::SetEnabled(_)) {
            self.sync_selfreg(database)?;
        }
        if let app::SelfregAction::Monitor(candidate) = &mut request.action {
            let validation = candidate.validate().and_then(|()| {
                if self.selfreg.is_none() {
                    Err(app::selfreg::Error::Disabled)
                } else if self.capture_committed.run != candidate.barrier.run {
                    Err(app::selfreg::Error::StaleCapture)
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
                        source: Box::new(app::selfreg::Error::Disabled),
                    })?
                    .snapshot()
                    .map_err(|source| RunDatabaseLoopError::Selfreg {
                        source: Box::new(source),
                    })?;
                let current = candidate.signal.object.as_ref().and_then(|id| snapshot.ctdp.chains().get(id))
                    .is_some_and(|chain| chain.generation == task.generation && matches!(&chain.phase,
                        quartz_domain::selfreg::ctdp::ChainPhase::Running(session) if session.request_uuid == task.session));
                let metadata_version =
                    database
                        .store
                        .selfreg_metadata_version()
                        .map_err(|source| RunDatabaseLoopError::Selfreg {
                            source: Box::new(source.into()),
                        })?;
                if !current
                    || task.rule_epoch != database.registry.snapshots().load().epoch().get()
                    || task.metadata_version != metadata_version
                {
                    let _ = request
                        .reply
                        .try_send(Err(app::selfreg::Error::StaleMonitor));
                    return Ok(());
                }
                candidate.expected_version = snapshot.last_event_id;
            }
            if candidate.kind == app::selfreg::CaptureFactKind::Availability {
                candidate.committed_ids = database.persistence.availability_evidence(
                    candidate.barrier.run,
                    candidate.first,
                    candidate.last,
                );
            }
            let facts = database
                .store
                .with_selfreg_writer(|connection| match candidate.kind {
                    app::selfreg::CaptureFactKind::Interval => {
                        crate::store::selfreg::capture_evidence(
                            connection,
                            candidate.barrier.run,
                            candidate.first,
                            candidate.last,
                        )
                    }
                    app::selfreg::CaptureFactKind::Availability => match candidate.committed_ids {
                        Some((first, last)) => crate::store::selfreg::availability_evidence(
                            connection,
                            candidate.barrier.run,
                            first,
                            last,
                        ),
                        None => Ok(None),
                    },
                })
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(source.into()),
                })?;
            if !self.capture_committed.admits(candidate.barrier) || facts.is_none() {
                if self.deferred_monitors.len() == app::SELFREG_REQUEST_CAPACITY {
                    let _ = request.reply.try_send(Err(app::selfreg::Error::Busy));
                } else {
                    self.deferred_monitors.push_back(request);
                }
                return Ok(());
            }
        }
        use app::{AdmittedSelfregAction, SelfregAction};
        let mut focus = None;
        let mut policy = None;
        let mut external_call = None;
        let action = match request.action {
            SelfregAction::External(call) => {
                let result = self.prepare_external(&call.request, database);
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
                match app::selfreg::Selfreg::wire_request(call.request.clone()) {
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
                match app::selfreg::Selfreg::policy_request(call.request.clone()) {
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
        database.store.limit_write_wait(COMMIT_HEADROOM);
        let result = self.execute_selfreg(action, database);
        database.store.limit_write_wait(Duration::MAX);
        match result {
            Ok((response, publication)) => {
                let published = if let Some(publication) = publication {
                    self.publish_selfreg(publication, database)
                        .and_then(|()| database.publish_versions(self))
                } else {
                    Ok(())
                };
                if let Some(call) = focus {
                    let value = match &response {
                        app::SelfregResponse::Receipt(receipt) if published.is_ok() => {
                            app::selfreg::focus::response(&call.request, receipt)
                        }
                        _ => Err(crate::ipc::selfreg::error(
                            quartz_protocol::ErrorKind::Internal,
                        )),
                    };
                    let _ = call.reply.send(value);
                }
                if let Some(call) = policy {
                    let value = match &response {
                        app::SelfregResponse::Receipt(receipt) if published.is_ok() => {
                            app::selfreg::policy::response(receipt)
                        }
                        _ => Err(crate::ipc::selfreg::error(
                            quartz_protocol::ErrorKind::Internal,
                        )),
                    };
                    let _ = call.reply.send(value);
                }
                if let Some(call) = external_call {
                    let value = match &response {
                        app::SelfregResponse::Receipt(receipt) if published.is_ok() => {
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
                    matches!(error, app::selfreg::Error::PublishCommitted { .. });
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
        database: &mut DatabaseContext<'_>,
    ) -> Result<ExternalAdmission, quartz_protocol::ProtocolError> {
        use crate::ipc::selfreg::{error, internal};
        let now = database.now().map_err(internal)?;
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
                let verified = database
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
                app::selfreg::external::request(verified)
                    .map(|request| ExternalAdmission::Execute(Box::new(request)))
                    .map_err(crate::ipc::selfreg::focus::protocol_error)
            }
            crate::ipc::selfreg::signal::Request::Sources(request) => {
                if self.selfreg.is_none() {
                    return Err(error(quartz_protocol::ErrorKind::SelfregDisabled));
                }
                database
                    .store
                    .with_selfreg_writer(|conn| {
                        request.execute(conn, registry, now.utc.get().as_millisecond())
                    })
                    .map(ExternalAdmission::Reply)
            }
        }
    }

    pub(in crate::core::app) fn release_monitors(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        let mut pending = std::mem::take(&mut self.deferred_monitors);
        while let Some(request) = pending.pop_front() {
            self.handle_request(request, database)?;
        }
        Ok(())
    }

    pub(in crate::core::app) fn on_hotkeys_changed(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        let publication = match &self.selfreg {
            Some(service) => app::SelfregPublication::enabled(
                service
                    .snapshot()
                    .map_err(|source| RunDatabaseLoopError::Selfreg {
                        source: Box::new(source),
                    })?,
                app::SelfregIntent::Snapshot,
            )
            .map_err(|source| RunDatabaseLoopError::Selfreg {
                source: Box::new(source),
            })?,
            None => app::SelfregPublication::disabled(
                database
                    .store
                    .with_selfreg_writer(crate::store::selfreg::last_event_id)
                    .map_err(|source| RunDatabaseLoopError::Selfreg {
                        source: Box::new(source.into()),
                    })?,
            ),
        };
        self.publish_selfreg(publication, database)?;
        Ok(())
    }

    pub(in crate::core::app) fn invalidate_focus_previews(&mut self) {
        if let Some(service) = &mut self.selfreg {
            service.invalidate_focus_previews();
        }
    }

    pub(in crate::core::app) fn hotkey_status(
        &self,
    ) -> Vec<quartz_protocol::settings::HotkeyRegistration> {
        self.hotkey_status
            .lock()
            .expect("bounded hotkey status lock")
            .clone()
    }

    pub(in crate::core::app) fn on_capture_committed(
        &mut self,
        feedback: &[quartz_domain::capture::CaptureEvent],
    ) -> bool {
        let previous = self.capture_committed.sequence;
        for event in feedback {
            if let quartz_domain::capture::CaptureEvent::Committed(batch) = event {
                self.capture_committed.sequence = self.capture_committed.sequence.max(batch.get());
            }
        }
        self.capture_committed.sequence > previous
    }

    pub(in crate::core::app) fn on_data_deleted(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), quartz_protocol::ProtocolError> {
        if let Some(service) = &mut self.selfreg {
            database
                .store
                .with_selfreg_writer(|conn| service.rebuild(conn))
                .map_err(crate::ipc::selfreg::focus::protocol_error)?;
            let publication = app::SelfregPublication::enabled(
                service
                    .snapshot()
                    .map_err(crate::ipc::selfreg::focus::protocol_error)?,
                app::SelfregIntent::Snapshot,
            )
            .map_err(crate::ipc::selfreg::focus::protocol_error)?;
            self.publish_selfreg(publication, database).map_err(|_| {
                quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::Internal)
            })?;
        }
        Ok(())
    }

    pub(in crate::core::app) fn shutdown(
        &mut self,
        requests: &crossbeam_channel::Receiver<app::SelfregRequest>,
    ) {
        while let Some(request) = self.deferred_monitors.pop_front() {
            let _ = request.reply.try_send(Err(app::selfreg::Error::Busy));
        }
        while let Ok(request) = requests.try_recv() {
            let _ = request.reply.try_send(Err(app::selfreg::Error::Busy));
        }
        self.selfreg = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app::database_loop::{
        DatabaseLoop,
        tests::{Fixture, TestClock},
    };
    use app::{AdmittedSelfregAction, MainCommand};
    use crossbeam_channel::bounded;
    use quartz_domain::capture::{MonoInstant, Timestamp, UtcInstant};
    use std::sync::Arc;

    impl DatabaseLoop {
        fn execute_selfreg(
            &mut self,
            action: app::AdmittedSelfregAction,
        ) -> Result<(app::SelfregResponse, Option<app::SelfregPublication>), app::selfreg::Error>
        {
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

    #[test]
    fn selfreg_wire_snapshots_pin_patched_read_response() {
        use crate::ipc::selfreg::{ReadCall, ReadRequest};
        use quartz_protocol::{
            selfreg::ToastFeedback,
            settings::{HotkeyAction, HotkeyBinding, HotkeyRegistration, HotkeyRegistrationResult},
        };

        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../../../quartz-protocol/tests/fixtures/selfreg-read.json"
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
