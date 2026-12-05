pub mod focus;
pub mod policy;
pub use super::adapters::signal;
#[cfg(test)]
pub(crate) use super::view::projection as view;
pub(crate) use super::view::{ReadRoute, evidence, execute, read_snapshot};

use crate::core::app::SelfregPort;
use quartz_schema as wire;
use tokio::sync::oneshot;

pub use crate::persistence::selfreg_reads::{ReadRequest, ReadResponse};
pub type Reply<T> = oneshot::Receiver<Result<T, quartz_protocol::ProtocolError>>;
pub fn error(kind: quartz_protocol::ErrorKind) -> quartz_protocol::ProtocolError {
    quartz_protocol::ProtocolError::new(kind)
}
pub fn internal(_: impl std::fmt::Debug) -> quartz_protocol::ProtocolError {
    error(quartz_protocol::ErrorKind::Internal)
}
pub fn bad(_: impl std::fmt::Debug) -> quartz_protocol::ProtocolError {
    error(quartz_protocol::ErrorKind::BadRequest)
}
impl SelfregPort {
    pub fn read(
        &self,
        request: ReadRequest,
    ) -> Result<Reply<ReadResponse>, quartz_protocol::ProtocolError> {
        if self.life.is_stopped() {
            return Err(error(quartz_protocol::ErrorKind::Busy));
        }
        self.queries
            .submit_selfreg(request)
            .map_err(|_| error(quartz_protocol::ErrorKind::Busy))
    }
}

pub fn receipt(
    receipt: &super::Receipt,
) -> Result<wire::selfreg::SelfregReceipt, quartz_protocol::ProtocolError> {
    Ok(wire::selfreg::SelfregReceipt {
        request_uuid: wire::selfreg::SelfregRequestUuid(receipt.request_uuid.clone().into()),
        event_ids: receipt
            .event_ids
            .iter()
            .map(|id| {
                Ok(wire::selfreg::SelfregEventId(
                    (*id).try_into().map_err(internal)?,
                ))
            })
            .collect::<Result<_, quartz_protocol::ProtocolError>>()?,
        state_version: wire::selfreg::SelfregVersion(
            receipt.state_version.try_into().map_err(internal)?,
        ),
    })
}
