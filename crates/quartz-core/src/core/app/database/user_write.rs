use super::context::DatabaseContext;
use crate::persistence::dispatch::{PreparedSettings, WriteRequest, WriteResponse};

/// Post-commit work selected before the request is consumed.
#[derive(Clone, Copy)]
pub(super) enum WriteEffects {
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
                    retention != quartz_schema::settings::TitleRetention::Forever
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

pub(super) struct CommittedWrite {
    pub(super) response: WriteResponse,
    pub(super) commit: WriteCommit,
}

pub(super) struct WriteCommit {
    pub(super) effects: WriteEffects,
    pub(super) settings_changed: bool,
    pub(super) hotkeys_changed: bool,
}

impl DatabaseContext<'_> {
    pub(super) fn execute_write(
        &mut self,
        request: WriteRequest,
        settings: Option<&PreparedSettings>,
    ) -> Result<CommittedWrite, quartz_protocol::ProtocolError> {
        let commit = WriteCommit {
            effects: WriteEffects::for_request(&request),
            settings_changed: matches!(request, WriteRequest::SettingsSet(_)),
            hotkeys_changed: matches!(&request, WriteRequest::SettingsSet(update) if update.selfreg.is_some()),
        };
        self.store
            .limit_write_wait(crate::core::app::COMMIT_HEADROOM);
        let result = self
            .now()
            .map_err(|_| quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::Internal))
            .and_then(|now| request.execute(self.store, now.utc, settings, self.registry));
        self.store.limit_write_wait(std::time::Duration::MAX);
        result.map(|response| CommittedWrite { response, commit })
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
