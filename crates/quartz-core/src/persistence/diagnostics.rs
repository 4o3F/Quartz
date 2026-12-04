//! Process-specific write diagnostics.
use crate::persistence::ports::AccessAutostartError;
pub(crate) use quartz_data::store::{AutostartFailure, DataFailure, WriteFailure};
pub(crate) trait WriteFailureExt {
    fn into_protocol_error(self) -> quartz_protocol::ProtocolError;
    fn autostart(error: &AccessAutostartError) -> Self;
    fn run_title_purge(error: &super::data::RunTitlePurgeError) -> Self;
}
impl WriteFailureExt for WriteFailure {
    fn into_protocol_error(self) -> quartz_protocol::ProtocolError {
        super::data_error::data_error(self.into_data_error())
    }
    fn autostart(error: &AccessAutostartError) -> Self {
        Self::Autostart(match error {
            AccessAutostartError::ResolveExecutable { .. } => AutostartFailure::ResolveExecutable,
            AccessAutostartError::EncodeExecutablePath => AutostartFailure::EncodeExecutablePath,
            AccessAutostartError::ReadRegistry { .. } => AutostartFailure::ReadRegistry,
            AccessAutostartError::WriteRegistry { .. } => AutostartFailure::WriteRegistry,
            AccessAutostartError::DeleteRegistry { .. } => AutostartFailure::DeleteRegistry,
            AccessAutostartError::ConvertRegistryLength { .. } => {
                AutostartFailure::ConvertRegistryLength
            }
            AccessAutostartError::DecodeRegistryValue { .. } => {
                AutostartFailure::DecodeRegistryValue
            }
        })
    }
    fn run_title_purge(error: &super::data::RunTitlePurgeError) -> Self {
        use super::data::RunTitlePurgeError;
        match error {
            RunTitlePurgeError::ReadRetention { source }
            | RunTitlePurgeError::ReadDayOffset { source } => Self::setting(source),
            RunTitlePurgeError::ResolveTimeZone | RunTitlePurgeError::ResolveCutoff { .. } => {
                Self::Data(DataFailure::TimeZone)
            }
            RunTitlePurgeError::Purge { source } => Self::title_purge(source),
        }
    }
}
