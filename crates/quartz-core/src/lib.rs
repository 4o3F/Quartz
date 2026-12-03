//! Core runtime, persistence coordination, IPC, and platform-independent UI state.

#[cfg(any(windows, test, feature = "test-support"))]
pub mod app_icons;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod core;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod instance_name;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod ipc;
pub mod logging;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod persistence;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod process_id;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod selfreg_external;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod tray_mark;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod tray_summary;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod tray_tooltip;
#[cfg(any(windows, test, feature = "test-support"))]
pub mod ui_state;

#[cfg(windows)]
pub mod os;

#[cfg(any(windows, test, feature = "test-support"))]
pub(crate) use quartz_data::{data_directory, query, rules, store};
