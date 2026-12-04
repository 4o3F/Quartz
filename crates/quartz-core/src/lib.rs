//! Core runtime, persistence coordination, IPC, and platform-independent UI state.

mod app_icons;
pub mod core;
mod instance_name;
pub mod ipc;
pub mod logging;
pub mod persistence;
mod process_id;
mod query_limits;
pub mod selfreg_external;
mod tray_mark;
mod tray_summary;
mod tray_tooltip;
mod ui_state;

#[cfg(test)]
mod tests;

pub use app_icons::{IconExtractor, IconPort, JoinIconWorkerError};

pub use instance_name::UserSid;

pub use process_id::ProcessId;

pub use tray_mark::{TaskbarTheme, TrayBase, render as render_tray_mark};

pub use tray_summary::{TraySummary, TrayText};

pub use tray_tooltip::{
    FormatTrayTooltipError, SelfregBadge, SelfregIndicator, TrayTooltip, TrayTooltipText,
};

pub use ui_state::{ExitUi, LaunchIntent, PowerSource, RegisterUi, UiControl, UiProcess, UiState};

pub use query_limits::QUERY_LIMITS;
