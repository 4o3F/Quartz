use super::context::DatabaseContext;
use crate::persistence::dispatch::{CommittedWrite, PreparedSettings, WriteRequest};

impl DatabaseContext<'_> {
    pub(super) fn execute_write(
        &mut self,
        request: WriteRequest,
        settings: Option<&PreparedSettings>,
        hotkey_status: &dyn Fn() -> Vec<quartz_schema::settings::HotkeyRegistration>,
    ) -> Result<CommittedWrite, quartz_protocol::ProtocolError> {
        self.with_write_wait(crate::core::app::COMMIT_HEADROOM, |database| {
            let now = database.now().map_err(|_| {
                quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::Internal)
            })?;
            request.execute_committed(
                database.store,
                now.utc,
                settings,
                database.registry,
                hotkey_status,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        core::app::database::tests::Fixture,
        persistence::dispatch::{PreparedSettings, WriteCommand, WriteRequest},
    };
    use quartz_schema::settings::{EffectiveUiSettings, SettingsSetRequest};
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
                selfreg: hotkeys_changed.then(|| quartz_schema::settings::SelfregUpdate {
                    hotkeys: Some(quartz_schema::settings::HotkeyBindingsUpdate {
                        start: Some(Some(quartz_schema::settings::HotkeyBinding {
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
                mcp: tokio::sync::watch::channel(Default::default()).0,
                system: EffectiveUiSettings {
                    resident: Default::default(),
                    prewarm: Default::default(),
                    ui_language: quartz_schema::state::UiLanguage::English,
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
