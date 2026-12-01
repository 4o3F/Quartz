use super::{Reply, bad, error};
use crate::core::app::{SelfregAction, SelfregPort};
use quartz_protocol as wire;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "op", content = "body")]
pub(crate) enum WriteRequest {
    Create(wire::PolicyCreateRequest),
    GroupCreate(wire::PolicyGroupCreateRequest),
    GroupRelightMember(wire::PolicyGroupRelightMemberRequest),
    Update(wire::PolicyUpdateRequest),
    Archive(wire::PolicyArchiveRequest),
    Strengthen(wire::PolicyStrengthenRequest),
    Freeze(wire::PolicyFreezeRequest),
    Unfreeze(wire::PolicyUnfreezeRequest),
    Light(wire::PolicyLightRequest),
    Extinguish(wire::PolicyExtinguishRequest),
    Settle(wire::PolicySettleRequest),
}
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
    pub(crate) fn identity(&self) -> (&wire::SelfregRequestUuid, wire::SelfregVersion) {
        match self {
            Self::GroupCreate(r) => (&r.request_uuid, r.expected_version),
            Self::GroupRelightMember(r) => (&r.request_uuid, r.expected_version),
            Self::Create(r) => (&r.request_uuid, r.expected_version),
            Self::Update(r) => (&r.request_uuid, r.expected_version),
            Self::Archive(r) => (&r.request_uuid, r.expected_version),
            Self::Strengthen(r) => (&r.request_uuid, r.expected_version),
            Self::Freeze(r) => (&r.request_uuid, r.expected_version),
            Self::Unfreeze(r) => (&r.request_uuid, r.expected_version),
            Self::Light(r) => (&r.request_uuid, r.expected_version),
            Self::Extinguish(r) => (&r.request_uuid, r.expected_version),
            Self::Settle(r) => (&r.request_uuid, r.expected_version),
        }
    }
}
#[derive(Debug)]
pub(crate) struct WriteCall {
    pub request: WriteRequest,
    pub reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, wire::ProtocolError>>,
}
#[derive(Debug)]
pub(crate) struct EvaluateCall {
    pub request: wire::PolicyEvaluateRequest,
    pub reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, wire::ProtocolError>>,
}
impl SelfregPort {
    pub(crate) fn policy(&self, request: WriteRequest) -> Result<Reply, wire::ProtocolError> {
        let (reply, received) = tokio::sync::oneshot::channel();
        self.submit(SelfregAction::Policy(Box::new(WriteCall {
            request,
            reply,
        })))
        .map_err(|_| error(wire::ErrorKind::Busy))?;
        Ok(received)
    }
    pub(crate) fn evaluate_policy(
        &self,
        request: wire::PolicyEvaluateRequest,
    ) -> Result<Reply, wire::ProtocolError> {
        let (reply, received) = tokio::sync::oneshot::channel();
        self.submit(SelfregAction::PolicyEvaluate(Box::new(EvaluateCall {
            request,
            reply,
        })))
        .map_err(|_| error(wire::ErrorKind::Busy))?;
        Ok(received)
    }
}
