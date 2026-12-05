//! IPC self-regulation integration tests using the signal command.

use crate::core::app::selfreg::calls::error;
use crate::core::app::selfreg::calls::focus;
use crate::core::app::{
    SelfregPort,
    selfreg::{Snapshot, view::projection as view},
};
use crate::ipc::selfreg::ReadRequest;
use quartz_data::store::{Store, selfreg as storage};

mod tests;
