//! Self-regulation snapshots, publications, request ports, and platform interactions.

pub use crate::core::app::selfreg::Snapshot;
pub use crate::core::app::{
    SELFREG_REQUEST_CAPACITY, SelfregAction, SelfregAdmissionError, SelfregIntent, SelfregPort,
    SelfregPublication, SelfregResponse,
};

pub mod toast;

pub mod tray;
