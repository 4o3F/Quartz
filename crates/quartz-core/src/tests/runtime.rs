//! Runtime integration tests using the persistence capture fixture and signal command.

use crate::core::app::CONTROL_CAPACITY;
pub(crate) use crate::core::app::{
    CallPlatformPortError, CaptureSender, CorePipe, CoreRuntime, Observation, ObservedEvent,
    PlatformPorts, RuntimeExit, SHUTDOWN_TIMEOUT, StartCoreError,
};

mod tests;
