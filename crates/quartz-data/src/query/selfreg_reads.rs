//! Self-regulation read requests admitted through the query channel.
use quartz_protocol as wire;
#[derive(Debug)]
pub enum ReadRequest {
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

impl ReadRequest {
    pub fn decode(op: wire::Op, body: serde_json::Value) -> Result<Self, wire::ProtocolError> {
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
            _ => return Err(wire::ProtocolError::new(wire::ErrorKind::UnknownOp)),
        }
        .map_err(|_| wire::ProtocolError::new(wire::ErrorKind::BadRequest))
    }
}
