//! UI child creation without a command shell or additional waiting thread.

use std::{ffi::OsString, os::windows::ffi::OsStrExt};

use snafu::{ResultExt, Snafu};
use windows::{
    Win32::System::Threading::{
        self, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTF_FORCEONFEEDBACK, STARTUPINFOW,
    },
    core::{PCWSTR, PWSTR},
};

use super::handle::OwnedHandle;
use quartz_core::{
    contracts::ProcessId,
    presentation::{LaunchIntent, PowerSource},
};

/// Failures while resolving the executable and creating the UI child.
#[derive(Debug, Snafu)]
pub(super) enum LaunchUiError {
    #[snafu(display("could not resolve Quartz executable path (current_exe)"))]
    ResolveExecutable { source: std::io::Error },
    #[snafu(display("could not create UI child process (CreateProcessW)"))]
    CreateProcess { source: windows::core::Error },
}

/// Failures while resolving the executable or starting the error UI process.
#[derive(Debug, Snafu)]
pub(super) enum LaunchCoreErrorUiError {
    #[snafu(display("could not resolve executable for core error UI"))]
    ErrorExecutable { source: std::io::Error },
    #[snafu(display("could not create core error UI process"))]
    ErrorProcess { source: std::io::Error },
    #[snafu(display("could not encode core startup diagnostics"))]
    Diagnostics { source: serde_json::Error },
}

/// Owns the launched UI process handle until exit is observed.
#[derive(Debug)]
pub(super) struct UiProcess {
    handle: OwnedHandle,
    pid: ProcessId,
}
impl UiProcess {
    /// Creates the UI child from the absolute path of the running executable.
    ///
    /// # Errors
    /// Returns executable-path lookup or CreateProcessW failures.
    pub(super) fn launch(intent: LaunchIntent) -> Result<Self, LaunchUiError> {
        let executable = std::env::current_exe().context(ResolveExecutableSnafu)?;
        let application: Vec<_> = executable
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut command = OsString::from("\"");
        command.push(executable.as_os_str());
        command.push("\" ui");
        if matches!(intent, LaunchIntent::Prewarm | LaunchIntent::Resident) {
            command.push(" --prewarm");
        }
        let mut command: Vec<_> = command.encode_wide().chain(Some(0)).collect();
        let startup = STARTUPINFOW {
            cb: const { super::structure_size::<STARTUPINFOW>() },
            dwFlags: match intent {
                LaunchIntent::Show => STARTF_FORCEONFEEDBACK,
                LaunchIntent::Prewarm | LaunchIntent::Resident => Default::default(),
            },
            ..Default::default()
        };
        let mut information = PROCESS_INFORMATION::default();
        // SAFETY: Both UTF-16 strings are terminated and remain live; the command buffer is writable.
        // current_exe is absolute, application is explicit, and no handles are inherited by the child.
        unsafe {
            Threading::CreateProcessW(
                PCWSTR(application.as_ptr()),
                Some(PWSTR(command.as_mut_ptr())),
                None,
                None,
                false,
                PROCESS_CREATION_FLAGS::default(),
                None,
                None,
                &startup,
                &mut information,
            )
        }
        .context(CreateProcessSnafu)?;
        // SAFETY: CreateProcessW succeeded and transferred ownership of both returned kernel handles.
        let process = unsafe { OwnedHandle::from_raw(information.hProcess) };
        // SAFETY: CreateProcessW transferred the separate thread handle as well.
        let _thread = unsafe { OwnedHandle::from_raw(information.hThread) };
        let pid = ProcessId::new(information.dwProcessId);
        tracing::info!(%pid, ?intent, "UI child started");
        Ok(Self {
            handle: process,
            pid,
        })
    }
    /// Opens the access needed for exit observation and exit-code logging.
    pub(super) fn adopt(pid: ProcessId) -> Result<Self, AdoptUiError> {
        // SAFETY: The PID was verified by the pipe transport; the handle is not inherited.
        let handle = unsafe {
            Threading::OpenProcess(
                Threading::PROCESS_SYNCHRONIZE | Threading::PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid.raw(),
            )
        }
        .context(AdoptUiSnafu)?;
        // SAFETY: OpenProcess transferred unique ownership of a valid process handle.
        let handle = unsafe { OwnedHandle::from_raw(handle) };
        Ok(Self { handle, pid })
    }
    pub(super) fn log_exit(&self) {
        let mut exit_code = 0;
        // SAFETY: The owned process handle includes query access and exit_code is writable storage.
        match unsafe { Threading::GetExitCodeProcess(self.raw(), &mut exit_code) } {
            Ok(()) => tracing::info!(pid = %self.pid, exit_code, "UI process exited"),
            Err(error) => {
                tracing::error!(pid = %self.pid, %error, "could not read UI process exit code")
            }
        }
    }
    pub(super) fn raw(&self) -> windows::Win32::Foundation::HANDLE {
        self.handle.raw()
    }
}

impl quartz_core::presentation::UiProcess for UiProcess {
    fn pid(&self) -> ProcessId {
        self.pid
    }
}

#[derive(Debug, Snafu)]
#[snafu(display("could not open UI process for exit observation (OpenProcess)"))]
pub(super) struct AdoptUiError {
    source: windows::core::Error,
}

/// Borrows the startup failure passed to a standalone error UI process.
#[derive(Debug)]
pub(super) struct CoreErrorUi<'error> {
    error: &'error quartz_schema::startup_error::CoreError,
}
impl<'error> CoreErrorUi<'error> {
    pub(super) fn new(error: &'error quartz_schema::startup_error::CoreError) -> Self {
        Self { error }
    }
    pub(super) fn launch(&self) -> Result<(), LaunchCoreErrorUiError> {
        let executable = std::env::current_exe().context(ErrorExecutableSnafu)?;
        let mut command = std::process::Command::new(executable);
        command
            .arg("ui")
            .arg("--core-error")
            .arg(Into::<&'static str>::into(self.error.code));
        command
            .arg("--core-diagnostics")
            .arg(serde_json::to_string(&self.error.diagnostics).context(DiagnosticsSnafu)?);
        for backup in &self.error.backup_paths {
            command.arg("--backup-path").arg(backup);
        }
        // Command quotes each native Windows argument, including Unicode paths and spaces.
        let child = command.spawn().context(ErrorProcessSnafu)?;
        tracing::info!(pid=child.id(),code=%self.error.code,backup_paths=?self.error.backup_paths,"core error UI started");
        // Dropping Child closes its process handle without terminating the UI.
        Ok(())
    }
}

/// ACLineStatus values from SYSTEM_POWER_STATUS.
const AC_OFFLINE: u8 = 0;
const AC_ONLINE: u8 = 1;
#[derive(Debug, Snafu)]
#[snafu(module(read_power_source_error))]
pub(super) enum ReadPowerSourceError {
    #[snafu(display("could not read power source (GetSystemPowerStatus)"))]
    Read { source: windows::core::Error },
    #[snafu(display("unknown AC line status: {status}"))]
    Unknown { status: u8 },
}
/// Remembers the last observed status so hover failures are reported once per transition.
#[derive(Debug, Default)]
pub(super) struct PowerChecks {
    previous: Option<PowerObservation>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PowerObservation {
    Ac,
    Battery,
    Unknown(u8),
    ReadFailure(windows::core::HRESULT),
}
impl PowerChecks {
    pub(super) fn read(
        &mut self,
        read: impl FnOnce() -> Result<PowerSource, ReadPowerSourceError>,
        mut warn: impl FnMut(&ReadPowerSourceError),
    ) -> Option<PowerSource> {
        let result = read();
        let observation = match &result {
            Ok(PowerSource::Ac) => PowerObservation::Ac,
            Ok(PowerSource::Battery) => PowerObservation::Battery,
            Err(ReadPowerSourceError::Unknown { status }) => PowerObservation::Unknown(*status),
            Err(ReadPowerSourceError::Read { source }) => {
                PowerObservation::ReadFailure(source.code())
            }
        };
        let changed = self.previous != Some(observation);
        self.previous = Some(observation);
        match result {
            Ok(power) => Some(power),
            Err(error) => {
                if changed {
                    warn(&error);
                }
                None
            }
        }
    }
}
pub(super) trait PowerSourceWindowsExt: Sized {
    fn read() -> Result<Self, ReadPowerSourceError>;
    fn from_ac_line_status(status: u8) -> Result<Self, ReadPowerSourceError>;
}

impl PowerSourceWindowsExt for PowerSource {
    fn read() -> Result<Self, ReadPowerSourceError> {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: status is writable storage for the complete native power status structure.
        unsafe { GetSystemPowerStatus(&mut status) }.context(read_power_source_error::ReadSnafu)?;
        Self::from_ac_line_status(status.ACLineStatus)
    }
    fn from_ac_line_status(status: u8) -> Result<Self, ReadPowerSourceError> {
        match status {
            AC_OFFLINE => Ok(Self::Battery),
            AC_ONLINE => Ok(Self::Ac),
            status => Err(ReadPowerSourceError::Unknown { status }),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_power_failures_warn_once_until_status_changes() {
        let mut checks = PowerChecks::default();
        let warnings = std::cell::Cell::new(0);
        let mut read = |status| {
            checks.read(
                || PowerSource::from_ac_line_status(status),
                |_| warnings.set(warnings.get() + 1),
            )
        };
        assert!(read(u8::MAX).is_none());
        assert!(read(u8::MAX).is_none());
        assert_eq!(warnings.get(), 1);
        assert_eq!(read(AC_ONLINE), Some(PowerSource::Ac));
        assert!(read(u8::MAX).is_none());
        assert_eq!(warnings.get(), 2);
        assert!(read(2).is_none());
        assert_eq!(warnings.get(), 3);
    }
    #[test]
    fn power_source_codes_are_typed_and_unknown_is_an_error() {
        assert_eq!(
            PowerSource::from_ac_line_status(AC_ONLINE).expect("AC"),
            PowerSource::Ac
        );
        assert_eq!(
            PowerSource::from_ac_line_status(AC_OFFLINE).expect("battery"),
            PowerSource::Battery
        );
        assert!(matches!(
            PowerSource::from_ac_line_status(u8::MAX),
            Err(ReadPowerSourceError::Unknown { .. })
        ));
    }
}
