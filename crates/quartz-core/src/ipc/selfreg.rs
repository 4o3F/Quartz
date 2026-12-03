pub mod focus;
pub mod policy;
pub mod signal;

#[cfg(any(test, feature = "test-support"))]
pub use crate::core::app::selfreg::calls::view;
pub use crate::core::app::selfreg::calls::{ReadRequest, Reply, internal};
use crate::core::app::selfreg::calls::{bad, error};

/// Completes a self-regulation call using its protocol response schema.
pub(super) async fn receive<R: quartz_protocol::client_request::CoreRequest>(
    id: quartz_protocol::RequestId,
    reply: Reply<R::Response>,
) -> quartz_protocol::Response {
    match reply.await.unwrap_or_else(|_| {
        Err(quartz_protocol::ProtocolError::new(
            quartz_protocol::ErrorKind::Internal,
        ))
    }) {
        Ok(body) => super::session::Action::respond::<R>(id, body),
        Err(error) => super::session::Action::error_response(Some(id), error),
    }
}
