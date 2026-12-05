use super::{PendingCall, ReadRequest};
use crate::core::app::selfreg::adapters::signal;
use crate::core::app::selfreg::calls::{focus, policy};
use crate::core::app::{SelfregPort, selfreg::toast::Activation};
use quartz_protocol::ProtocolError;

/// Decoded self-regulation operation, including toast handoffs through `ui.open`.
#[derive(Debug)]
pub enum IpcCall {
    Read(ReadRequest),
    Focus(focus::WriteRequest),
    Policy(policy::WriteRequest),
    External(signal::Request),
    FocusPreview(quartz_schema::selfreg::FocusPreviewAllowRequest),
    PolicyEvaluate(quartz_schema::selfreg::PolicyEvaluateRequest),
    Toast(Activation),
}

impl IpcCall {
    pub(in crate::ipc) fn submit(self, port: &SelfregPort) -> Result<PendingCall, ProtocolError> {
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
