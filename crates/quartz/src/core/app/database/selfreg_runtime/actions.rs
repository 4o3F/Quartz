use super::SelfregRuntime;
use crate::core::app;
use crate::core::app::database::context::DatabaseContext;
use app::selfreg::{calls, policy::StartPolicyExt};
use quartz_domain::selfreg::signal::ObjectId;

impl SelfregRuntime {
    pub(super) fn selfreg_context(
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

    pub(super) fn execute_selfreg(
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
                let calls::focus::PreviewCall { request, reply } = *call;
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
                        let _ = reply.send(Err(calls::focus::protocol_error(error)));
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
                let calls::policy::EvaluateCall { request, reply } = *call;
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
                        let _ = reply.send(Err(calls::focus::protocol_error(error)));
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
                let calls::ReadCall { request, reply } = *call;
                let result = self
                    .selfreg_context(database)
                    .map_err(calls::internal)
                    .and_then(|context| {
                        if let calls::ReadRequest::Preview(request) = request {
                            return self
                                .selfreg
                                .as_mut()
                                .ok_or_else(|| {
                                    calls::error(quartz_protocol::ErrorKind::SelfregDisabled)
                                })?
                                .preview_policy(request, &context)
                                .map_err(calls::focus::protocol_error)
                                .and_then(calls::json);
                        }
                        let snapshot = self
                            .selfreg
                            .as_ref()
                            .map(selfreg::Selfreg::snapshot)
                            .transpose()
                            .map_err(calls::internal)?;
                        if let calls::ReadRequest::Snapshot(instance_id) = request {
                            let mut response = calls::read_snapshot(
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
                            return calls::json(response);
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
}
