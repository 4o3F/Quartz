use super::Error;
use quartz_domain::selfreg::signal::{ObjectId, RequestId};
use quartz_protocol::ErrorKind;
use quartz_schema::selfreg::{ProtocolObjectId, SelfregRequestUuid};

pub(super) fn reject() -> Error {
    Error::Focus {
        kind: ErrorKind::BadRequest,
    }
}
pub(super) fn stale() -> Error {
    Error::Focus {
        kind: ErrorKind::SelfregPreviewStale,
    }
}
pub(super) fn object(value: &ProtocolObjectId) -> ObjectId {
    value.0.clone().into()
}
pub(super) fn uuid(value: &SelfregRequestUuid) -> RequestId {
    value.0.clone().into()
}
