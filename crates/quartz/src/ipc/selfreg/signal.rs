#[cfg(all(test, windows))]
pub(crate) use crate::core::app::selfreg::calls::signal::response;
pub(crate) use crate::core::app::selfreg::calls::signal::{Request, Sources};

use super::{bad, error};
use quartz_protocol as wire;

impl Request {
    pub(crate) fn decode(
        op: wire::Op,
        body: serde_json::Value,
    ) -> Result<Self, wire::ProtocolError> {
        Ok(match op {
            wire::Op::SignalSourcesCreate => {
                Self::Sources(Sources::Create(serde_json::from_value(body).map_err(bad)?))
            }
            wire::Op::SignalSourcesUpdate => {
                Self::Sources(Sources::Update(serde_json::from_value(body).map_err(bad)?))
            }
            wire::Op::SignalSourcesRotate => {
                Self::Sources(Sources::Rotate(serde_json::from_value(body).map_err(bad)?))
            }
            wire::Op::SignalSourcesDelete => {
                Self::Sources(Sources::Delete(serde_json::from_value(body).map_err(bad)?))
            }
            wire::Op::SignalStart
            | wire::Op::SignalReserve
            | wire::Op::SignalImmediate
            | wire::Op::SignalReport
            | wire::Op::SignalPolicyEvidence
            | wire::Op::SignalHeartbeat => Self::Signal {
                op,
                envelope: serde_json::from_value(body)
                    .map_err(|_| error(wire::ErrorKind::SignalRejected))?,
            },
            _ => return Err(error(wire::ErrorKind::UnknownOp)),
        })
    }
}
