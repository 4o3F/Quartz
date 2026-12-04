//! Platform context for settings reads admitted through the query channel.

use super::diagnostics::{WriteFailure, WriteFailureExt};
use crate::{persistence::ports::AutostartPort, persistence::query_dispatch::QueryPort};
use quartz_data::query::read::SettingsReadContext;
use quartz_schema::settings::{AutostartEnabled, EffectiveUiSettings, HotkeyRegistration};
use std::sync::Arc;

/// Platform values sampled at query admission; hotkey status is read at execution.
#[derive(Debug)]
pub struct SettingsReadInputs {
    system: EffectiveUiSettings,
    autostart: AutostartEnabled,
}
impl SettingsReadInputs {
    pub(crate) fn into_context(
        self,
        hotkey_status: Vec<HotkeyRegistration>,
    ) -> SettingsReadContext {
        SettingsReadContext {
            system: self.system,
            autostart: self.autostart,
            hotkey_status,
        }
    }
}

/// Configures settings reads with the same system defaults and autostart port as writes.
pub fn query_port(
    queries: QueryPort,
    system: EffectiveUiSettings,
    autostart: Arc<dyn AutostartPort>,
) -> QueryPort {
    queries.with_settings_reader(move || {
        let autostart = autostart
            .state()
            .map_err(|error| WriteFailure::autostart(&error).into_protocol_error())?;
        Ok(SettingsReadInputs { system, autostart })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::autostart::test_support::{FakeRegistryFault, in_memory_autostart},
        persistence::query_dispatch::QueryChannel,
    };
    use quartz_data::query::read::ReadRequest;
    use quartz_protocol::ErrorKind;

    #[test]
    fn settings_get_registry_failure_does_not_enqueue_a_query() {
        let channel = QueryChannel::new();
        let (autostart, registry) = in_memory_autostart(r"C:\Quartz\quartz.exe");
        let queries = query_port(
            channel.port,
            EffectiveUiSettings {
                resident: Default::default(),
                prewarm: Default::default(),
                ui_language: quartz_schema::state::UiLanguage::English,
                locale: None,
            },
            autostart,
        );
        registry.set_fault(FakeRegistryFault::FailRead);
        assert_eq!(
            queries
                .submit_read(ReadRequest::SettingsGet)
                .expect_err("registry failure")
                .kind,
            ErrorKind::Internal
        );
        assert!(channel.receiver.is_empty());
    }

    #[test]
    fn settings_get_full_query_channel_reports_busy_before_reading_registry() {
        let channel = QueryChannel::new();
        channel.saturate(quartz_data::query::QueryRequest::Day(
            quartz_schema::query::QueryDayRequest {
                local_date: "2025-01-02".parse().expect("date"),
            },
        ));
        let (autostart, registry) = in_memory_autostart(r"C:\Quartz\quartz.exe");
        let queries = query_port(
            channel.port,
            EffectiveUiSettings {
                resident: Default::default(),
                prewarm: Default::default(),
                ui_language: quartz_schema::state::UiLanguage::English,
                locale: None,
            },
            autostart,
        );
        registry.set_fault(FakeRegistryFault::FailRead);
        assert_eq!(
            queries
                .submit_read(ReadRequest::SettingsGet)
                .expect_err("query queue full")
                .kind,
            ErrorKind::Busy
        );
    }
}
