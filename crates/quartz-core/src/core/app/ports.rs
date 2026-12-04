mod autostart;
mod logical_day;
mod platform;
pub mod status;
pub mod summary;
pub mod timed;

pub use autostart::{AccessAutostartError, AutostartPort};
pub use logical_day::LogicalDay;
pub use platform::{DatabasePlatformPorts, LocaleSource};
pub use status::{BrowserStreamsHandle, PublishedStatus};
pub use timed::TimedPolicyPort;

use crate::process_id::ProcessId;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ConnectionId(u64);
impl ConnectionId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub const fn for_test(value: u64) -> Self {
        Self::new(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiCommand {
    Open,
    Hidden {
        connection: ConnectionId,
    },
    FirstFrame {
        connection: ConnectionId,
    },
    Registered {
        connection: ConnectionId,
        pid: ProcessId,
        state: quartz_schema::UiState,
        registered_at: std::time::Instant,
    },
    Unregistered {
        connection: ConnectionId,
    },
    SettingsChanged(quartz_schema::settings::EffectiveUiSettings),
}
/// Application services shared by transport, registry, and connection tasks.
#[derive(Clone)]
pub struct Services {
    pub icons: crate::app_icons::IconPort,
    pub summary: Option<summary::SummaryTask>,
    pub selfreg: Option<super::SelfregPort>,
    pub writes: crate::persistence::dispatch::WritePort,
    pub queries: crate::persistence::query_dispatch::QueryPort,
    pub versions: crate::persistence::version_dispatch::VersionPort,
    pub status: tokio::sync::watch::Receiver<PublishedStatus>,
    pub browser_streams: BrowserStreamsHandle,
    pub browser: super::browser_input::BrowserCapturePort,
    pub browser_hosts: Arc<dyn crate::core::browser_hosts::BrowserHostsPort>,
    pub ui: UiPort,
    pub timed: TimedPolicyPort,
}
/// Bounded low-frequency UI command queue between I/O and main threads (01 §6).
pub(crate) const MAIN_COMMAND_CAPACITY: usize = 64;

/// Non-blocking delivery to the main thread; failure closes or rejects the request.
pub type UiPort = Arc<dyn Fn(UiCommand) -> Result<(), QueueUiError> + Send + Sync>;

#[derive(Debug, snafu::Snafu)]
#[snafu(display("main-thread UI queue is unavailable"))]
pub struct QueueUiError;

/// Main-thread UI queue with one coalesced, committed settings notification.
#[derive(Debug)]
pub struct UiCommands {
    commands: crossbeam_channel::Receiver<UiCommand>,
    settings: tokio::sync::watch::Receiver<Option<quartz_schema::settings::EffectiveUiSettings>>,
}
impl UiCommands {
    pub fn channel(wake: Arc<dyn Fn() + Send + Sync>) -> UiCommandChannel {
        let (sender, commands) = crossbeam_channel::bounded(MAIN_COMMAND_CAPACITY);
        let (settings_sender, settings) = tokio::sync::watch::channel(None);
        let port: UiPort = Arc::new(move |command| {
            match command {
                UiCommand::SettingsChanged(effective) => {
                    settings_sender.send_replace(Some(effective));
                }
                UiCommand::Open
                | UiCommand::Hidden { .. }
                | UiCommand::FirstFrame { .. }
                | UiCommand::Registered { .. }
                | UiCommand::Unregistered { .. } => sender.try_send(command).map_err(|error| {
                    tracing::warn!(%error, "could not queue IPC command for main thread");
                    QueueUiError
                })?,
            }
            wake();
            Ok(())
        });
        UiCommandChannel {
            port,
            commands: Self { commands, settings },
        }
    }
    pub fn try_recv(&self) -> Result<UiCommand, crossbeam_channel::TryRecvError> {
        self.commands.try_recv()
    }
    pub fn take_settings_change(&mut self) -> Option<quartz_schema::settings::EffectiveUiSettings> {
        let settings = self.settings.borrow_and_update();
        if settings.has_changed() {
            *settings
        } else {
            None
        }
    }
}
pub struct UiCommandChannel {
    pub port: UiPort,
    pub commands: UiCommands,
}

impl std::fmt::Debug for Services {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Services")
            .field("writes", &self.writes)
            .field("queries", &self.queries)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for UiCommandChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiCommandChannel")
            .field("commands", &self.commands)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_settings_are_drained_once_after_ports_close() {
        let mut channel = UiCommands::channel(Arc::new(|| {}));
        assert_eq!(channel.commands.take_settings_change(), None);
        let effective = quartz_schema::settings::EffectiveUiSettings {
            resident: Default::default(),
            prewarm: Default::default(),
            ui_language: quartz_schema::state::UiLanguage::English,
            locale: None,
        };
        (channel.port)(UiCommand::SettingsChanged(effective)).expect("queue settings");
        drop(channel.port);
        assert_eq!(channel.commands.take_settings_change(), Some(effective));
        assert_eq!(channel.commands.take_settings_change(), None);
    }

    #[test]
    fn settings_notification_coalesces_without_waiting_for_a_full_ui_command_queue() {
        let mut channel = UiCommands::channel(Arc::new(|| {}));
        for _ in 0..MAIN_COMMAND_CAPACITY {
            (channel.port)(UiCommand::Open).expect("fill UI queue");
        }
        let english = quartz_schema::settings::EffectiveUiSettings {
            resident: Default::default(),
            prewarm: Default::default(),
            ui_language: quartz_schema::state::UiLanguage::English,
            locale: None,
        };
        let chinese = quartz_schema::settings::EffectiveUiSettings {
            ui_language: quartz_schema::state::UiLanguage::SimplifiedChinese,
            ..english
        };
        (channel.port)(UiCommand::SettingsChanged(english))
            .expect("settings bypass full command queue");
        (channel.port)(UiCommand::SettingsChanged(chinese))
            .expect("latest settings replace pending value");
        assert_eq!(channel.commands.take_settings_change(), Some(chinese));
        assert_eq!(channel.commands.take_settings_change(), None);
        assert_eq!(
            channel
                .commands
                .try_recv()
                .expect("ordinary command retained"),
            UiCommand::Open
        );
    }
}
