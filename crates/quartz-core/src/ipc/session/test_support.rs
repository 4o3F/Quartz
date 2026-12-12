use super::*;
pub(crate) fn action(op: Op, body: serde_json::Value) -> Result<Action, ProtocolError> {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("decode-test".into()));
    let status = publisher.subscribe();
    let mut session = ConnectionSession {
        state: State::Ready(ReadyRole::Ui {
            state: UiState::Visible,
        }),
        allowed: AllowedRoles::Quartz,
        mcp_privacy: None,
        mcp_allow_write: None,
    };
    match session.receive(
        Envelope::Request(quartz_protocol::Request {
            id: RequestId(1),
            op,
            body,
        }),
        &status.borrow().status,
    ) {
        Action::Reply(Response {
            outcome: ResponseOutcome::Err { error },
            ..
        }) => Err(error),
        action => Ok(action),
    }
}
pub(crate) fn write(
    op: Op,
    body: serde_json::Value,
) -> Result<crate::persistence::dispatch::WriteRequest, ProtocolError> {
    match action(op, body)? {
        Action::Write { request, .. } => Ok(request),
        _ => Err(ProtocolError::new(ErrorKind::UnknownOp)),
    }
}
pub(crate) fn read(
    op: Op,
    body: serde_json::Value,
) -> Result<quartz_data::query::read::ReadRequest, ProtocolError> {
    match action(op, body)? {
        Action::Read { request, .. } => Ok(request),
        _ => Err(ProtocolError::new(ErrorKind::UnknownOp)),
    }
}
pub(crate) fn preview(
    op: Op,
    body: serde_json::Value,
) -> Result<quartz_data::query::preview::PreviewRequest, ProtocolError> {
    match action(op, body)? {
        Action::Preview { request, .. } => Ok(request),
        _ => Err(ProtocolError::new(ErrorKind::UnknownOp)),
    }
}
pub(crate) fn selfreg(
    op: Op,
    body: serde_json::Value,
) -> Result<super::super::selfreg::IpcCall, ProtocolError> {
    match action(op, body)? {
        Action::Selfreg { call, .. } => Ok(*call),
        _ => Err(ProtocolError::new(ErrorKind::UnknownOp)),
    }
}
pub(crate) fn selfreg_read(
    op: Op,
    body: serde_json::Value,
) -> Result<crate::core::app::selfreg::calls::ReadRequest, ProtocolError> {
    match selfreg(op, body)? {
        super::super::selfreg::IpcCall::Read(request) => Ok(request),
        _ => Err(ProtocolError::new(ErrorKind::UnknownOp)),
    }
}
pub(crate) fn focus(
    op: Op,
    body: serde_json::Value,
) -> Result<crate::core::app::selfreg::calls::focus::WriteRequest, ProtocolError> {
    match selfreg(op, body)? {
        super::super::selfreg::IpcCall::Focus(request) => Ok(request),
        _ => Err(ProtocolError::new(ErrorKind::UnknownOp)),
    }
}
pub(crate) fn policy(
    op: Op,
    body: serde_json::Value,
) -> Result<crate::core::app::selfreg::calls::policy::WriteRequest, ProtocolError> {
    match selfreg(op, body)? {
        super::super::selfreg::IpcCall::Policy(request) => Ok(request),
        _ => Err(ProtocolError::new(ErrorKind::UnknownOp)),
    }
}
#[cfg(windows)]
pub(crate) fn signal(
    op: Op,
    body: serde_json::Value,
) -> Result<crate::core::app::selfreg::adapters::signal::Request, ProtocolError> {
    match selfreg(op, body)? {
        super::super::selfreg::IpcCall::External(request) => Ok(request),
        _ => Err(ProtocolError::new(ErrorKind::UnknownOp)),
    }
}
