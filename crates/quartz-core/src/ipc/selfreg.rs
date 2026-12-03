pub mod focus;
pub mod policy;
pub mod signal;

#[cfg(any(test, feature = "test-support"))]
pub use crate::core::app::selfreg::calls::view;
pub use crate::core::app::selfreg::calls::{ReadRequest, Reply, internal};
use crate::core::app::selfreg::calls::{bad, error};
use quartz_protocol as wire;
use serde_json::Value;

impl ReadRequest {
    pub fn decode(op: wire::Op, body: Value) -> Result<Self, wire::ProtocolError> {
        use wire::Op;
        match op {
            Op::FocusChains => serde_json::from_value(body).map(Self::Chains),
            Op::FocusGet => serde_json::from_value(body).map(Self::Get),
            Op::FocusHistory => serde_json::from_value(body).map(Self::FocusHistory),
            Op::PolicyLibrary => serde_json::from_value(body).map(Self::Library),
            Op::PolicyTree => serde_json::from_value(body).map(Self::Tree),
            Op::PolicyHistory => serde_json::from_value(body).map(Self::PolicyHistory),
            Op::PolicyReview => serde_json::from_value(body).map(Self::Review),
            Op::PolicyPreviewExtinguish => serde_json::from_value(body).map(Self::Preview),
            Op::SignalSourcesList => serde_json::from_value(body).map(Self::Sources),
            _ => return Err(error(wire::ErrorKind::UnknownOp)),
        }
        .map_err(bad)
    }
}
