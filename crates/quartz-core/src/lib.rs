//! Core runtime, persistence coordination, IPC, and platform-independent UI state.

#[cfg(any(windows, test, feature = "test-support"))]
mod app_icons;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod core;
#[cfg(any(windows, test, feature = "test-support"))]
mod instance_name;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod ipc;
pub mod logging;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod persistence;
#[cfg(any(windows, test, feature = "test-support"))]
mod process_id;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod selfreg_external;
#[cfg(any(windows, test, feature = "test-support"))]
mod tray_mark;
#[cfg(any(windows, test, feature = "test-support"))]
mod tray_summary;
#[cfg(any(windows, test, feature = "test-support"))]
mod tray_tooltip;
#[cfg(any(windows, test, feature = "test-support"))]
mod ui_state;

#[cfg(test)]
mod tests;

#[cfg(any(windows, test, feature = "test-support"))]
pub use app_icons::{IconExtractor, IconPort, JoinIconWorkerError};

#[cfg(any(windows, test, feature = "test-support"))]
pub use instance_name::UserSid;

#[cfg(any(windows, test, feature = "test-support"))]
pub use process_id::ProcessId;

#[cfg(any(windows, test, feature = "test-support"))]
pub use tray_mark::{TaskbarTheme, TrayBase, render as render_tray_mark};

#[cfg(any(windows, test, feature = "test-support"))]
pub use tray_summary::{TraySummary, TrayText};

#[cfg(any(windows, test, feature = "test-support"))]
pub use tray_tooltip::{
    FormatTrayTooltipError, SelfregBadge, SelfregIndicator, TrayTooltip, TrayTooltipText,
};

#[cfg(any(windows, test, feature = "test-support"))]
pub use ui_state::{ExitUi, LaunchIntent, PowerSource, RegisterUi, UiControl, UiProcess, UiState};
