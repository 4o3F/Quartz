use super::{
    context::DatabaseContext, error::RunDatabaseLoopError, maintenance::MaintenanceScheduler,
    selfreg_runtime::SelfregRuntime,
};
use crate::{
    core::app::{COMMIT_HEADROOM, MainCommand},
    persistence::PersistenceState,
};
use std::time::Duration;

/// Post-commit work selected before the request is consumed.
#[derive(Clone, Copy)]
enum WriteEffects {
    None,
    Versions,
    RewriteFacts,
}

impl WriteEffects {
    fn for_request(request: &crate::persistence::dispatch::WriteRequest) -> Self {
        use crate::persistence::{data::DataRequest, dispatch::WriteRequest};
        match request {
            WriteRequest::RegisterBrowserStream(_) => Self::None,
            WriteRequest::SettingsSet(update) => {
                if update.title_retention.is_some_and(|retention| {
                    retention != quartz_protocol::settings::TitleRetention::Forever
                }) {
                    Self::RewriteFacts
                } else {
                    Self::Versions
                }
            }
            WriteRequest::Rules(_) | WriteRequest::Categories(_) => Self::Versions,
            WriteRequest::Annotations(_) | WriteRequest::PurgeExpiredTitles => Self::RewriteFacts,
            WriteRequest::Data(request) => match request {
                DataRequest::Backup => Self::None,
                DataRequest::Compact => Self::Versions,
                DataRequest::DeleteRange(_) | DataRequest::DeleteSubject(_) => Self::RewriteFacts,
            },
            #[cfg(any(test, feature = "test-support"))]
            WriteRequest::BumpMetadata { .. } => Self::Versions,
        }
    }
}

pub(super) struct UserWriteExecutor<'database> {
    pub(super) selfreg: &'database mut SelfregRuntime,
    pub(super) maintenance: &'database mut MaintenanceScheduler,
    pub(super) database: DatabaseContext<'database>,
}

impl UserWriteExecutor<'_> {
    pub(super) fn version_command(
        &mut self,
        command: crate::persistence::version_dispatch::VersionCommand,
    ) -> Result<(), RunDatabaseLoopError> {
        if matches!(
            command,
            crate::persistence::version_dispatch::VersionCommand::Refresh
        ) && self.database.store.has_committed_metadata()
        {
            self.database
                .registry
                .refresh_category_references(self.database.store)
                .map_err(|source| RunDatabaseLoopError::RefreshReferences { source })?;
        }
        if let Some(offset) = self
            .database
            .versions
            .receive(self.database.store, command)
            .map_err(|source| RunDatabaseLoopError::Query { source })?
        {
            self.database
                .main
                .send(MainCommand::DayOffsetChanged { offset })?;
        }
        Ok(())
    }
    pub(super) fn write_command(
        &mut self,
        command: crate::persistence::dispatch::WriteCommand,
    ) -> Result<(), RunDatabaseLoopError> {
        self.maintenance.on_write(&command.request);
        // Commit queued capture prefixes, checking shutdown between transactions.
        loop {
            if self.database.persistence.writer().shutdown().is_some()
                || matches!(
                    self.database.persistence.state(),
                    PersistenceState::Failed { .. }
                )
            {
                let _ = command.reply.send(Err(quartz_protocol::ProtocolError::new(
                    quartz_protocol::ErrorKind::Busy,
                )));
                if let Some(wake) = &command.completion {
                    wake.wake(false);
                }
                return Ok(());
            }
            if self.database.persistence.state() == PersistenceState::Ready {
                break;
            }
            let now = self
                .database
                .now()
                .map_err(|source| RunDatabaseLoopError::Clock { source })?;
            self.database.flush_and_publish(self.selfreg, now)?;
        }
        // Finish any active read snapshot before VACUUM or WAL truncation runs on the writer.
        if command.request.requires_idle_reader() {
            while self.database.runner.is_running() {
                if self.database.persistence.writer().shutdown().is_some() {
                    let _ = command.reply.send(Err(quartz_protocol::ProtocolError::new(
                        quartz_protocol::ErrorKind::Busy,
                    )));
                    if let Some(wake) = &command.completion {
                        wake.wake(false);
                    }
                    return Ok(());
                }
                self.database
                    .runner
                    .step(self.database.store)
                    .map_err(|source| RunDatabaseLoopError::Query { source })?;
            }
        }
        // Lock contention must return to capture settlement within its commit headroom.
        self.database.store.limit_write_wait(COMMIT_HEADROOM);
        let hotkeys_changed = matches!(&command.request, crate::persistence::dispatch::WriteRequest::SettingsSet(update) if update.selfreg.is_some());
        let settings_changed = matches!(
            command.request,
            crate::persistence::dispatch::WriteRequest::SettingsSet(_)
        );
        let effects = WriteEffects::for_request(&command.request);
        let mut result = self.execute_write(command.request, command.settings.as_ref());
        let settings_committed = settings_changed && result.is_ok();
        self.database.store.limit_write_wait(Duration::MAX);
        if result.is_ok() {
            if matches!(effects, WriteEffects::RewriteFacts) {
                self.selfreg.invalidate_focus_previews();
            }
            if !matches!(effects, WriteEffects::None) {
                self.database.publish_versions(self.selfreg)?;
            }
            if matches!(
                result,
                Ok(crate::persistence::dispatch::WriteResponse::Rules(_))
            ) {
                self.selfreg.refresh_monitoring(&mut self.database)?;
                self.database.rules_changed()?;
            }
        }
        if settings_changed
            && let Ok(crate::persistence::dispatch::WriteResponse::Settings(response)) = &result
            && let Some(ports) = command.settings
            && let Err(error) = (ports.notify)(crate::core::app::ports::UiCommand::SettingsChanged(
                response.effective,
            ))
        {
            tracing::error!(%error, "could not notify main thread of committed settings");
            result = Err(quartz_protocol::ProtocolError::new(
                quartz_protocol::ErrorKind::Internal,
            ));
        }
        if settings_committed {
            self.selfreg.sync_selfreg(&mut self.database)?;
            if hotkeys_changed && result.is_ok() {
                self.selfreg.on_hotkeys_changed(&mut self.database)?;
            }
        }
        let succeeded = result.is_ok();
        let _ = command.reply.send(result);
        if let Some(wake) = &command.completion {
            wake.wake(succeeded);
        }
        Ok(())
    }
    fn execute_write(
        &mut self,
        request: crate::persistence::dispatch::WriteRequest,
        settings: Option<&crate::persistence::dispatch::PreparedSettings>,
    ) -> Result<crate::persistence::dispatch::WriteResponse, quartz_protocol::ProtocolError> {
        let now = self.database.now().map_err(|_| {
            quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::Internal)
        })?;
        let mut response = request.execute(
            self.database.store,
            now.utc,
            settings,
            self.database.registry,
        )?;
        if matches!(
            &response,
            crate::persistence::dispatch::WriteResponse::DataDeleteRange(_)
        ) {
            self.selfreg.on_data_deleted(&mut self.database)?;
        }
        if let crate::persistence::dispatch::WriteResponse::Settings(response) = &mut response
            && let Some(selfreg) = &mut response.selfreg
        {
            selfreg.hotkey_status = self.selfreg.hotkey_status();
        }
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        core::app::database::tests::Fixture,
        persistence::dispatch::{PreparedSettings, WriteCommand, WriteRequest},
    };
    use quartz_protocol::settings::{EffectiveUiSettings, SettingsSetRequest};
    use std::sync::Arc;

    #[test]
    fn successful_settings_writes_sync_once() {
        assert_settings_sync_calls(true, true);
    }

    #[test]
    fn failed_settings_writes_do_not_sync() {
        assert_settings_sync_calls(false, true);
    }

    #[test]
    fn committed_settings_sync_once_when_ui_notification_fails() {
        assert_settings_sync_calls(true, false);
    }

    fn assert_settings_sync_calls(succeeds: bool, notification_succeeds: bool) {
        for hotkeys_changed in [false, true] {
            let mut fixture = Fixture::new();
            let (reply, mut received) = tokio::sync::oneshot::channel();
            let update = SettingsSetRequest {
                selfreg: hotkeys_changed.then(|| quartz_protocol::settings::SelfregUpdate {
                    hotkeys: Some(quartz_protocol::settings::HotkeyBindingsUpdate {
                        start: Some(Some(quartz_protocol::settings::HotkeyBinding {
                            modifiers: 2,
                            key: 65,
                        })),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let settings = succeeds.then(|| PreparedSettings {
                system: EffectiveUiSettings {
                    resident: Default::default(),
                    prewarm: Default::default(),
                    ui_language: quartz_protocol::state::UiLanguage::English,
                    locale: None,
                },
                notify: Arc::new(move |_| {
                    if notification_succeeds {
                        Ok(())
                    } else {
                        Err(crate::core::app::ports::QueueUiError)
                    }
                }),
                autostart: Default::default(),
            });
            fixture
                .database
                .write_command(WriteCommand {
                    request: WriteRequest::SettingsSet(update),
                    reply,
                    settings,
                    completion: None,
                })
                .expect("settings write execution");
            assert_eq!(
                received.try_recv().expect("settings reply").is_ok(),
                succeeds && notification_succeeds
            );
            assert_eq!(
                fixture.database.selfreg.sync_calls,
                usize::from(succeeds),
                "hotkeys_changed={hotkeys_changed}, succeeds={succeeds}, notification_succeeds={notification_succeeds}"
            );
        }
    }
}
