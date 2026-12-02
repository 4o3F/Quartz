pub(crate) use crate::core::app::selfreg::calls::focus::WriteRequest;
#[cfg(test)]
pub(crate) use crate::core::app::selfreg::calls::focus::protocol_error;

use super::{bad, error};
use quartz_protocol as wire;

impl WriteRequest {
    pub(crate) fn decode(
        op: wire::Op,
        body: serde_json::Value,
    ) -> Result<Self, wire::ProtocolError> {
        match op {
            wire::Op::FocusSaveChain => serde_json::from_value(body).map(Self::Save),
            wire::Op::FocusCreate => serde_json::from_value(body).map(Self::Create),
            wire::Op::FocusUpdate => serde_json::from_value(body).map(Self::Update),
            wire::Op::FocusArchive => serde_json::from_value(body).map(Self::Archive),
            wire::Op::FocusStart => serde_json::from_value(body).map(Self::Start),
            wire::Op::FocusReserve => serde_json::from_value(body).map(Self::Reserve),
            wire::Op::FocusImmediate => serde_json::from_value(body).map(Self::Immediate),
            wire::Op::FocusComplete => serde_json::from_value(body).map(Self::Complete),
            wire::Op::FocusAbandon => serde_json::from_value(body).map(Self::Abandon),
            wire::Op::FocusReport => serde_json::from_value(body).map(Self::Report),
            wire::Op::FocusJudgeFail => serde_json::from_value(body).map(Self::JudgeFail),
            wire::Op::FocusJudgeAllow => serde_json::from_value(body).map(Self::JudgeAllow),
            _ => return Err(error(wire::ErrorKind::UnknownOp)),
        }
        .map_err(bad)
    }
}
