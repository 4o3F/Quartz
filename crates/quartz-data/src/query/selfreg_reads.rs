//! Self-regulation read requests admitted through the query channel.
use quartz_protocol as wire;
#[derive(Debug)]
pub enum ReadRequest {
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

impl ReadRequest {
    pub fn decode(op: wire::Op, body: serde_json::Value) -> Result<Self, wire::ProtocolError> {
        use wire::Op;
        match op {
            Op::FocusChains => serde_json::from_value(body).map(Self::Chains),
            Op::FocusEvidence => serde_json::from_value(body).map(Self::Evidence),
            Op::FocusGet => serde_json::from_value(body).map(Self::Get),
            Op::FocusHistory => serde_json::from_value(body).map(Self::FocusHistory),
            Op::PolicyLibrary => serde_json::from_value(body).map(Self::Library),
            Op::PolicyTree => serde_json::from_value(body).map(Self::Tree),
            Op::PolicyHistory => serde_json::from_value(body).map(Self::PolicyHistory),
            Op::PolicyReview => serde_json::from_value(body).map(Self::Review),
            Op::PolicyPreviewExtinguish => serde_json::from_value(body).map(Self::Preview),
            Op::SignalSourcesList => serde_json::from_value(body).map(Self::Sources),
            _ => return Err(wire::ProtocolError::new(wire::ErrorKind::UnknownOp)),
        }
        .map_err(|_| wire::ProtocolError::new(wire::ErrorKind::BadRequest))
    }
}

/// Typed results returned by self-regulation reads.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum ReadResponse {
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
