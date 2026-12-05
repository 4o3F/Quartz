use super::{Reply, error};
use crate::core::app::{SelfregAction, SelfregPort};
use quartz_schema as wire;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "op", content = "body")]
pub enum WriteRequest {
    Create(wire::selfreg::PolicyCreateRequest),
    GroupCreate(wire::selfreg::PolicyGroupCreateRequest),
    GroupRelightMember(wire::selfreg::PolicyGroupRelightMemberRequest),
    Update(wire::selfreg::PolicyUpdateRequest),
    Archive(wire::selfreg::PolicyArchiveRequest),
    Strengthen(wire::selfreg::PolicyStrengthenRequest),
    Freeze(wire::selfreg::PolicyFreezeRequest),
    Unfreeze(wire::selfreg::PolicyUnfreezeRequest),
    Light(wire::selfreg::PolicyLightRequest),
    Extinguish(wire::selfreg::PolicyExtinguishRequest),
    Settle(wire::selfreg::PolicySettleRequest),
}
impl WriteRequest {
    pub(crate) fn identity(
        &self,
    ) -> (
        &wire::selfreg::SelfregRequestUuid,
        wire::selfreg::SelfregVersion,
    ) {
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
pub struct WriteCall {
    pub request: WriteRequest,
    pub reply: tokio::sync::oneshot::Sender<
        Result<wire::selfreg::SelfregReceipt, quartz_protocol::ProtocolError>,
    >,
}
#[derive(Debug)]
pub struct EvaluateCall {
    pub request: wire::selfreg::PolicyEvaluateRequest,
    pub reply: tokio::sync::oneshot::Sender<
        Result<wire::selfreg::PolicyEvaluateResponse, quartz_protocol::ProtocolError>,
    >,
}
impl SelfregPort {
    pub(crate) fn policy(
        &self,
        request: WriteRequest,
    ) -> Result<Reply<wire::selfreg::SelfregReceipt>, quartz_protocol::ProtocolError> {
        let (reply, received) = tokio::sync::oneshot::channel();
        self.submit_call(SelfregAction::Policy(Box::new(WriteCall {
            request,
            reply,
        })))
        .map_err(|_| error(quartz_protocol::ErrorKind::Busy))?;
        Ok(received)
    }
    pub(crate) fn evaluate_policy(
        &self,
        request: wire::selfreg::PolicyEvaluateRequest,
    ) -> Result<Reply<wire::selfreg::PolicyEvaluateResponse>, quartz_protocol::ProtocolError> {
        let (reply, received) = tokio::sync::oneshot::channel();
        self.submit_call(SelfregAction::PolicyEvaluate(Box::new(EvaluateCall {
            request,
            reply,
        })))
        .map_err(|_| error(quartz_protocol::ErrorKind::Busy))?;
        Ok(received)
    }
}
