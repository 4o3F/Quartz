//! Runtime integration tests using the bin capture fixture and signal command.

pub(crate) use crate::core::app::{
    CallPlatformPortError, CaptureSender, CorePipe, CoreRuntime, Observation, ObservedEvent,
    PlatformPorts, RuntimeExit, SHUTDOWN_TIMEOUT, StartCoreError,
};
use quartz_core::core::app::test_support::CONTROL_CAPACITY;

mod tests;
