//! Self-regulation snapshots, publications, request ports, and platform interactions.

pub use crate::core::app::selfreg::Snapshot;
pub use crate::core::app::{
    SELFREG_REQUEST_CAPACITY, SelfregAdmissionError, SelfregIntent, SelfregPort, SelfregPublication,
};

pub use crate::core::app::selfreg::hotkeys::HotkeyRequest;

pub mod toast;

pub mod tray;
