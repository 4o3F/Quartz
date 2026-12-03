//! IPC self-regulation integration tests using the signal command.

use crate::core::app::selfreg::calls::error;
use crate::ipc::selfreg::{ReadRequest, focus};
use crate::{
    core::app::{
        SelfregPort,
        selfreg::{
            Snapshot,
            calls::{json, view},
        },
    },
    store::{Store, selfreg as storage},
};

mod tests;
