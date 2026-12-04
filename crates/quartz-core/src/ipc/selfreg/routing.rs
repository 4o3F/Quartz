use super::{PendingCall, ReadRequest, error, focus, policy, signal};
use crate::core::app::{
    SelfregPort,
    selfreg::toast::{Activation, ForwardRequest},
};
use quartz_protocol::{ErrorKind, Op, OpFamily, ProtocolError};

/// Decoded self-regulation operation, including toast handoffs through `ui.open`.
#[derive(Debug)]
pub enum IpcCall {
    Read(ReadRequest),
    Focus(focus::WriteRequest),
    Policy(policy::WriteRequest),
    External(signal::Request),
    FocusPreview(quartz_protocol::selfreg::FocusPreviewAllowRequest),
    PolicyEvaluate(quartz_protocol::selfreg::PolicyEvaluateRequest),
    Toast(Activation),
}

impl IpcCall {
    pub(in crate::ipc) fn handles(op: Op, body: &serde_json::Value) -> bool {
        matches!(
            op.family(),
            OpFamily::Selfreg
                | OpFamily::Focus
                | OpFamily::Policy
                | OpFamily::Signal
                | OpFamily::SignalSources
        ) || (op == Op::UiOpen && body.get("toast").is_some())
    }

    pub(in crate::ipc) fn decode(op: Op, body: serde_json::Value) -> Result<Self, ProtocolError> {
        Ok(match op {
            Op::SelfregPage
            | Op::FocusChains
            | Op::FocusEvidence
            | Op::FocusGet
            | Op::FocusHistory
            | Op::PolicyLibrary
            | Op::PolicyTree
            | Op::PolicyHistory
            | Op::PolicyReview
            | Op::PolicyPreviewExtinguish
            | Op::SignalSourcesList => Self::Read(
                crate::persistence::query_dispatch::decode_selfreg_read(op, body)?,
            ),
            Op::FocusSaveChain
            | Op::FocusCreate
            | Op::FocusUpdate
            | Op::FocusArchive
            | Op::FocusStart
            | Op::FocusReserve
            | Op::FocusImmediate
            | Op::FocusComplete
            | Op::FocusAbandon
            | Op::FocusReport
            | Op::FocusJudgeFail
            | Op::FocusJudgeAllow => Self::Focus(focus::WriteRequest::decode(op, body)?),
            Op::FocusPreviewAllow => {
                Self::FocusPreview(serde_json::from_value(body).map_err(super::bad)?)
            }
            Op::PolicyCreate
            | Op::PolicyUpdate
            | Op::PolicyArchive
            | Op::PolicyGroupCreate
            | Op::PolicyGroupRelightMember
            | Op::PolicyStrengthen
            | Op::PolicyFreeze
            | Op::PolicyUnfreeze
            | Op::PolicyLight
            | Op::PolicyExtinguish
            | Op::PolicySettle => Self::Policy(policy::WriteRequest::decode(op, body)?),
            Op::PolicyEvaluate => {
                Self::PolicyEvaluate(serde_json::from_value(body).map_err(super::bad)?)
            }
            Op::SignalSourcesCreate
            | Op::SignalSourcesUpdate
            | Op::SignalSourcesRotate
            | Op::SignalSourcesDelete
            | Op::SignalStart
            | Op::SignalReserve
            | Op::SignalImmediate
            | Op::SignalReport
            | Op::SignalPolicyEvidence
            | Op::SignalHeartbeat => Self::External(signal::Request::decode(op, body)?),

            Op::UiOpen => {
                let request: ForwardRequest = serde_json::from_value(body).map_err(super::bad)?;
                Self::Toast(request.toast.parse().map_err(super::bad)?)
            }
            _ => return Err(error(ErrorKind::UnknownOp)),
        })
    }

    pub(in crate::ipc) fn submit(
        self,
        port: Option<&SelfregPort>,
    ) -> Result<PendingCall, ProtocolError> {
        let port = port.ok_or_else(|| error(ErrorKind::Busy))?;
        match self {
            Self::Read(request) => port.read(request).map(PendingCall::Read),
            Self::Focus(request) => port.focus(request).map(PendingCall::Focus),
            Self::Policy(request) => port.policy(request).map(PendingCall::Policy),
            Self::External(request) => port.signal(request).map(PendingCall::External),
            Self::FocusPreview(request) => {
                port.preview_focus(request).map(PendingCall::FocusPreview)
            }
            Self::PolicyEvaluate(request) => port
                .evaluate_policy(request)
                .map(PendingCall::PolicyEvaluate),
            Self::Toast(activation) => port.toast(activation).map(PendingCall::Toast),
        }
    }
}
