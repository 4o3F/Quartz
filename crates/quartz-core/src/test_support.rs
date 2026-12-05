//! Feature-gated fixtures and in-memory adapters for consumer integration tests.

pub fn in_memory_autostart(
    exe_path: impl Into<String>,
) -> std::sync::Arc<dyn crate::ports::AutostartPort> {
    crate::core::autostart::test_support::in_memory_autostart(exe_path).0
}
pub use crate::core::browser_hosts::test_support::in_memory_browser_hosts;
pub use crate::ipc::connection::test_support::MemoryClient;
pub use crate::ipc::outbox::{DAY_PUSH_INTERVAL, SEND_BUFFER_LIMIT};
pub use crate::persistence::dispatch::{SettingsPorts, WriteChannel};
pub use crate::persistence::query_dispatch::QueryChannel;
pub use crate::persistence::query_dispatch::test_support::TestDatabase;
pub use crate::persistence::test_support::CaptureFixture;
pub use crate::persistence::version_dispatch::{VersionChannel, VersionCommand, VersionPublisher};

pub use crate::core::app::Workers;

pub fn prepare_tray(
    request: crate::selfreg::tray::TrayRequest,
    snapshot: &crate::selfreg::Snapshot,
    context: &quartz_domain::selfreg::common::Context,
) -> Result<(quartz_domain::selfreg::ctdp::Command, i64), quartz_protocol::ProtocolError> {
    let prepared = request
        .prepare(snapshot, context)
        .map_err(crate::core::app::selfreg::calls::focus::protocol_error)?;
    let crate::core::app::selfreg::Command::Ctdp(command) = prepared.command else {
        unreachable!("tray preparation produces a CTDP command");
    };
    Ok((command, prepared.expected_version))
}
