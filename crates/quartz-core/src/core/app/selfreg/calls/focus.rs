use super::{Reply, error};
use crate::core::app::{SelfregAction, SelfregPort};
use quartz_schema as wire;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "op", content = "body")]
pub enum WriteRequest {
    Save(wire::selfreg::FocusSaveChainRequest),
    Create(wire::selfreg::FocusCreateRequest),
    Update(wire::selfreg::FocusUpdateRequest),
    Archive(wire::selfreg::FocusArchiveRequest),
    Start(wire::selfreg::FocusStartRequest),
    Reserve(wire::selfreg::FocusReserveRequest),
    Immediate(wire::selfreg::FocusImmediateRequest),
    Complete(wire::selfreg::FocusCompleteRequest),
    Abandon(wire::selfreg::FocusAbandonRequest),
    Report(wire::selfreg::FocusReportRequest),
    JudgeFail(wire::selfreg::FocusJudgeFailRequest),
    JudgeAllow(wire::selfreg::FocusJudgeAllowRequest),
}
impl WriteRequest {
    pub(crate) fn identity(
        &self,
    ) -> (
        &wire::selfreg::SelfregRequestUuid,
        wire::selfreg::SelfregVersion,
    ) {
        match self {
            Self::Save(r) => (&r.request_uuid, r.expected_version),
            Self::Create(r) => (&r.request_uuid, r.expected_version),
            Self::Update(r) => (&r.request_uuid, r.expected_version),
            Self::Archive(r) => (&r.request_uuid, r.expected_version),
            Self::Start(r) => (&r.request_uuid, r.expected_version),
            Self::Reserve(r) => (&r.request_uuid, r.expected_version),
            Self::Immediate(r) => (&r.request_uuid, r.expected_version),
            Self::Complete(r) => (&r.request_uuid, r.expected_version),
            Self::Abandon(r) => (&r.request_uuid, r.expected_version),
            Self::Report(r) => (&r.request_uuid, r.expected_version),
            Self::JudgeFail(r) => (&r.request_uuid, r.expected_version),
            Self::JudgeAllow(r) => (&r.request_uuid, r.expected_version),
        }
    }
}
#[derive(Debug)]
pub struct WriteCall {
    pub request: WriteRequest,
    pub reply: tokio::sync::oneshot::Sender<Result<Response, quartz_protocol::ProtocolError>>,
}
#[derive(Debug)]
pub struct PreviewCall {
    pub request: wire::selfreg::FocusPreviewAllowRequest,
    pub reply: tokio::sync::oneshot::Sender<
        Result<wire::selfreg::FocusPreviewAllowResponse, quartz_protocol::ProtocolError>,
    >,
}
impl SelfregPort {
    pub(crate) fn focus(
        &self,
        request: WriteRequest,
    ) -> Result<Reply<Response>, quartz_protocol::ProtocolError> {
        let (reply, received) = tokio::sync::oneshot::channel();
        self.submit_call(SelfregAction::Focus(Box::new(WriteCall { request, reply })))
            .map_err(|_| error(quartz_protocol::ErrorKind::Busy))?;
        Ok(received)
    }
    pub(crate) fn preview_focus(
        &self,
        request: wire::selfreg::FocusPreviewAllowRequest,
    ) -> Result<Reply<wire::selfreg::FocusPreviewAllowResponse>, quartz_protocol::ProtocolError>
    {
        let (reply, received) = tokio::sync::oneshot::channel();
        self.submit_call(SelfregAction::FocusPreview(Box::new(PreviewCall {
            request,
            reply,
        })))
        .map_err(|_| error(quartz_protocol::ErrorKind::Busy))?;
        Ok(received)
    }
}
pub fn protocol_error(error: crate::core::app::selfreg::Error) -> quartz_protocol::ProtocolError {
    use crate::core::app::selfreg::Error as E;
    quartz_protocol::ProtocolError::new(match error {
        E::External { source } => return source.protocol_error(),
        E::RequestDeleted => quartz_protocol::ErrorKind::RequestDeleted,
        E::HistoryIncomplete => quartz_protocol::ErrorKind::BadRequest,
        E::Disabled => quartz_protocol::ErrorKind::SelfregDisabled,
        E::Busy => quartz_protocol::ErrorKind::Busy,
        E::RequestConflict => quartz_protocol::ErrorKind::RequestConflict,
        E::VersionConflict { expected, actual } => quartz_protocol::ErrorKind::VersionConflict {
            expected_version: wire::selfreg::SelfregVersion(expected as u64),
            current_version: wire::selfreg::SelfregVersion(actual as u64),
        },
        E::Focus { kind } => kind,
        E::Ctdp { .. }
        | E::Rsip { .. }
        | E::PrepareRule { .. }
        | E::RequestIdentity
        | E::MachineCondition => quartz_protocol::ErrorKind::BadRequest,
        _ => quartz_protocol::ErrorKind::Internal,
    })
}

/// Response selected by the focus write operation.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum Response {
    Receipt(wire::selfreg::SelfregReceipt),
    Report(wire::selfreg::FocusReportResponse),
}
