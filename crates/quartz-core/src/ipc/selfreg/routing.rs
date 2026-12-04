use super::{PendingCall, ReadRequest, error};
use crate::core::app::selfreg::calls::{focus, policy, signal};
use crate::core::app::{SelfregPort, selfreg::toast::Activation};
use quartz_protocol::{ErrorKind, ProtocolError};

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
