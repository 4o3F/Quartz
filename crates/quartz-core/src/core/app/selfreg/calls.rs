use quartz_domain::selfreg::common;
pub(crate) mod evidence;
pub mod focus;
pub mod policy;
pub mod signal;
pub mod view;

use crate::{
    core::app::{SelfregPort, selfreg::Snapshot},
    store::{
        Store,
        selfreg::{self as storage, read::SelfregRead},
    },
};
use quartz_domain::selfreg::signal::ObjectId;
use quartz_protocol as wire;
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::oneshot;

pub use crate::query::selfreg_reads::{ReadRequest, ReadResponse};
pub type Reply<T> = oneshot::Receiver<Result<T, wire::ProtocolError>>;
pub fn error(kind: wire::ErrorKind) -> wire::ProtocolError {
    wire::ProtocolError::new(kind)
}
pub fn internal(_: impl std::fmt::Debug) -> wire::ProtocolError {
    error(wire::ErrorKind::Internal)
}
pub fn bad(_: impl std::fmt::Debug) -> wire::ProtocolError {
    error(wire::ErrorKind::BadRequest)
}
pub fn json(value: impl serde::Serialize) -> Result<Value, wire::ProtocolError> {
    serde_json::to_value(value).map_err(internal)
}
pub(crate) fn read_snapshot(
    store: &mut SelfregRead<'_>,
    snapshot: Option<&Snapshot>,
    context: &common::Context,
    instance_id: wire::InstanceId,
) -> Result<wire::selfreg::SelfregSnapshot, wire::ProtocolError> {
    let mut summary = view::summary(snapshot, context, instance_id)?;
    if snapshot.is_none() {
        summary.version = wire::selfreg::SelfregVersion(
            store
                .last_event_id()
                .map_err(internal)?
                .try_into()
                .map_err(internal)?,
        );
    }
    Ok(summary)
}
pub fn execute(
    request: ReadRequest,
    store: &mut Store,
    snapshot: Option<Arc<Snapshot>>,
    context: &common::Context,
) -> Result<ReadResponse, wire::ProtocolError> {
    store.read_selfreg(|read| execute_read(request, read, snapshot, context))
}
fn execute_read(
    request: ReadRequest,
    store: &mut SelfregRead<'_>,
    snapshot: Option<Arc<Snapshot>>,
    context: &common::Context,
) -> Result<ReadResponse, wire::ProtocolError> {
    if let ReadRequest::Snapshot(instance_id) = request {
        return read_snapshot(store, snapshot.as_deref(), context, instance_id)
            .map(|snapshot| ReadResponse::Snapshot(Arc::new(snapshot)));
    }
    let snapshot = snapshot.ok_or_else(|| error(wire::ErrorKind::SelfregDisabled))?;
    let version = view::version(&snapshot)?;
    match request {
        ReadRequest::Chains(request) => Ok(ReadResponse::Chains(view::chains(
            store, &snapshot, request,
        )?)),
        ReadRequest::Get(request) => {
            let id = ObjectId::from(request.object.0);
            if !snapshot.ctdp.chains().contains_key(&id)
                && !snapshot.ctdp.reservations().contains_key(&id)
            {
                return Err(error(wire::ErrorKind::BadRequest));
            }
            let inputs = view::focus_inputs(store, &snapshot, &[&id])?;
            Ok(ReadResponse::Get(Box::new(
                wire::selfreg::FocusGetResponse {
                    state: view::focus(&inputs, &snapshot, &id)?,
                    version,
                },
            )))
        }
        ReadRequest::FocusHistory(request) => view::history(
            store,
            &snapshot,
            (request.object, request.after, request.limit),
            storage::HistoryProtocol::Focus,
        )
        .map(ReadResponse::History),
        ReadRequest::PolicyHistory(request) => view::history(
            store,
            &snapshot,
            (request.object, request.after, request.limit),
            storage::HistoryProtocol::Policy,
        )
        .map(ReadResponse::History),
        ReadRequest::Sources(request) => crate::selfreg_external::list_sources(store, &request)
            .map_err(|e| e.protocol_error())
            .map(ReadResponse::Sources),
        ReadRequest::Library(request) => {
            let mut policies = snapshot
                .rsip
                .library()
                .into_iter()
                .map(|policy| view::policy(&snapshot.rsip, policy))
                .collect::<Result<Vec<_>, _>>()?;
            policies.retain(|p| {
                view::include(request.archived, p.archived)
                    && request
                        .after
                        .as_ref()
                        .is_none_or(|after| p.definition.id > *after)
            });
            let next = if policies.len() > view::limit(request.limit) {
                policies.truncate(view::limit(request.limit));
                policies.last().map(|p| p.definition.id.clone())
            } else {
                None
            };
            Ok(ReadResponse::Library(
                wire::selfreg::PolicyLibraryResponse {
                    policies,
                    next,
                    version,
                },
            ))
        }
        ReadRequest::Tree(_) => Ok(ReadResponse::Tree(wire::selfreg::PolicyTreeResponse {
            nodes: snapshot
                .rsip
                .tree()
                .into_iter()
                .map(|row| {
                    Ok(wire::selfreg::PolicyTreeRow {
                        policy: view::policy(&snapshot.rsip, row.policy)?,
                        depth: row.depth.try_into().map_err(internal)?,
                    })
                })
                .collect::<Result<_, wire::ProtocolError>>()?,
            lit_today: snapshot
                .rsip
                .lit_today(&common::Context {
                    at: context.at,
                    logical_day: view::rsip_day(&context.logical_day),
                })
                .map_err(bad)?,
            logical_day: view::day(&context.logical_day)?,
            version,
        })),
        ReadRequest::Review(request) => {
            let day = view::parse_day(request.logical_day)?;
            let mut policies: Vec<wire::selfreg::PolicyReviewEntry> = snapshot
                .rsip
                .settlements_on(&day)
                .map_err(bad)?
                .into_iter()
                .map(|entry| {
                    Ok(wire::selfreg::PolicyReviewEntry {
                        strength_reset: snapshot
                            .rsip
                            .strength_reset_on(&entry.policy.definition.id, &day.date),
                        policy: view::policy(&snapshot.rsip, entry.policy)?,
                        result: if !snapshot.operable(&entry.policy.definition.id) {
                            wire::selfreg::PolicyCheckResult::Unknown
                        } else {
                            view::result(entry.result)
                        },
                        suggestions: snapshot
                            .rsip
                            .suggestions(&entry.policy.definition.id, &day)
                            .map_err(bad)?
                            .into_iter()
                            .map(|suggestion| view::suggestion(entry.policy, suggestion))
                            .collect::<Result<_, wire::ProtocolError>>()?,
                    })
                })
                .collect::<Result<_, wire::ProtocolError>>()?;
            for policy in snapshot
                .rsip
                .policies()
                .values()
                .filter(|p| snapshot.incomplete.contains(&p.definition.id))
            {
                if !policies.iter().any(|entry| {
                    entry.policy.definition.id.to_string() == policy.definition.id.as_str()
                }) {
                    policies.push(wire::selfreg::PolicyReviewEntry {
                        strength_reset: false,
                        policy: view::policy(&snapshot.rsip, policy)?,
                        result: wire::selfreg::PolicyCheckResult::Unknown,
                        suggestions: Vec::new(),
                    });
                }
            }
            Ok(ReadResponse::Review(wire::selfreg::PolicyReviewResponse {
                logical_day: view::policy_day(&day)?,
                policies,
                version,
                history_complete: snapshot
                    .rsip
                    .policies()
                    .keys()
                    .all(|id| !snapshot.incomplete.contains(id)),
            }))
        }
        ReadRequest::Evidence(_) => Err(error(wire::ErrorKind::Internal)),
        ReadRequest::Preview(_) => Err(error(wire::ErrorKind::BadRequest)),
        ReadRequest::Snapshot(_) => Err(error(wire::ErrorKind::Internal)),
    }
}
impl SelfregPort {
    pub fn read(&self, request: ReadRequest) -> Result<Reply<ReadResponse>, wire::ProtocolError> {
        if self.life.is_stopped() {
            return Err(error(wire::ErrorKind::Busy));
        }
        self.queries
            .submit_selfreg(request)
            .map_err(|_| error(wire::ErrorKind::Busy))
    }
}

pub fn receipt(
    receipt: &super::Receipt,
) -> Result<wire::selfreg::SelfregReceipt, wire::ProtocolError> {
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
            .collect::<Result<_, wire::ProtocolError>>()?,
        state_version: wire::selfreg::SelfregVersion(
            receipt.state_version.try_into().map_err(internal)?,
        ),
    })
}
