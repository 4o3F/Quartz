//! Typed nonblocking port to capture; assembly supplies clock and queue ownership.

use quartz_protocol::ProtocolError;
use quartz_schema::timed::TimedPolicyResponse;
use std::{sync::Arc, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimedDeadline {
    UtcMillis(i64),
    After(Duration),
    NextLogicalDay,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimedCommand {
    Pause(TimedDeadline),
    Resume,
    KeepTiming(TimedDeadline),
    EnablePrivacy(TimedDeadline),
    DisablePrivacy,
}
#[derive(Clone)]
pub struct TimedPolicyPort {
    submit: Arc<dyn Fn(TimedCommand) -> Result<TimedPolicyResponse, ProtocolError> + Send + Sync>,
}
impl std::fmt::Debug for TimedPolicyPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimedPolicyPort").finish_non_exhaustive()
    }
}
impl TimedPolicyPort {
    pub fn new(
        submit: impl Fn(TimedCommand) -> Result<TimedPolicyResponse, ProtocolError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            submit: Arc::new(submit),
        }
    }
    pub fn call(&self, command: TimedCommand) -> Result<TimedPolicyResponse, ProtocolError> {
        (self.submit)(command)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn unavailable() -> Self {
        Self::new(|_| Err(ProtocolError::new(quartz_protocol::ErrorKind::Internal)))
    }
}
