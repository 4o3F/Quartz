//! Startup, resident sessions and recovery windows.

mod hwnd;
mod recovery_window;
mod session;
mod single_instance;
mod state;
mod window;

pub use single_instance::{RunOptions, RunUiError};
