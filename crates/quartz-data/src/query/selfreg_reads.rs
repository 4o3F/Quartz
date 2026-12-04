//! Self-regulation read requests admitted through the query channel.
use quartz_protocol as wire;
#[derive(Debug)]
pub enum ReadRequest {
    Page(wire::selfreg::SelfregPageRequest),
    Chains(wire::selfreg::FocusChainsRequest),
    Get(wire::selfreg::FocusGetRequest),
    Evidence(wire::selfreg::FocusEvidenceRequest),
    FocusHistory(wire::selfreg::FocusHistoryRequest),
    Library(wire::selfreg::PolicyLibraryRequest),
    Tree(wire::selfreg::PolicyTreeRequest),
    PolicyHistory(wire::selfreg::PolicyHistoryRequest),
    Review(wire::selfreg::PolicyReviewRequest),
    Preview(wire::selfreg::PolicyPreviewExtinguishRequest),
    Sources(wire::selfreg::SignalSourcesListRequest),
    Snapshot(wire::InstanceId),
}

/// Typed results returned by self-regulation reads.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum ReadResponse {
    Page(Box<wire::selfreg::SelfregPageResponse>),
    Chains(wire::selfreg::FocusChainsResponse),
    Get(Box<wire::selfreg::FocusGetResponse>),
    History(wire::selfreg::SelfregHistoryResponse),
    Library(wire::selfreg::PolicyLibraryResponse),
    Tree(wire::selfreg::PolicyTreeResponse),
    Review(wire::selfreg::PolicyReviewResponse),
    Preview(wire::selfreg::PolicyPreviewExtinguishResponse),
    Sources(wire::selfreg::SignalSourcesListResponse),
    Evidence(Box<wire::selfreg::FocusEvidenceResponse>),
    Snapshot(
        #[serde(serialize_with = "serialize_snapshot")]
        std::sync::Arc<wire::selfreg::SelfregSnapshot>,
    ),
}

fn serialize_snapshot<S: serde::Serializer>(
    snapshot: &wire::selfreg::SelfregSnapshot,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(snapshot, serializer)
}
