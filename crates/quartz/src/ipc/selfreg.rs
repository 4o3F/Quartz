pub(crate) mod focus;
pub(crate) mod policy;
pub(crate) mod signal;
#[cfg(test)]
mod tests;
mod view;

use crate::{
    core::app::{SelfregAction, SelfregPort, selfreg::Snapshot},
    store::{Store, selfreg as storage},
};
use quartz_domain::selfreg::ctdp;
use quartz_protocol as wire;
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::oneshot;

#[derive(Debug)]
pub(crate) enum ReadRequest {
    Chains(wire::selfreg::FocusChainsRequest),
    Get(wire::selfreg::FocusGetRequest),
    FocusHistory(wire::selfreg::FocusHistoryRequest),
    Library(wire::selfreg::PolicyLibraryRequest),
    Tree(wire::selfreg::PolicyTreeRequest),
    PolicyHistory(wire::selfreg::PolicyHistoryRequest),
    Review(wire::selfreg::PolicyReviewRequest),
    Preview(wire::selfreg::PolicyPreviewExtinguishRequest),
    Sources(wire::selfreg::SignalSourcesListRequest),
    Snapshot(wire::InstanceId),
}
pub(crate) type Reply = oneshot::Receiver<Result<Value, wire::ProtocolError>>;
#[derive(Debug)]
pub(crate) struct ReadCall {
    pub request: ReadRequest,
    pub reply: oneshot::Sender<Result<Value, wire::ProtocolError>>,
}
pub(crate) fn error(kind: wire::ErrorKind) -> wire::ProtocolError {
    wire::ProtocolError::new(kind)
}
pub(crate) fn internal(_: impl std::fmt::Debug) -> wire::ProtocolError {
    error(wire::ErrorKind::Internal)
}
pub(crate) fn bad(_: impl std::fmt::Debug) -> wire::ProtocolError {
    error(wire::ErrorKind::BadRequest)
}
pub(crate) fn json(value: impl serde::Serialize) -> Result<Value, wire::ProtocolError> {
    serde_json::to_value(value).map_err(internal)
}
pub(crate) fn read_snapshot(
    store: &mut Store,
    snapshot: Option<&Snapshot>,
    context: &ctdp::Context,
    instance_id: wire::InstanceId,
) -> Result<wire::selfreg::SelfregSnapshot, wire::ProtocolError> {
    let mut summary = view::summary(snapshot, context, instance_id)?;
    if snapshot.is_none() {
        summary.version = wire::selfreg::SelfregVersion(
            store
                .with_selfreg_writer(storage::last_event_id)
                .map_err(internal)?
                .try_into()
                .map_err(internal)?,
        );
    }
    Ok(summary)
}
impl ReadRequest {
    pub(crate) fn decode(op: wire::Op, body: Value) -> Result<Self, wire::ProtocolError> {
        use wire::Op;
        match op {
            Op::FocusChains => serde_json::from_value(body).map(Self::Chains),
            Op::FocusGet => serde_json::from_value(body).map(Self::Get),
            Op::FocusHistory => serde_json::from_value(body).map(Self::FocusHistory),
            Op::PolicyLibrary => serde_json::from_value(body).map(Self::Library),
            Op::PolicyTree => serde_json::from_value(body).map(Self::Tree),
            Op::PolicyHistory => serde_json::from_value(body).map(Self::PolicyHistory),
            Op::PolicyReview => serde_json::from_value(body).map(Self::Review),
            Op::PolicyPreviewExtinguish => serde_json::from_value(body).map(Self::Preview),
            Op::SignalSourcesList => serde_json::from_value(body).map(Self::Sources),
            _ => return Err(error(wire::ErrorKind::UnknownOp)),
        }
        .map_err(bad)
    }
    pub(crate) fn execute(
        self,
        store: &mut Store,
        snapshot: Option<Arc<Snapshot>>,
        context: &ctdp::Context,
    ) -> Result<Value, wire::ProtocolError> {
        if let Self::Snapshot(instance_id) = self {
            return read_snapshot(store, snapshot.as_deref(), context, instance_id).and_then(json);
        }
        let snapshot = snapshot.ok_or_else(|| error(wire::ErrorKind::SelfregDisabled))?;
        let version = view::version(&snapshot)?;
        match self {
            Self::Chains(request) => json(view::chains(store, &snapshot, request)?),
            Self::Get(request) => json(wire::selfreg::FocusGetResponse {
                state: view::focus(
                    store,
                    &snapshot,
                    &request.object.to_string().parse().map_err(bad)?,
                )?,
                version,
            }),
            Self::FocusHistory(request) => view::history(
                store,
                &snapshot,
                (request.object, request.after, request.limit),
                storage::HistoryProtocol::Focus,
            ),
            Self::PolicyHistory(request) => view::history(
                store,
                &snapshot,
                (request.object, request.after, request.limit),
                storage::HistoryProtocol::Policy,
            ),
            Self::Sources(request) => store
                .with_selfreg_writer(|conn| crate::selfreg_external::list_sources(conn, &request))
                .map_err(|e| e.protocol_error())
                .and_then(json),
            Self::Library(request) => {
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
                json(wire::selfreg::PolicyLibraryResponse {
                    policies,
                    next,
                    version,
                })
            }
            Self::Tree(_) => json(wire::selfreg::PolicyTreeResponse {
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
                    .lit_today(&quartz_domain::selfreg::rsip::Context {
                        at: context.at,
                        logical_day: view::rsip_day(&context.logical_day),
                    })
                    .map_err(bad)?,
                logical_day: view::day(&context.logical_day)?,
                version,
            }),
            Self::Review(request) => {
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
                json(wire::selfreg::PolicyReviewResponse {
                    logical_day: view::policy_day(&day)?,
                    policies,
                    version,
                    history_complete: snapshot
                        .rsip
                        .policies()
                        .keys()
                        .all(|id| !snapshot.incomplete.contains(id)),
                })
            }
            Self::Preview(_) => Err(error(wire::ErrorKind::BadRequest)),
            Self::Snapshot(_) => Err(error(wire::ErrorKind::Internal)),
        }
    }
}
impl SelfregPort {
    pub(crate) fn read(&self, request: ReadRequest) -> Result<Reply, wire::ProtocolError> {
        let (reply, received) = oneshot::channel();
        self.submit(SelfregAction::Read(Box::new(ReadCall { request, reply })))
            .map_err(|_| error(wire::ErrorKind::Busy))?;
        Ok(received)
    }
}
