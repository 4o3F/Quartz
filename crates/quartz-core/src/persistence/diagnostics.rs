//! Process-specific write diagnostics.
use crate::persistence::ports::AccessAutostartError;
pub(crate) use quartz_data::store::{DataFailure, WriteFailure};
pub(crate) trait WriteFailureExt {
    fn into_protocol_error(self) -> quartz_protocol::ProtocolError;
    fn run_title_purge(error: &super::data::RunTitlePurgeError) -> Self;
}
impl WriteFailureExt for WriteFailure {
    fn into_protocol_error(self) -> quartz_protocol::ProtocolError {
        super::data_error::data_error(self.into_data_error())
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

#[derive(Debug)]
pub(crate) enum AutostartFailure {
    ResolveExecutable,
    EncodeExecutablePath,
    ReadRegistry,
    WriteRegistry,
    DeleteRegistry,
    ConvertRegistryLength,
    DecodeRegistryValue,
}
impl From<&AccessAutostartError> for AutostartFailure {
    fn from(error: &AccessAutostartError) -> Self {
        match error {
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
        }
    }
}
impl AutostartFailure {
    pub(crate) fn into_protocol_error(self) -> quartz_protocol::ProtocolError {
        tracing::error!(failure = ?self, "autostart registry access failed");
        quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::Internal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek};

    #[test]
    fn autostart_diagnostics_keep_the_failure_class_and_redact_source_messages() {
        let mut log = tempfile::tempfile().expect("log");
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(log.try_clone().expect("writer")))
            .finish();
        let error = AccessAutostartError::ReadRegistry {
            source: Box::new(std::io::Error::other(
                "private executable path and registry value",
            )),
        };
        let response = tracing::subscriber::with_default(subscriber, || {
            AutostartFailure::from(&error).into_protocol_error()
        });
        assert_eq!(
            serde_json::to_vec(&response).expect("response"),
            serde_json::to_vec(&quartz_protocol::ProtocolError::new(
                quartz_protocol::ErrorKind::Internal
            ))
            .expect("internal response")
        );
        log.rewind().expect("rewind");
        let mut text = String::new();
        log.read_to_string(&mut text).expect("diagnostic");
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains("ReadRegistry"));
        assert!(text.contains("autostart registry access failed"));
        assert!(!text.contains("private executable path and registry value"));
    }
}
