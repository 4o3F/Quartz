use super::{
    context::DatabaseContext, error::RunDatabaseLoopError, maintenance::MaintenanceScheduler,
    selfreg_runtime::SelfregRuntime,
};
use crate::{
    core::app::{COMMIT_HEADROOM, MainCommand, SendDuringShutdown},
    persistence::PersistenceState,
    rules::registry::{RegistryResult, RunRegistryCommandError},
};
use crossbeam_channel::Sender;
use quartz_domain::rules::registry::RegistryCommand;
use std::time::Duration;

pub(super) struct UserWriteExecutor<'database> {
    pub(super) selfreg: &'database mut SelfregRuntime,
    pub(super) maintenance: &'database mut MaintenanceScheduler,
    pub(super) database: DatabaseContext<'database>,
}

impl UserWriteExecutor<'_> {
    pub(super) fn version_command(
        &mut self,
        command: crate::query::versions::VersionCommand,
    ) -> Result<(), RunDatabaseLoopError> {
        if matches!(command, crate::query::versions::VersionCommand::Refresh)
            && self.database.store.has_committed_metadata()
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
                    wake.wake();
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
                        wake.wake();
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
        let mut result = self.execute_write(command.request, command.settings.as_ref());
        self.database.store.limit_write_wait(Duration::MAX);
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
            self.database.publish_versions(self.selfreg)?;
            self.selfreg.invalidate_focus_previews();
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
        if hotkeys_changed && result.is_ok() {
            self.selfreg.sync_selfreg(&mut self.database)?;
            self.selfreg.on_hotkeys_changed(&mut self.database)?;
        }
        let _ = command.reply.send(result);
        if let Some(wake) = &command.completion {
            wake.wake();
        }
        if settings_changed {
            self.selfreg.sync_selfreg(&mut self.database)?;
        }
        Ok(())
    }
    fn execute_write(
        &mut self,
        request: crate::persistence::dispatch::WriteRequest,
        settings: Option<&crate::persistence::dispatch::SettingsPorts>,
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
    pub(super) fn registry_command(
        &mut self,
        command: RegistryCommand,
        reply: Sender<Result<RegistryResult, RunRegistryCommandError>>,
    ) -> Result<(), RunDatabaseLoopError> {
        let now = self
            .database
            .now()
            .map_err(|source| RunDatabaseLoopError::Clock { source })?;
        let result = self
            .database
            .registry
            .run(self.database.store, now.utc, command);
        self.database.publish_versions(self.selfreg)?;
        if result.as_ref().is_ok_and(|result| result.event.is_some()) {
            self.selfreg.refresh_monitoring(&mut self.database)?;
            self.database.rules_changed()?;
        }
        reply.send_during_shutdown(result);
        Ok(())
    }
}
