use quartz_domain::selfreg::common;
pub(crate) mod evidence;
pub mod focus;
mod page;
pub mod policy;
pub mod signal;
pub mod view;

use crate::core::app::{SelfregPort, selfreg::Snapshot};
use quartz_data::store::{
    Store,
    selfreg::{self as storage, read::SelfregRead},
};
use quartz_domain::selfreg::signal::ObjectId;
use quartz_schema as wire;
use std::sync::Arc;
use tokio::sync::oneshot;

pub use crate::persistence::selfreg_reads::{ReadRequest, ReadResponse};
/// Reads served from an immutable snapshot and one storage read transaction.
#[derive(Debug)]
pub(crate) enum ProjectionRequest {
    Page(wire::selfreg::SelfregPageRequest),
    Chains(wire::selfreg::FocusChainsRequest),
    Get(wire::selfreg::FocusGetRequest),
    FocusHistory(wire::selfreg::FocusHistoryRequest),
    Library(wire::selfreg::PolicyLibraryRequest),
    Tree(wire::selfreg::PolicyTreeRequest),
    PolicyHistory(wire::selfreg::PolicyHistoryRequest),
    Review(wire::selfreg::PolicyReviewRequest),
    Sources(wire::selfreg::SignalSourcesListRequest),
}
/// Selects the read executor once, before acquiring its inputs.
pub(crate) enum ReadRoute {
    Projection(ProjectionRequest),
    Snapshot(wire::InstanceId),
    Preview(wire::selfreg::PolicyPreviewExtinguishRequest),
    Evidence(wire::selfreg::FocusEvidenceRequest),
}
impl From<ReadRequest> for ReadRoute {
    fn from(request: ReadRequest) -> Self {
        match request {
            ReadRequest::Page(request) => Self::Projection(ProjectionRequest::Page(request)),
            ReadRequest::Chains(request) => Self::Projection(ProjectionRequest::Chains(request)),
            ReadRequest::Get(request) => Self::Projection(ProjectionRequest::Get(request)),
            ReadRequest::FocusHistory(request) => {
                Self::Projection(ProjectionRequest::FocusHistory(request))
            }
            ReadRequest::Library(request) => Self::Projection(ProjectionRequest::Library(request)),
            ReadRequest::Tree(request) => Self::Projection(ProjectionRequest::Tree(request)),
            ReadRequest::PolicyHistory(request) => {
                Self::Projection(ProjectionRequest::PolicyHistory(request))
            }
            ReadRequest::Review(request) => Self::Projection(ProjectionRequest::Review(request)),
            ReadRequest::Sources(request) => Self::Projection(ProjectionRequest::Sources(request)),
            ReadRequest::Snapshot(request) => Self::Snapshot(request),
            ReadRequest::Preview(request) => Self::Preview(request),
            ReadRequest::Evidence(request) => Self::Evidence(request),
        }
    }
}
#[cfg(test)]
impl TryFrom<ReadRequest> for ProjectionRequest {
    type Error = quartz_protocol::ProtocolError;
    fn try_from(request: ReadRequest) -> Result<Self, Self::Error> {
        match ReadRoute::from(request) {
            ReadRoute::Projection(request) => Ok(request),
            _ => Err(error(quartz_protocol::ErrorKind::BadRequest)),
        }
    }
}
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
pub(crate) fn read_snapshot(
    store: &mut SelfregRead<'_>,
    snapshot: Option<&Snapshot>,
    context: &common::Context,
    instance_id: wire::InstanceId,
) -> Result<wire::selfreg::SelfregSnapshot, quartz_protocol::ProtocolError> {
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
pub(crate) fn execute(
    request: ProjectionRequest,
    store: &mut Store,
    snapshot: Option<Arc<Snapshot>>,
    context: &common::Context,
) -> Result<ReadResponse, quartz_protocol::ProtocolError> {
    store
        .read_selfreg(|read| execute_read(request, read, snapshot, context))
        .map_err(crate::persistence::data_error::selfreg_read_error)
}
fn execute_read(
    request: ProjectionRequest,
    store: &mut SelfregRead<'_>,
    snapshot: Option<Arc<Snapshot>>,
    context: &common::Context,
) -> Result<ReadResponse, quartz_protocol::ProtocolError> {
    let snapshot = snapshot.ok_or_else(|| error(quartz_protocol::ErrorKind::SelfregDisabled))?;
    let version = view::version(&snapshot)?;
    match request {
        ProjectionRequest::Chains(request) => Ok(ReadResponse::Chains(view::chains(
            store, &snapshot, request,
        )?)),
        ProjectionRequest::Get(request) => {
            let id = ObjectId::from(request.object.0);
            if !snapshot.ctdp.chains().contains_key(&id)
                && !snapshot.ctdp.reservations().contains_key(&id)
            {
                return Err(error(quartz_protocol::ErrorKind::BadRequest));
            }
            let inputs = view::focus_inputs(store, &snapshot, &[&id])?;
            Ok(ReadResponse::Get(Box::new(
                wire::selfreg::FocusGetResponse {
                    state: view::focus(&inputs, &snapshot, &id)?,
                    version,
                },
            )))
        }
        ProjectionRequest::FocusHistory(request) => view::history(
            store,
            &snapshot,
            (request.object, request.after, request.limit),
            storage::HistoryProtocol::Focus,
        )
        .map(ReadResponse::History),
        ProjectionRequest::PolicyHistory(request) => view::history(
            store,
            &snapshot,
            (request.object, request.after, request.limit),
            storage::HistoryProtocol::Policy,
        )
        .map(ReadResponse::History),
        ProjectionRequest::Sources(request) => {
            crate::selfreg_external::list_sources(store, &request)
                .map_err(|e| e.protocol_error())
                .map(ReadResponse::Sources)
        }
        ProjectionRequest::Library(request) => {
            library(&snapshot, request).map(ReadResponse::Library)
        }
        ProjectionRequest::Tree(_) => tree(&snapshot, context).map(ReadResponse::Tree),
        ProjectionRequest::Review(request) => review(&snapshot, request).map(ReadResponse::Review),
        ProjectionRequest::Page(request) => page::read(store, &snapshot, context, request)
            .map(Box::new)
            .map(ReadResponse::Page),
    }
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

fn library(
    snapshot: &Snapshot,
    request: wire::selfreg::PolicyLibraryRequest,
) -> Result<wire::selfreg::PolicyLibraryResponse, quartz_protocol::ProtocolError> {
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
    Ok(wire::selfreg::PolicyLibraryResponse {
        policies,
        next,
        version: view::version(snapshot)?,
    })
}

fn tree(
    snapshot: &Snapshot,
    context: &common::Context,
) -> Result<wire::selfreg::PolicyTreeResponse, quartz_protocol::ProtocolError> {
    Ok(wire::selfreg::PolicyTreeResponse {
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
            .collect::<Result<_, quartz_protocol::ProtocolError>>()?,
        lit_today: snapshot.rsip.lit_today(context).map_err(bad)?,
        logical_day: view::day(&context.logical_day)?,
        version: view::version(snapshot)?,
    })
}

fn review(
    snapshot: &Snapshot,
    request: wire::selfreg::PolicyReviewRequest,
) -> Result<wire::selfreg::PolicyReviewResponse, quartz_protocol::ProtocolError> {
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
                    .collect::<Result<_, quartz_protocol::ProtocolError>>()?,
            })
        })
        .collect::<Result<_, quartz_protocol::ProtocolError>>()?;
    for policy in snapshot
        .rsip
        .policies()
        .values()
        .filter(|p| snapshot.incomplete.contains(&p.definition.id))
    {
        if !policies
            .iter()
            .any(|entry| entry.policy.definition.id.to_string() == policy.definition.id.as_str())
        {
            policies.push(wire::selfreg::PolicyReviewEntry {
                strength_reset: false,
                policy: view::policy(&snapshot.rsip, policy)?,
                result: wire::selfreg::PolicyCheckResult::Unknown,
                suggestions: Vec::new(),
            });
        }
    }
    Ok(wire::selfreg::PolicyReviewResponse {
        logical_day: view::day(&day)?,
        policies,
        version: view::version(snapshot)?,
        history_complete: snapshot
            .rsip
            .policies()
            .keys()
            .all(|id| !snapshot.incomplete.contains(id)),
    })
}
