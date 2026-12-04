//! Decode IPC bodies before admitting typed query work.
use quartz_data::{
    query::{
        QueryRequest, preview::PreviewRequest, read::ReadRequest,
        selfreg_reads::ReadRequest as SelfregReadRequest,
    },
    rules::read::ReadRequest as RuleReadRequest,
};
use quartz_protocol as wire;

/// Decodes a snapshot query body before channel admission.
pub(crate) fn decode_query(
    op: wire::Op,
    body: serde_json::Value,
) -> Result<QueryRequest, serde_json::Error> {
    match op {
        wire::Op::QueryAnnotations => serde_json::from_value(body).map(QueryRequest::Annotations),
        wire::Op::QueryFacts => serde_json::from_value(body).map(QueryRequest::Facts),
        wire::Op::QueryRange => serde_json::from_value(body).map(QueryRequest::Range),
        wire::Op::QueryUnclassified => serde_json::from_value(body).map(QueryRequest::Unclassified),
        wire::Op::QueryDay => serde_json::from_value(body).map(QueryRequest::Day),
        wire::Op::QueryPendingAway => serde_json::from_value(body).map(QueryRequest::PendingAway),
        wire::Op::QuerySegmentDetail => {
            serde_json::from_value(body).map(QueryRequest::SegmentDetail)
        }
        wire::Op::QueryEntityDetail => serde_json::from_value(body).map(QueryRequest::EntityDetail),
        wire::Op::QueryTimeline => serde_json::from_value(body).map(QueryRequest::Timeline),
        _ => Err(<serde_json::Error as serde::de::Error>::custom(
            "operation has no implemented query decoder",
        )),
    }
}

/// Decodes settings, category, validation, and database information reads.
pub(crate) fn decode_read(
    op: wire::Op,
    body: serde_json::Value,
) -> Result<ReadRequest, serde_json::Error> {
    match op {
        wire::Op::SettingsGet => serde_json::from_value::<wire::settings::SettingsGetRequest>(body)
            .map(|_| ReadRequest::SettingsGet),
        wire::Op::CategoriesList => serde_json::from_value(body).map(ReadRequest::Categories),
        wire::Op::RulesTextValidate => {
            serde_json::from_value(body).map(ReadRequest::RuleValidation)
        }
        wire::Op::DataInfo => serde_json::from_value::<wire::data::DataInfoRequest>(body)
            .map(|_| ReadRequest::DataInfo),
        _ => unreachable!("read decoding follows operation dispatch"),
    }
}

/// Decodes rule projection requests before capturing their inputs.
pub(crate) fn decode_rule_read(
    op: wire::Op,
    body: serde_json::Value,
) -> Result<RuleReadRequest, serde_json::Error> {
    match op {
        wire::Op::RulesTextExport => serde_json::from_value(body).map(RuleReadRequest::Export),
        wire::Op::RuleSetsTree => serde_json::from_value(body).map(RuleReadRequest::Tree),
        wire::Op::RuleSetsGet => serde_json::from_value(body).map(RuleReadRequest::Get),
        _ => Err(<serde_json::Error as serde::de::Error>::custom(
            "operation has no rule read decoder",
        )),
    }
}

/// Decodes self-regulation reads with their existing protocol errors.
pub(crate) fn decode_selfreg_read(
    op: wire::Op,
    body: serde_json::Value,
) -> Result<SelfregReadRequest, wire::ProtocolError> {
    use wire::Op;
    match op {
        Op::SelfregPage => serde_json::from_value(body).map(SelfregReadRequest::Page),
        Op::FocusChains => serde_json::from_value(body).map(SelfregReadRequest::Chains),
        Op::FocusEvidence => serde_json::from_value(body).map(SelfregReadRequest::Evidence),
        Op::FocusGet => serde_json::from_value(body).map(SelfregReadRequest::Get),
        Op::FocusHistory => serde_json::from_value(body).map(SelfregReadRequest::FocusHistory),
        Op::PolicyLibrary => serde_json::from_value(body).map(SelfregReadRequest::Library),
        Op::PolicyTree => serde_json::from_value(body).map(SelfregReadRequest::Tree),
        Op::PolicyHistory => serde_json::from_value(body).map(SelfregReadRequest::PolicyHistory),
        Op::PolicyReview => serde_json::from_value(body).map(SelfregReadRequest::Review),
        Op::PolicyPreviewExtinguish => {
            serde_json::from_value(body).map(SelfregReadRequest::Preview)
        }
        Op::SignalSourcesList => serde_json::from_value(body).map(SelfregReadRequest::Sources),
        _ => return Err(wire::ProtocolError::new(wire::ErrorKind::UnknownOp)),
    }
    .map_err(|_| wire::ProtocolError::new(wire::ErrorKind::BadRequest))
}

/// Deserializes a preview body before synchronous request validation.
pub(crate) fn decode_preview(
    body: serde_json::Value,
) -> Result<PreviewRequest, wire::ProtocolError> {
    let request: wire::rules::RulesPreviewRequest = serde_json::from_value(body)
        .map_err(|_| wire::ProtocolError::new(wire::ErrorKind::BadRequest))?;
    request.try_into()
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
        let SelfregReadRequest::Page(request) =
            decode_selfreg_read(wire::Op::SelfregPage, body.clone()).expect("page request")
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
        assert!(decode_selfreg_read(wire::Op::SelfregPage, invalid).is_err());
        let mut invalid = body;
        invalid
            .pointer_mut("/logical_day")
            .expect("nested object")
            .as_object_mut()
            .expect("object")
            .insert("extra".to_owned(), serde_json::Value::Bool(true));
        assert!(decode_selfreg_read(wire::Op::SelfregPage, invalid).is_err());
    }

    #[test]
    fn query_decode_preserves_dto_validation() {
        assert!(matches!(
            decode_query(
                wire::Op::QueryDay,
                serde_json::json!({"local_date":"2025-01-02"})
            ),
            Ok(QueryRequest::Day(_))
        ));
        for body in [
            serde_json::json!({"local_date":"invalid"}),
            serde_json::json!({"local_date":"2025-01-02","extra":true}),
        ] {
            assert!(decode_query(wire::Op::QueryDay, body).is_err());
        }
        assert!(decode_query(wire::Op::UiOpen, serde_json::json!({})).is_err());
    }

    #[test]
    fn settings_decode_preserves_empty_struct_body_contract() {
        assert!(matches!(
            decode_read(wire::Op::SettingsGet, serde_json::json!({})),
            Ok(ReadRequest::SettingsGet)
        ));
        assert!(matches!(
            decode_read(wire::Op::SettingsGet, serde_json::json!({"extra":true})),
            Ok(ReadRequest::SettingsGet)
        ));
        assert!(decode_read(wire::Op::SettingsGet, serde_json::Value::Null).is_err());
    }

    #[test]
    fn selfreg_decode_keeps_unknown_op_and_bad_body_distinct() {
        assert_eq!(
            decode_selfreg_read(wire::Op::UiOpen, serde_json::json!({}))
                .expect_err("unknown operation")
                .kind,
            wire::ErrorKind::UnknownOp
        );
        assert_eq!(
            decode_selfreg_read(wire::Op::FocusGet, serde_json::json!({"extra":true}))
                .expect_err("invalid body")
                .kind,
            wire::ErrorKind::BadRequest
        );
    }
}
