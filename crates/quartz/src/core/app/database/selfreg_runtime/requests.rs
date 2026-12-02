use super::SelfregRuntime;
use crate::core::app;
use crate::core::app::database::{context::DatabaseContext, error::RunDatabaseLoopError};
use crate::persistence::PersistenceState;
use app::{COMMIT_HEADROOM, selfreg::calls};
use std::time::Duration;

enum ExternalAdmission {
    Execute(Box<app::selfreg::Request>),
    Reply(serde_json::Value),
}

impl SelfregRuntime {
    pub(in crate::core::app::database) fn handle_request(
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
                        let _ = call.reply.send(Err(calls::focus::protocol_error(error)));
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
                        let _ = call.reply.send(Err(calls::focus::protocol_error(error)));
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
                        _ => Err(calls::error(quartz_protocol::ErrorKind::Internal)),
                    };
                    let _ = call.reply.send(value);
                }
                if let Some(call) = policy {
                    let value = match &response {
                        app::SelfregResponse::Receipt(receipt) if published.is_ok() => {
                            app::selfreg::policy::response(receipt)
                        }
                        _ => Err(calls::error(quartz_protocol::ErrorKind::Internal)),
                    };
                    let _ = call.reply.send(value);
                }
                if let Some(call) = external_call {
                    let value = match &response {
                        app::SelfregResponse::Receipt(receipt) if published.is_ok() => {
                            calls::signal::response(&call.request, receipt)
                        }
                        _ => Err(calls::error(quartz_protocol::ErrorKind::Internal)),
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
                    let _ = call.reply.send(Err(calls::focus::protocol_error(error)));
                } else if let Some(call) = policy {
                    let _ = call.reply.send(Err(calls::focus::protocol_error(error)));
                } else if let Some(call) = external_call {
                    let _ = call.reply.send(Err(calls::focus::protocol_error(error)));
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
        request: &calls::signal::Request,
        database: &mut DatabaseContext<'_>,
    ) -> Result<ExternalAdmission, quartz_protocol::ProtocolError> {
        use calls::{error, internal};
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
            calls::signal::Request::Signal { op, envelope } => {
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
                    .map_err(calls::focus::protocol_error)
            }
            calls::signal::Request::Sources(request) => {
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
}
