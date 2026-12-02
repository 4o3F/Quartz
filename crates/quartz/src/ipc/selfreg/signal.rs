use super::{Reply, bad, error, internal, json};
use crate::{
    core::app::{SelfregAction, SelfregPort},
    selfreg_external::{self as external, crypto::SecretProvider},
    store::selfreg as storage,
};
use quartz_protocol as wire;

#[derive(Debug, Clone)]
pub(crate) enum Sources {
    Create(wire::selfreg::SignalSourcesCreateRequest),
    Update(wire::selfreg::SignalSourcesUpdateRequest),
    Rotate(wire::selfreg::SignalSourcesRotateRequest),
    Delete(wire::selfreg::SignalSourcesDeleteRequest),
}
#[derive(Debug, Clone)]
pub(crate) enum Request {
    Signal {
        op: wire::Op,
        envelope: wire::selfreg::SignedSignal,
    },
    Sources(Sources),
}
impl Request {
    pub(crate) fn decode(
        op: wire::Op,
        body: serde_json::Value,
    ) -> Result<Self, wire::ProtocolError> {
        Ok(match op {
            wire::Op::SignalSourcesCreate => {
                Self::Sources(Sources::Create(serde_json::from_value(body).map_err(bad)?))
            }
            wire::Op::SignalSourcesUpdate => {
                Self::Sources(Sources::Update(serde_json::from_value(body).map_err(bad)?))
            }
            wire::Op::SignalSourcesRotate => {
                Self::Sources(Sources::Rotate(serde_json::from_value(body).map_err(bad)?))
            }
            wire::Op::SignalSourcesDelete => {
                Self::Sources(Sources::Delete(serde_json::from_value(body).map_err(bad)?))
            }
            wire::Op::SignalStart
            | wire::Op::SignalReserve
            | wire::Op::SignalImmediate
            | wire::Op::SignalReport
            | wire::Op::SignalPolicyEvidence
            | wire::Op::SignalHeartbeat => Self::Signal {
                op,
                envelope: serde_json::from_value(body)
                    .map_err(|_| error(wire::ErrorKind::SignalRejected))?,
            },
            _ => return Err(error(wire::ErrorKind::UnknownOp)),
        })
    }
}
#[derive(Debug)]
pub(crate) struct Call {
    pub request: Request,
    pub reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, wire::ProtocolError>>,
}
impl SelfregPort {
    pub(crate) fn signal(&self, request: Request) -> Result<Reply, wire::ProtocolError> {
        let (reply, received) = tokio::sync::oneshot::channel();
        self.submit(SelfregAction::External(Box::new(Call { request, reply })))
            .map_err(|_| error(wire::ErrorKind::Busy))?;
        Ok(received)
    }
}
impl Sources {
    pub(crate) fn execute<C: SecretProvider>(
        &self,
        conn: &mut diesel::SqliteConnection,
        registry: &mut external::Registry<C>,
        now: i64,
    ) -> Result<serde_json::Value, wire::ProtocolError> {
        let source = |conn: &mut diesel::SqliteConnection, id: &wire::selfreg::ExternalSourceId| {
            storage::load_external_source(conn, &id.to_string())
                .map_err(internal)?
                .filter(|s| s.deleted.is_none())
                .ok_or_else(|| error(wire::ErrorKind::RequestDeleted))
                .and_then(|s| external::public(s).map_err(|e| e.protocol_error()))
        };
        match self {
            Self::Create(r) => {
                let outcome = registry
                    .create(conn, r, now)
                    .map_err(|e| e.protocol_error())?;
                json(wire::selfreg::SignalSourcesSecretResponse {
                    source: source(conn, &outcome.receipt.source_id)?,
                    receipt: outcome.receipt.receipt,
                    secret: outcome.secret,
                })
            }
            Self::Rotate(r) => {
                let outcome = registry
                    .rotate(conn, r, now)
                    .map_err(|e| e.protocol_error())?;
                json(wire::selfreg::SignalSourcesSecretResponse {
                    source: source(conn, &outcome.receipt.source_id)?,
                    receipt: outcome.receipt.receipt,
                    secret: outcome.secret,
                })
            }
            Self::Update(r) => {
                let outcome = registry
                    .update(conn, r, now)
                    .map_err(|e| e.protocol_error())?;
                json(wire::selfreg::SignalSourcesUpdateResponse {
                    source: source(conn, &outcome.source_id)?,
                    receipt: outcome.receipt,
                })
            }
            Self::Delete(r) => registry
                .delete(conn, r, now)
                .map_err(|e| e.protocol_error())
                .and_then(|r| json(r.receipt)),
        }
    }
}
pub(crate) fn response(
    request: &Request,
    receipt: &crate::core::app::selfreg::Receipt,
) -> Result<serde_json::Value, wire::ProtocolError> {
    if let Request::Signal {
        op: wire::Op::SignalReport,
        envelope,
    } = request
    {
        let wire::selfreg::ExternalSignal::Report { object, target, .. } =
            serde_json::from_str(&envelope.body).map_err(internal)?
        else {
            return Err(error(wire::ErrorKind::Internal));
        };
        let (wire::selfreg::FocusActivityRef::Task { generation, .. }
        | wire::selfreg::FocusActivityRef::Reservation { generation, .. }) = target;
        return json(wire::selfreg::FocusReportResponse {
            suspect: wire::selfreg::FocusSuspectRefView {
                object,
                generation,
                event_id: wire::selfreg::SelfregEventId(
                    (*receipt
                        .event_ids
                        .first()
                        .ok_or_else(|| error(wire::ErrorKind::Internal))?)
                    .try_into()
                    .map_err(internal)?,
                ),
            },
            receipt: serde_json::from_value(json(receipt)?).map_err(internal)?,
        });
    }
    json(receipt)
}
