pub(crate) use crate::core::app::selfreg::calls::policy::WriteRequest;

use super::{bad, error};
use quartz_protocol as wire;

impl WriteRequest {
    pub(crate) fn decode(
        op: wire::Op,
        body: serde_json::Value,
    ) -> Result<Self, wire::ProtocolError> {
        match op {
            wire::Op::PolicyGroupCreate => serde_json::from_value(body).map(Self::GroupCreate),
            wire::Op::PolicyGroupRelightMember => {
                serde_json::from_value(body).map(Self::GroupRelightMember)
            }
            wire::Op::PolicyCreate => serde_json::from_value(body).map(Self::Create),
            wire::Op::PolicyUpdate => serde_json::from_value(body).map(Self::Update),
            wire::Op::PolicyArchive => serde_json::from_value(body).map(Self::Archive),
            wire::Op::PolicyStrengthen => serde_json::from_value(body).map(Self::Strengthen),
            wire::Op::PolicyFreeze => serde_json::from_value(body).map(Self::Freeze),
            wire::Op::PolicyUnfreeze => serde_json::from_value(body).map(Self::Unfreeze),
            wire::Op::PolicyLight => serde_json::from_value(body).map(Self::Light),
            wire::Op::PolicyExtinguish => serde_json::from_value(body).map(Self::Extinguish),
            wire::Op::PolicySettle => serde_json::from_value(body).map(Self::Settle),
            _ => return Err(error(wire::ErrorKind::UnknownOp)),
        }
        .map_err(bad)
    }
}
