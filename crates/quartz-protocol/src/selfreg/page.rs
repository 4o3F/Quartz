//! The self-regulation page assembled from one committed state.

use super::{
    FocusChainsResponse, PolicyLibraryResponse, PolicyReviewResponse, PolicyTreeResponse,
    SelfregEventId, SelfregHistoryResponse, SelfregLogicalDay, SelfregVersion,
};
use crate::{Op, client_request::CoreRequest};
use serde::{Deserialize, Serialize};

/// Reads active chains, policy tree/library, daily review, and the first history pages.
///
/// Each history uses the default page limit after its request cursor and may be shortened to fit the response frame. Continue with `focus.history` and `policy.history` using `next`.
///
/// Returns `PageTooLarge` when the non-history contents exceed the IPC frame limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfregPageRequest {
    pub logical_day: SelfregLogicalDay,
    pub after: Option<SelfregEventId>,
    pub policy_after: Option<SelfregEventId>,
}
impl CoreRequest for SelfregPageRequest {
    type Response = SelfregPageResponse;
    const OP: Op = Op::SelfregPage;
}

/// Page contents and first history pages sharing one committed version.
///
/// Chains and library are complete. History responses retain their continuation cursors; an empty history page may point back to its request cursor when the frame has no room for events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfregPageResponse {
    pub chains: FocusChainsResponse,
    pub history: SelfregHistoryResponse,
    pub tree: PolicyTreeResponse,
    pub library: PolicyLibraryResponse,
    pub review: PolicyReviewResponse,
    pub policy_history: SelfregHistoryResponse,
    pub version: SelfregVersion,
}
