use super::super::calls::{self, Reply, error, internal};
use crate::{
    core::app::{SelfregAction, SelfregPort},
    selfreg_external::{self as external, crypto::SecretProvider},
};
use quartz_data::store::selfreg as storage;
use quartz_schema as wire;

#[derive(Debug, Clone)]
pub enum Sources {
    Create(wire::selfreg::SignalSourcesCreateRequest),
    Update(wire::selfreg::SignalSourcesUpdateRequest),
    Rotate(wire::selfreg::SignalSourcesRotateRequest),
    Delete(wire::selfreg::SignalSourcesDeleteRequest),
}
#[derive(Debug, Clone)]
pub enum Request {
    Signal {
        op: quartz_protocol::Op,
        envelope: wire::selfreg::SignedSignal,
    },
    Sources(Sources),
}
#[derive(Debug)]
pub struct Call {
    pub request: Request,
    pub reply: tokio::sync::oneshot::Sender<Result<Response, quartz_protocol::ProtocolError>>,
}
impl SelfregPort {
    pub(crate) fn signal(
        &self,
        request: Request,
    ) -> Result<Reply<Response>, quartz_protocol::ProtocolError> {
        let (reply, received) = tokio::sync::oneshot::channel();
        self.submit_call(SelfregAction::External(Box::new(Call { request, reply })))
            .map_err(|_| error(quartz_protocol::ErrorKind::Busy))?;
        Ok(received)
    }
}
impl Sources {
    pub(crate) fn execute<C: SecretProvider>(
        &self,
        conn: &mut storage::SelfregDb<'_>,
        registry: &mut external::Registry<C>,
        now: i64,
    ) -> Result<Response, quartz_protocol::ProtocolError> {
        let source = |conn: &mut storage::SelfregDb<'_>, id: &wire::selfreg::ExternalSourceId| {
            conn.load_external_source(&id.to_string())
                .map_err(internal)?
                .filter(|s| s.deleted.is_none())
                .ok_or_else(|| error(quartz_protocol::ErrorKind::RequestDeleted))
                .and_then(|s| external::public(s).map_err(|e| e.protocol_error()))
        };
        match self {
            Self::Create(r) => {
                let outcome = registry
                    .create(conn, r, now)
                    .map_err(|e| e.protocol_error())?;
                Ok(Response::Secret(
                    wire::selfreg::SignalSourcesSecretResponse {
                        source: source(conn, &outcome.receipt.source_id)?,
                        receipt: outcome.receipt.receipt,
                        secret: outcome.secret,
                    },
                ))
            }
            Self::Rotate(r) => {
                let outcome = registry
                    .rotate(conn, r, now)
                    .map_err(|e| e.protocol_error())?;
                Ok(Response::Secret(
                    wire::selfreg::SignalSourcesSecretResponse {
                        source: source(conn, &outcome.receipt.source_id)?,
                        receipt: outcome.receipt.receipt,
                        secret: outcome.secret,
                    },
                ))
            }
            Self::Update(r) => {
                let outcome = registry
                    .update(conn, r, now)
                    .map_err(|e| e.protocol_error())?;
                Ok(Response::Update(
                    wire::selfreg::SignalSourcesUpdateResponse {
                        source: source(conn, &outcome.source_id)?,
                        receipt: outcome.receipt,
                    },
                ))
            }
            Self::Delete(r) => registry
                .delete(conn, r, now)
                .map_err(|e| e.protocol_error())
                .map(|r| Response::Receipt(r.receipt)),
        }
    }
}
pub fn response(
    request: &Request,
    receipt: &crate::core::app::selfreg::Receipt,
) -> Result<Response, quartz_protocol::ProtocolError> {
    if let Request::Signal {
        op: quartz_protocol::Op::SignalReport,
        envelope,
    } = request
    {
        let wire::selfreg::ExternalSignal::Report { object, target, .. } =
            serde_json::from_str(&envelope.body).map_err(internal)?
        else {
            return Err(error(quartz_protocol::ErrorKind::Internal));
        };
        let (wire::selfreg::FocusActivityRef::Task { generation, .. }
        | wire::selfreg::FocusActivityRef::Reservation { generation, .. }) = target;
        return Ok(Response::Report(wire::selfreg::FocusReportResponse {
            suspect: wire::selfreg::FocusSuspectRefView {
                object,
                generation,
                event_id: wire::selfreg::SelfregEventId(
                    (*receipt
                        .event_ids
                        .first()
                        .ok_or_else(|| error(quartz_protocol::ErrorKind::Internal))?)
                    .try_into()
                    .map_err(internal)?,
                ),
            },
            receipt: calls::receipt(receipt)?,
        }));
    }
    calls::receipt(receipt).map(Response::Receipt)
}

/// Response selected by the external signal or source operation.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum Response {
    Receipt(wire::selfreg::SelfregReceipt),
    Report(wire::selfreg::FocusReportResponse),
    Secret(wire::selfreg::SignalSourcesSecretResponse),
    Update(wire::selfreg::SignalSourcesUpdateResponse),
}
