//! Platform adapters and application service ports used to assemble the core.

pub use crate::app_icons::{IconExtractor, IconPort, JoinIconWorkerError};
pub use crate::core::app::ports::status::{
    BrowserStreamsHandle, LogicalDayTransition, LogicalDayUpdate, PublishedStatus,
    RefreshLogicalDay, StatusPublisher,
};
pub use crate::core::app::ports::summary::{SummaryChannel, SummaryPort, SummaryTask};
pub use crate::core::app::ports::timed::{TimedCommand, TimedDeadline};
pub use crate::core::app::ports::{
    ConnectionId, DatabasePlatformPorts, LocaleSource, LogicalDay, QueueUiError, Services,
    TimedPolicyPort, UiCommand, UiCommandChannel, UiCommands, UiPort,
};
pub use crate::core::app::{
    CallPlatformPortError, CaptureSender, CloseCaptureError, CorePipe, ObserveCaptureError,
    PipePorts, PlatformPorts, ShutdownPort,
};
pub use crate::core::autostart::{
    AccessAutostartError, AutostartPort, RunKeyAutostart, RunKeyRegistry,
};
pub use crate::core::browser_hosts::{
    BrowserHostFs, BrowserHostRegistry, BrowserHostsPort, BrowserHostsStatusFuture, FilePresence,
    ManageBrowserHostsError, NativeHostManager, RegistryHostEntry, StdBrowserHostFs,
};
pub use crate::ipc::browser::BrowserCapturePort;
pub use crate::persistence::dispatch::WritePort;
pub use crate::persistence::query_dispatch::{QueryPort, RuleReadReply};
pub use crate::persistence::version_dispatch::{PublishedVersions, SubscribeCommand, VersionPort};
