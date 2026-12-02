use super::{Reply, bad, error};
use crate::core::app::{SelfregAction, SelfregPort};
use quartz_protocol as wire;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "op", content = "body")]
pub(crate) enum WriteRequest {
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
pub(crate) struct WriteCall {
    pub request: WriteRequest,
    pub reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, wire::ProtocolError>>,
}
#[derive(Debug)]
pub(crate) struct PreviewCall {
    pub request: wire::selfreg::FocusPreviewAllowRequest,
    pub reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, wire::ProtocolError>>,
}
impl SelfregPort {
    pub(crate) fn focus(&self, request: WriteRequest) -> Result<Reply, wire::ProtocolError> {
        let (reply, received) = tokio::sync::oneshot::channel();
        self.submit(SelfregAction::Focus(Box::new(WriteCall { request, reply })))
            .map_err(|_| error(wire::ErrorKind::Busy))?;
        Ok(received)
    }
    pub(crate) fn preview_focus(
        &self,
        request: wire::selfreg::FocusPreviewAllowRequest,
    ) -> Result<Reply, wire::ProtocolError> {
        let (reply, received) = tokio::sync::oneshot::channel();
        self.submit(SelfregAction::FocusPreview(Box::new(PreviewCall {
            request,
            reply,
        })))
        .map_err(|_| error(wire::ErrorKind::Busy))?;
        Ok(received)
    }
}
pub(crate) fn protocol_error(error: crate::core::app::selfreg::Error) -> wire::ProtocolError {
    use crate::core::app::selfreg::Error as E;
    wire::ProtocolError::new(match error {
        E::External { source } => return source.protocol_error(),
        E::RequestDeleted => wire::ErrorKind::RequestDeleted,
        E::HistoryIncomplete => wire::ErrorKind::BadRequest,
        E::Disabled => wire::ErrorKind::SelfregDisabled,
        E::Busy => wire::ErrorKind::Busy,
        E::RequestConflict => wire::ErrorKind::RequestConflict,
        E::VersionConflict { expected, actual } => wire::ErrorKind::VersionConflict {
            expected_version: wire::selfreg::SelfregVersion(expected as u64),
            current_version: wire::selfreg::SelfregVersion(actual as u64),
        },
        E::Focus { kind } => kind,
        E::Ctdp { .. }
        | E::Rsip { .. }
        | E::PrepareRule { .. }
        | E::RequestIdentity
        | E::MachineCondition => wire::ErrorKind::BadRequest,
        _ => wire::ErrorKind::Internal,
    })
}
