//! Typed nonblocking port to capture; assembly supplies clock and queue ownership.

use quartz_protocol::{ProtocolError, timed::TimedPolicyResponse};
use std::{sync::Arc, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TimedDeadline {
    UtcMillis(i64),
    After(Duration),
    NextLogicalDay,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TimedCommand {
    Pause(TimedDeadline),
    Resume,
    KeepTiming(TimedDeadline),
    EnablePrivacy(TimedDeadline),
    DisablePrivacy,
}
#[derive(Clone)]
pub(crate) struct TimedPolicyPort {
    submit: Arc<dyn Fn(TimedCommand) -> Result<TimedPolicyResponse, ProtocolError> + Send + Sync>,
}
impl TimedPolicyPort {
    pub(crate) fn new(
        submit: impl Fn(TimedCommand) -> Result<TimedPolicyResponse, ProtocolError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            submit: Arc::new(submit),
        }
    }
    pub(crate) fn call(&self, command: TimedCommand) -> Result<TimedPolicyResponse, ProtocolError> {
        (self.submit)(command)
    }
    #[cfg(test)]
    pub(crate) fn unavailable() -> Self {
        Self::new(|_| Err(ProtocolError::new(quartz_protocol::ErrorKind::Internal)))
    }
}
