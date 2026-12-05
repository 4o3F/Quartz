use super::SelfregRuntime;
use crate::core::app;
use crate::core::app::database::{context::DatabaseContext, error::RunDatabaseLoopError};
use app::{COMMIT_HEADROOM, MainCommand};

impl SelfregRuntime {
    pub(in crate::core::app::database) fn handle_deadlines(
        &mut self,
        mut deadlines: Vec<app::deadlines::ProtocolDeadline>,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        use app::{SelfregIntent, SelfregPublication, selfreg};
        for deadline in std::mem::take(&mut self.deferred_deadlines) {
            if !deadlines.contains(&deadline) {
                deadlines.push(deadline);
            }
        }
        deadlines.sort_by(app::deadlines::ProtocolDeadline::order);
        let mut deadlines = deadlines.into_iter();
        while let Some(deadline) = deadlines.next() {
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
                let mut result = database.flush_capture(now)?;
                super::super::commit::dispatch_commit(
                    super::super::commit::CommitEvent::CaptureCommitted(&mut result),
                    self,
                    database,
                )?;
            }
            if self.needs_sync {
                let result = self.sync_selfreg(database);
                self.recover_post_commit(result, database)?;
                if self.needs_sync {
                    self.deferred_deadlines.push(deadline);
                    self.deferred_deadlines.extend(deadlines);
                    return Ok(());
                }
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
                        reply: Default::default(),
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
            let result = database.with_write_wait(COMMIT_HEADROOM, |database| {
                self.selfreg
                    .as_mut()
                    .ok_or(selfreg::Error::Disabled)
                    .and_then(|service| {
                        service.handle(
                            &mut database.store.selfreg(),
                            database.registry,
                            request,
                            &context,
                        )
                    })
            });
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
                            quartz_domain::selfreg::ctdp::Error::Operation {
                                source:
                                    quartz_domain::selfreg::ctdp::OperationError::Archived
                                    | quartz_domain::selfreg::ctdp::OperationError::UnknownObject,
                            },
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

    pub(super) fn publish_selfreg(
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
                        source: quartz_data::store::selfreg::Error::Setting { source },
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
                    match database.store.selfreg().notice_read(pending) {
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
                Some(service) => {
                    service
                        .deadlines(&mut database.store.selfreg())
                        .map_err(|source| RunDatabaseLoopError::Selfreg {
                            source: Box::new(source),
                        })?
                }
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
                deadlines: deadlines.clone(),
            })
            .map_err(|source| RunDatabaseLoopError::Monitor { source })?;
        self.monitor_version = publication.version;
        self.monitor_deadlines = deadlines;
        database.main.send(MainCommand::Selfreg(publication))?;
        self.selfreg_updates.send_replace(());
        Ok(())
    }

    pub(super) fn refresh_monitoring(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        if self.needs_sync {
            return self.sync_selfreg(database);
        }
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
                let service = app::selfreg::Selfreg::load(&mut database.store.selfreg())?;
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
        } else if self.needs_sync {
            return Ok(Some(app::SelfregPublication::disabled(
                database.store.selfreg().last_event_id()?,
            )));
        }
        Ok(None)
    }

    pub(in crate::core::app::database) fn sync_selfreg(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        #[cfg(test)]
        {
            self.sync_calls += 1;
        }
        if self.needs_sync {
            self.selfreg = None;
        }
        if let Some(publication) =
            self.refresh_selfreg(database)
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(source),
                })?
        {
            self.publish_selfreg(publication, database)?;
        }
        self.needs_sync = false;
        Ok(())
    }

    pub(in crate::core::app::database) fn retry_pending(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        if self.needs_sync {
            let result = self.sync_selfreg(database);
            self.recover_post_commit(result, database)?;
        }
        if !self.needs_sync && !self.deferred_deadlines.is_empty() {
            self.handle_deadlines(Vec::new(), database)?;
        }
        Ok(())
    }

    pub(super) fn release_monitors(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        let mut pending = std::mem::take(&mut self.deferred_monitors);
        while let Some(request) = pending.pop_front() {
            self.handle_request(request, database)?;
        }
        Ok(())
    }

    pub(super) fn on_hotkeys_changed(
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
                database.store.selfreg().last_event_id().map_err(|source| {
                    RunDatabaseLoopError::Selfreg {
                        source: Box::new(source.into()),
                    }
                })?,
            ),
        };
        self.publish_selfreg(publication, database)?;
        Ok(())
    }

    pub(super) fn on_capture_committed(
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

    pub(super) fn on_data_deleted(
        &mut self,
        database: &mut DatabaseContext<'_>,
    ) -> Result<(), RunDatabaseLoopError> {
        if let Some(service) = &mut self.selfreg {
            service
                .rebuild(&mut database.store.selfreg())
                .map_err(|source| RunDatabaseLoopError::Selfreg {
                    source: Box::new(source),
                })?;
            let publication = app::SelfregPublication::enabled(
                service
                    .snapshot()
                    .map_err(|source| RunDatabaseLoopError::Selfreg {
                        source: Box::new(source),
                    })?,
                app::SelfregIntent::Snapshot,
            )
            .map_err(|source| RunDatabaseLoopError::Selfreg {
                source: Box::new(source),
            })?;
            self.publish_selfreg(publication, database)?;
        }
        Ok(())
    }
}
