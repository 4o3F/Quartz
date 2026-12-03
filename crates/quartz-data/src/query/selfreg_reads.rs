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

impl ReadRequest {
    pub fn decode(op: wire::Op, body: serde_json::Value) -> Result<Self, wire::ProtocolError> {
        use wire::Op;
        match op {
            Op::SelfregPage => serde_json::from_value(body).map(Self::Page),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_read_decodes_both_cursors_and_rejects_unknown_fields() {
        let body = serde_json::json!({
            "logical_day": {"date":"2026-11-28","start_utc_ms":0,"end_utc_ms":86400000},
            "after": 4, "policy_after": 9,
        });
        let ReadRequest::Page(request) =
            ReadRequest::decode(wire::Op::SelfregPage, body.clone()).expect("page request")
        else {
            panic!("page variant")
        };
        assert_eq!(request.after, Some(wire::selfreg::SelfregEventId(4)));
        assert_eq!(request.policy_after, Some(wire::selfreg::SelfregEventId(9)));
        let mut invalid = body.clone();
        invalid
            .as_object_mut()
            .expect("object")
            .insert("extra".to_owned(), serde_json::Value::Bool(true));
        assert!(ReadRequest::decode(wire::Op::SelfregPage, invalid).is_err());
        let mut invalid = body;
        invalid
            .pointer_mut("/logical_day")
            .expect("nested object")
            .as_object_mut()
            .expect("object")
            .insert("extra".to_owned(), serde_json::Value::Bool(true));
        assert!(ReadRequest::decode(wire::Op::SelfregPage, invalid).is_err());
    }
}
