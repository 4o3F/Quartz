//! Feature-gated fixtures and in-memory adapters for consumer integration tests.

pub use crate::core::autostart::test_support::in_memory_autostart;
pub use crate::core::browser_hosts::test_support::in_memory_browser_hosts;
pub use crate::ipc::connection::test_support::MemoryClient;
pub use crate::ipc::outbox::{DAY_PUSH_INTERVAL, SEND_BUFFER_LIMIT};
pub use crate::persistence::dispatch::{SettingsPorts, WriteChannel};
pub use crate::persistence::query_dispatch::test_support::TestDatabase;
pub use crate::persistence::query_dispatch::{QueryChannel, QueryCommand};
pub use crate::persistence::test_support::CaptureFixture;
pub use crate::persistence::version_dispatch::{VersionChannel, VersionCommand, VersionPublisher};

pub use crate::core::app::selfreg::Command as SelfregCommand;
pub use crate::core::app::{CaptureLife, Observation, Workers};

pub use crate::core::app::selfreg::SelfregPortBuilder;
pub use crate::core::browser_hosts::test_support::{
    FakeBrowserHostFs, FakeBrowserHostRegistry, FakeBrowserHostRegistryFault, FakeBrowserHosts,
};
