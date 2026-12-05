use super::super::session::Action;
use crate::core::app::selfreg::adapters::signal;
use crate::core::app::selfreg::calls::{ReadResponse, Reply, focus};
use quartz_protocol::{ErrorKind, ProtocolError, RequestId, Response};
use quartz_schema::selfreg as wire;

/// Typed port receivers wrapped with the existing IPC response schemas.
pub(in crate::ipc) enum PendingCall {
    Read(Reply<ReadResponse>),
    Focus(Reply<focus::Response>),
    Policy(Reply<wire::SelfregReceipt>),
    External(Reply<signal::Response>),
    FocusPreview(Reply<wire::FocusPreviewAllowResponse>),
    PolicyEvaluate(Reply<wire::PolicyEvaluateResponse>),
    Toast(Reply<quartz_schema::status::AcceptedBody>),
}

impl PendingCall {
    pub(in crate::ipc) async fn receive(self, id: RequestId) -> Response {
        match self {
            Self::Read(reply) => match receive_result(reply).await {
                Ok(body) => match body {
                    ReadResponse::Page(body) => Action::success_response(id, *body),
                    ReadResponse::Chains(body) => Action::success_response(id, body),
                    ReadResponse::Get(body) => Action::success_response(id, *body),
                    ReadResponse::History(body) => Action::success_response(id, body),
                    ReadResponse::Library(body) => Action::success_response(id, body),
                    ReadResponse::Tree(body) => Action::success_response(id, body),
                    ReadResponse::Review(body) => Action::success_response(id, body),
                    ReadResponse::Preview(body) => Action::success_response(id, body),
                    ReadResponse::Sources(body) => Action::success_response(id, body),
                    ReadResponse::Evidence(body) => Action::success_response(id, *body),
                    ReadResponse::Snapshot(_) => {
                        Action::error_response(Some(id), ProtocolError::new(ErrorKind::Internal))
                    }
                },
                Err(error) => Action::error_response(Some(id), error),
            },
            Self::Focus(reply) => match receive_result(reply).await {
                Ok(body) => match body {
                    focus::Response::Receipt(body) => Action::success_response(id, body),
                    focus::Response::Report(body) => Action::success_response(id, body),
                },
                Err(error) => Action::error_response(Some(id), error),
            },
            Self::External(reply) => match receive_result(reply).await {
                Ok(body) => match body {
                    signal::Response::Receipt(body) => Action::success_response(id, body),
                    signal::Response::Report(body) => Action::success_response(id, body),
                    signal::Response::Secret(body) => Action::success_response(id, body),
                    signal::Response::Update(body) => Action::success_response(id, body),
                },
                Err(error) => Action::error_response(Some(id), error),
            },
            Self::Policy(reply) => receive_response(id, reply).await,
            Self::FocusPreview(reply) => receive_response(id, reply).await,
            Self::PolicyEvaluate(reply) => receive_response(id, reply).await,
            Self::Toast(reply) => receive_response(id, reply).await,
        }
    }
}

async fn receive_result<T>(reply: Reply<T>) -> Result<T, ProtocolError> {
    reply
        .await
        .unwrap_or_else(|_| Err(ProtocolError::new(ErrorKind::Internal)))
}

async fn receive_response<T: serde::Serialize>(id: RequestId, reply: Reply<T>) -> Response {
    match receive_result(reply).await {
        Ok(body) => Action::success_response(id, body),
        Err(error) => Action::error_response(Some(id), error),
    }
}
