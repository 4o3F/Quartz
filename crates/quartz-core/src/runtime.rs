//! Core startup, main-thread coordination, worker errors, and ordered shutdown.

pub use crate::core::app::coordinator::{Coordinator, next_wait};
pub use crate::core::app::{
    Autostart, CoreRuntime, DataDirectoryCoreLogExt, JoinWorkersError, MainReceiver,
    RequestShutdownError, RunWorkerError, RuntimeExit, SHUTDOWN_TIMEOUT, StartCoreError,
    StartWorkersError, StopCoreError,
};
