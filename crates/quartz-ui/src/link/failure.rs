#[cfg(windows)]
use super::StartCoreError;
#[cfg(windows)]
use crate::failure::{Failure, FailureKind};
#[cfg(windows)]
use crate::request::RequestCoreError;

#[cfg(windows)]
impl Failure {
    pub(crate) fn from_request(error: &RequestCoreError) -> Self {
        match error {
            RequestCoreError::Closed => Self::new(FailureKind::InterfaceUnavailable),
            RequestCoreError::Disconnected => Self::new(FailureKind::CoreNotRunning),
            RequestCoreError::Timeout => Self::new(FailureKind::ConnectTimeout),
            RequestCoreError::Busy => Self::new(FailureKind::PipeBusy),
            RequestCoreError::Call { source } => Self::from_connection(source),
        }
    }
    pub(crate) fn from_start(error: &StartCoreError) -> Self {
        match error {
            StartCoreError::Closed => Self::new(FailureKind::InterfaceUnavailable),
            StartCoreError::Launch { .. } => Self::new(FailureKind::CoreStartFailed),
            StartCoreError::Exited { code } => Self::from_core_exit(*code),
            StartCoreError::Connect { source } => Self::from_connection(source),
        }
    }
}
