pub use crate::core::app::selfreg::calls::focus::WriteRequest;
#[cfg(any(test, feature = "test-support"))]
pub use crate::core::app::selfreg::calls::focus::protocol_error;

use super::{bad, error};
use quartz_protocol as wire;

impl WriteRequest {
    pub fn decode(op: wire::Op, body: serde_json::Value) -> Result<Self, wire::ProtocolError> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selfreg_report_rejects_fact_id_overflow_as_bad_request() {
        for kind in ["foreground", "availability"] {
            for field in ["first", "last"] {
                for invalid in [
                    serde_json::json!("malformed"),
                    serde_json::json!(9_223_372_036_854_775_808_u64),
                    serde_json::json!(u64::MAX),
                ] {
                    let mut body = serde_json::json!({
                        "request_uuid": "00000000-0000-4000-8000-000000000001",
                        "expected_version": 4,
                        "target": {"kind": "task", "object": "00000000-0000-4000-8000-000000000002", "generation": 2, "session_uuid": "00000000-0000-4000-8000-000000000003"},
                        "evidence": {"kind": "facts", "fact_kind": kind, "first": 1, "last": 2}
                    });
                    body["evidence"][field] = invalid;
                    let error = WriteRequest::decode(wire::Op::FocusReport, body)
                        .expect_err("invalid evidence ID");
                    assert_eq!(error.kind, wire::ErrorKind::BadRequest);
                }
            }
        }
    }
}
