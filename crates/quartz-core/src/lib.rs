//! Core runtime, persistence coordination, IPC, and platform-independent UI state.

#![warn(unnameable_types)]

mod app_icons;
pub(crate) mod core;
pub mod ipc;
pub mod logging;
pub(crate) mod persistence;
mod process_id;
mod query_limits;
pub(crate) mod selfreg_external;
mod tray_mark;
mod tray_summary;
mod tray_tooltip;
mod ui_state;

#[cfg(test)]
mod tests;

pub(crate) use process_id::ProcessId;

pub(crate) use query_limits::QUERY_LIMITS;

pub mod capture;
pub mod contracts;
pub mod ports;
pub mod presentation;
pub mod runtime;
pub mod selfreg;
pub mod signals;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
