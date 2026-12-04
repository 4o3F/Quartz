//! Main-thread UI process launches, registration, deadlines, and exit observation.

use super::{ports::MainWake, process, process::PowerSourceWindowsExt};
use crate::{
    core::app::ports::ConnectionId,
    ipc::registry::UiPeer,
    ui_state::{ExitUi, LaunchIntent, PowerSource, RegisterUi, UiControl, UiState},
};
use quartz_protocol::settings::{PrewarmSettings, ResidentEnabled};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{WAIT_FAILED, WAIT_OBJECT_0},
    System::Threading::INFINITE,
    UI::WindowsAndMessaging::{MsgWaitForMultipleObjects, QS_ALLINPUT},
};

/// Largest finite Win32 wait; INFINITE is a sentinel.
const MAX_FINITE_WAIT: u32 = INFINITE - 1;
const MAIN_WAKE_HANDLE_COUNT: usize = 1;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum UiWake {
    Other,
    Exited,
    OpenRequested,
}

#[derive(Debug, Default)]
pub(super) struct UiProcessSupervisor {
    ui: UiState<process::UiProcess>,
    power: process::PowerChecks,
    open_started: Option<Instant>,
}

impl UiProcessSupervisor {
    pub(super) fn configure_resident(
        &mut self,
        enabled: ResidentEnabled,
        now: Instant,
    ) -> Option<UiControl> {
        self.ui.configure_resident(enabled, now)
    }

    pub(super) fn begin_shutdown(&mut self) {
        self.ui.begin_shutdown();
    }

    pub(super) fn opening(&self) -> bool {
        self.ui.opening()
    }

    pub(super) fn open(&mut self) -> Option<UiControl> {
        self.open_started.get_or_insert_with(Instant::now);
        match self.ui.open(Instant::now(), || {
            process::UiProcess::launch(LaunchIntent::Show)
        }) {
            Ok(control) => control,
            Err(error) => {
                self.open_started = None;
                tracing::error!(?error, "could not launch UI");
                None
            }
        }
    }

    pub(super) fn register(
        &mut self,
        connection: ConnectionId,
        peer: UiPeer,
        registered_at: Instant,
    ) -> Option<UiControl> {
        let UiPeer { pid, state } = peer;
        match self
            .ui
            .register(connection, peer, registered_at, process::UiProcess::adopt)
        {
            Ok(RegisterUi::Accepted { replay }) => {
                tracing::info!(%pid, ?state, "UI connection registered");
                replay
            }
            Ok(RegisterUi::Ignored) => {
                tracing::warn!(?connection, %pid, "ignored UI registration while another UI process is tracked");
                None
            }
            Err(error) => {
                tracing::warn!(%error, %pid, "could not adopt registered UI");
                None
            }
        }
    }

    pub(super) fn unregister(&mut self, connection: ConnectionId) {
        let outcome = self.ui.unregister(connection);
        outcome.log_ui_exit();
        if matches!(outcome, ExitUi::Closed | ExitUi::PendingShowLost) {
            self.open_started = None;
        }
    }

    pub(super) fn hidden(&mut self, connection: ConnectionId) -> Option<UiControl> {
        self.ui.hidden(connection)
    }

    pub(super) fn first_frame(&mut self, connection: ConnectionId) {
        self.ui.first_frame(connection);
        if !self.ui.opening()
            && let Some(started) = self.open_started.take()
        {
            tracing::info!(click_to_first_frame_ms = %started.elapsed().as_millis(), "UI first frame acknowledged");
        }
    }

    pub(super) fn hover(&mut self, settings: PrewarmSettings) {
        let now = Instant::now();
        if self.ui.prewarm_available(now, settings.enabled)
            && let Some(power) = self.power.read(PowerSource::read, |error| {
                tracing::warn!(%error, "could not read power source; skipping prewarm");
            })
            && let Err(error) = self.ui.hover(now, settings, power, || {
                process::UiProcess::launch(LaunchIntent::Prewarm)
            })
        {
            tracing::warn!(%error, "could not launch prewarm UI");
        }
    }

    /// Services due launches and prewarm expiry before the main loop waits.
    pub(super) fn maintain(&mut self, now: Instant) -> Option<UiControl> {
        if let Err(error) = self
            .ui
            .ensure_resident(now, || process::UiProcess::launch(LaunchIntent::Resident))
        {
            tracing::error!(%error, "could not launch resident UI; retry scheduled");
        }
        self.ui.expire_prewarm(now)
    }

    pub(super) fn wait(
        &mut self,
        wake: &MainWake,
        logical_day_wait: Option<Duration>,
        now: Instant,
    ) -> Result<UiWake, windows::core::Error> {
        let handles = [
            wake.raw(),
            self.ui
                .process()
                .map_or(wake.raw(), |process| process.raw()),
        ];
        let handles = if self.ui.process().is_some() {
            handles.as_slice()
        } else {
            handles
                .get(..MAIN_WAKE_HANDLE_COUNT)
                .expect("main wake handle")
        };
        let wait = crate::core::app::coordinator::next_wait(
            logical_day_wait,
            self.ui.prewarm_wait(now),
            self.ui.resident_wait(now),
        );
        // SAFETY: The optional process handle stays owned throughout the wait. Waiting for any
        // message or process exit on this thread needs neither polling nor a worker thread.
        let result = unsafe {
            MsgWaitForMultipleObjects(Some(handles), false, wait_milliseconds(wait), QS_ALLINPUT)
        };
        if result == WAIT_FAILED {
            return Err(windows::core::Error::from_thread());
        }
        if handles.len() > MAIN_WAKE_HANDLE_COUNT
            && result.0
                == WAIT_OBJECT_0.0
                    + u32::try_from(MAIN_WAKE_HANDLE_COUNT).expect("wait index fits DWORD")
        {
            if let Some(process) = self.ui.process() {
                process.log_exit();
            }
            return Ok(self.exited(Instant::now()));
        }
        Ok(UiWake::Other)
    }

    fn exited(&mut self, now: Instant) -> UiWake {
        let outcome = self.ui.exited(now);
        outcome.log_ui_exit();
        if outcome == ExitUi::OpenRequested {
            UiWake::OpenRequested
        } else {
            self.open_started = None;
            UiWake::Exited
        }
    }
}

fn wait_milliseconds(wait: Option<Duration>) -> u32 {
    match wait {
        Some(wait) => {
            // Round up so a future deadline never polls.
            let milliseconds = wait
                .as_nanos()
                .div_ceil(Duration::from_millis(1).as_nanos());
            u32::try_from(milliseconds)
                .unwrap_or(MAX_FINITE_WAIT)
                .min(MAX_FINITE_WAIT)
        }
        None => INFINITE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registered(state: quartz_protocol::UiState, now: Instant) -> UiProcessSupervisor {
        let mut supervisor = UiProcessSupervisor::default();
        assert_eq!(
            supervisor.register(
                ConnectionId::for_test(1),
                UiPeer {
                    pid: crate::process_id::ProcessId::new(std::process::id()),
                    state,
                },
                now,
            ),
            None
        );
        assert!(supervisor.ui.process().is_some(), "adopted test process");
        supervisor
    }

    #[test]
    fn only_the_registered_first_frame_clears_opening_and_its_timer() {
        let mut supervisor = registered(quartz_protocol::UiState::Starting, Instant::now());
        let control = supervisor.open().expect("show registered UI");
        assert_eq!(control.op, quartz_protocol::ControlOp::UiShow);
        assert!(supervisor.opening());
        let started = supervisor.open_started.expect("open timer");
        supervisor.first_frame(ConnectionId::for_test(2));
        assert!(supervisor.opening());
        assert_eq!(supervisor.open_started, Some(started));
        supervisor.first_frame(ConnectionId::for_test(1));
        assert!(!supervisor.opening());
        assert_eq!(supervisor.open_started, None);
        assert_eq!(
            supervisor.open().expect("activate visible UI").op,
            quartz_protocol::ControlOp::UiActivate
        );
    }

    #[test]
    fn prewarm_expiry_and_open_during_close_preserve_the_pending_restart() {
        let now = Instant::now();
        let mut supervisor = registered(quartz_protocol::UiState::Prewarming, now);
        assert!(
            supervisor
                .maintain(now + Duration::from_secs(8) - Duration::from_nanos(1))
                .is_none()
        );
        let control = supervisor
            .maintain(now + Duration::from_secs(8))
            .expect("prewarm expired");
        assert_eq!(control.op, quartz_protocol::ControlOp::UiShutdown);
        assert!(supervisor.open().is_none(), "wait for closing process");
        let started = supervisor.open_started.expect("pending open timer");
        assert_eq!(
            supervisor.exited(now + Duration::from_secs(8)),
            UiWake::OpenRequested
        );
        assert_eq!(supervisor.open_started, Some(started));
    }

    #[test]
    fn unregister_and_process_exit_clear_failed_open_timers() {
        let now = Instant::now();
        let mut supervisor = registered(quartz_protocol::UiState::Starting, now);
        supervisor.open().expect("show registered UI");
        supervisor.unregister(ConnectionId::for_test(2));
        assert!(supervisor.opening(), "unrelated connection ignored");
        assert!(supervisor.open_started.is_some());
        supervisor.unregister(ConnectionId::for_test(1));
        assert!(!supervisor.opening());
        assert_eq!(supervisor.open_started, None);
        assert_eq!(supervisor.exited(now), UiWake::Exited);

        let mut supervisor = registered(quartz_protocol::UiState::Starting, now);
        supervisor.open().expect("show registered UI");
        assert_eq!(supervisor.exited(now), UiWake::Exited);
        assert_eq!(supervisor.open_started, None);
    }

    #[test]
    fn shutdown_cancels_ui_deadlines_and_a_wait_without_a_process_can_time_out() {
        let now = Instant::now();
        let mut supervisor = UiProcessSupervisor::default();
        supervisor.configure_resident(ResidentEnabled::Enabled, now);
        assert_eq!(supervisor.ui.resident_wait(now), Some(Duration::ZERO));
        supervisor.begin_shutdown();
        assert_eq!(supervisor.ui.resident_wait(now), None);
        assert!(supervisor.maintain(now).is_none());
        assert!(supervisor.ui.process().is_none());
        let wake = MainWake::new(windows::Win32::Foundation::HWND::default()).expect("wake event");
        assert_eq!(
            supervisor
                .wait(&wake, Some(Duration::ZERO), now)
                .expect("native wait"),
            UiWake::Other
        );
    }

    #[test]
    fn native_wait_observes_process_exit_and_requests_an_open_queued_during_close() {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;

        let mut child = std::process::Command::new("cmd.exe")
            .args(["/C", "exit", "0"])
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .expect("short-lived child");
        let now = Instant::now();
        let mut supervisor = UiProcessSupervisor::default();
        supervisor.register(
            ConnectionId::for_test(1),
            UiPeer {
                pid: crate::process_id::ProcessId::new(child.id()),
                state: quartz_protocol::UiState::Prewarming,
            },
            now,
        );
        assert!(supervisor.ui.process().is_some(), "adopted child handle");
        assert!(supervisor.maintain(now + Duration::from_secs(8)).is_some());
        assert!(supervisor.open().is_none(), "open waits for closing child");
        child.wait().expect("child exited");
        let wake = MainWake::new(windows::Win32::Foundation::HWND::default()).expect("wake event");
        assert_eq!(
            supervisor
                .wait(&wake, Some(Duration::ZERO), now)
                .expect("native wait"),
            UiWake::OpenRequested
        );
        assert!(supervisor.ui.process().is_none(), "released exited handle");
        assert!(
            supervisor.open_started.is_some(),
            "retain pending open timer"
        );
    }

    #[test]
    fn logical_day_wait_clamps_finite_values_below_the_infinite_sentinel() {
        assert_eq!(wait_milliseconds(Some(Duration::ZERO)), 0);
        assert_eq!(wait_milliseconds(Some(Duration::from_nanos(1))), 1);
        assert_eq!(wait_milliseconds(Some(Duration::from_millis(1))), 1);
        assert_eq!(
            wait_milliseconds(Some(Duration::from_millis(u64::from(INFINITE)))),
            MAX_FINITE_WAIT
        );
        assert_eq!(wait_milliseconds(Some(Duration::MAX)), MAX_FINITE_WAIT);
        assert_eq!(wait_milliseconds(None), INFINITE);
    }
}
