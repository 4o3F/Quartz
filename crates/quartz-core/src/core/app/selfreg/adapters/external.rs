use super::super::{Command, Error, Request};
use crate::selfreg_external::VerifiedSignal;

pub(crate) fn request(verified: VerifiedSignal) -> Result<Request, Error> {
    Ok(Request {
        uuid: verified.request_uuid().0.clone().into(),
        expected_version: verified.expected_version().0.try_into().map_err(|_| {
            Error::External {
                source: crate::selfreg_external::Error::Rejected,
            }
        })?,
        command: Command::External(Box::new(verified)),
    })
}
