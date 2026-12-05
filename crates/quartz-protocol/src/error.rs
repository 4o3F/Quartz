//! Stable IPC error codes and code-specific structured fields (04 §3).

use serde::{Deserialize, Serialize};

use quartz_schema::ProtoRange;

use quartz_schema::RuleSetVersion;

/// Typed error fields serialized flat beside the `code` discriminator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ErrorKind {
    /// The envelope or operation body does not match its schema.
    BadRequest,
    /// The request operation is not recognized.
    UnknownOp,
    /// The first request must be hello.
    HandshakeRequired,
    /// The declared frame payload exceeds the byte limit.
    FrameTooLarge,
    /// One fact record exceeds the encoded `query.facts` frame budget.
    PageTooLarge,
    /// The client and core protocol ranges do not overlap.
    ProtoMismatch {
        /// Core-supported inclusive protocol range.
        supported: ProtoRange,
        /// Core release version to show with the incompatible protocol range.
        core_version: quartz_schema::CoreVersion,
    },
    /// The declared role may not perform this operation.
    Forbidden,
    /// The requested date or time range is invalid.
    InvalidRange,
    /// Document reference inputs changed; refresh the originating query.
    StaleDocumentRef,
    /// The submitted base version differs from the current rule-set version.
    RuleSetStale {
        /// Conflicting rule-set identity.
        key: String,
        /// Current version to read before resubmitting a change.
        current_version: RuleSetVersion,
    },
    /// The selected rule set does not exist.
    RuleSetNotFound {
        key: String,
    },
    /// The targeted category does not exist.
    CategoryNotFound,
    /// The targeted annotation does not exist.
    AnnotationNotFound,
    /// Builtin rule sets can only be changed by embedded upgrades.
    RuleSetReadOnly {
        key: String,
    },
    /// A set with active children cannot be deleted.
    RuleSetHasChildren {
        key: String,
    },
    /// An existing key cannot change its family or parent.
    RuleSetIdentity {
        key: String,
        field: quartz_schema::rules::RuleSetIdentityField,
    },
    /// Rule contents or the candidate tree failed validation.
    RuleValidationFailed {
        diagnostics: Vec<quartz_schema::rules::RuleDiagnostic>,
        truncated: bool,
    },
    /// The core could not complete the request because of an internal failure.
    Internal,
    /// A persisted counter cannot be incremented; the transaction was rolled back.
    VersionExhausted,
    /// The bounded query queue is full; retry later.
    Busy,
    /// The manual backup target file already exists.
    BackupExists,
    SignalRejected,
    SignalRateLimited,
    RequestConflict,
    RequestDeleted,
    VersionConflict {
        expected_version: quartz_schema::selfreg::SelfregVersion,
        current_version: quartz_schema::selfreg::SelfregVersion,
    },
    SelfregStale {
        current_version: quartz_schema::selfreg::SelfregVersion,
    },
    SelfregDisabled,
    SelfregPreviewStale,
    /// An unrecognized future code; additional fields are ignored by this client.
    #[serde(other, skip_serializing)]
    Unknown,
}

impl ErrorKind {
    /// Returns the stable code without inspecting diagnostic text.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::BadRequest => "bad_request",
            Self::UnknownOp => "unknown_op",
            Self::HandshakeRequired => "handshake_required",
            Self::FrameTooLarge => "frame_too_large",
            Self::PageTooLarge => "page_too_large",
            Self::ProtoMismatch { .. } => "proto_mismatch",
            Self::Forbidden => "forbidden",
            Self::InvalidRange => "invalid_range",
            Self::StaleDocumentRef => "stale_document_ref",
            Self::RuleSetStale { .. } => "rule_set_stale",
            Self::RuleSetNotFound { .. } => "rule_set_not_found",
            Self::CategoryNotFound => "category_not_found",
            Self::AnnotationNotFound => "annotation_not_found",
            Self::RuleSetReadOnly { .. } => "rule_set_read_only",
            Self::RuleSetHasChildren { .. } => "rule_set_has_children",
            Self::RuleSetIdentity { .. } => "rule_set_identity",
            Self::RuleValidationFailed { .. } => "rule_validation_failed",
            Self::Internal => "internal",
            Self::Busy => "busy",
            Self::BackupExists => "backup_exists",
            Self::VersionExhausted => "version_exhausted",
            Self::SignalRejected => "signal_rejected",
            Self::SignalRateLimited => "signal_rate_limited",
            Self::RequestConflict => "request_conflict",
            Self::RequestDeleted => "request_deleted",
            Self::VersionConflict { .. } => "version_conflict",
            Self::SelfregStale { .. } => "selfreg_stale",
            Self::SelfregDisabled => "selfreg_disabled",
            Self::SelfregPreviewStale => "selfreg_preview_stale",
            Self::Unknown => "unknown",
        }
    }
}

/// IPC failure body with optional diagnostic text for logs only.
///
/// No code may branch on `msg`; behavior and presentation use the typed error kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolError {
    /// Stable code and its required structured fields.
    #[serde(flatten)]
    pub kind: ErrorKind,
    /// Optional log diagnostic; never use this text for decisions or localization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg: Option<String>,
}

impl ProtocolError {
    /// Constructs an error without diagnostic text.
    #[must_use]
    pub fn new(kind: ErrorKind) -> Self {
        Self { kind, msg: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_wire_names_and_display_codes_agree() {
        for name in [
            "bad_request",
            "unknown_op",
            "handshake_required",
            "frame_too_large",
            "page_too_large",
            "proto_mismatch",
            "forbidden",
            "invalid_range",
            "stale_document_ref",
            "rule_set_stale",
            "rule_set_not_found",
            "category_not_found",
            "annotation_not_found",
            "rule_set_read_only",
            "rule_set_has_children",
            "rule_set_identity",
            "rule_validation_failed",
            "internal",
            "version_exhausted",
            "busy",
            "backup_exists",
            "signal_rejected",
            "signal_rate_limited",
            "request_conflict",
            "request_deleted",
            "version_conflict",
            "selfreg_stale",
            "selfreg_disabled",
            "selfreg_preview_stale",
        ] {
            let mut wire = match name {
                "proto_mismatch" => serde_json::json!({
                    "supported": {"min": 1, "max": 3}, "core_version": "test-core",
                }),
                "rule_set_stale" => serde_json::json!({"key":"user.local", "current_version":7}),
                "rule_set_not_found" | "rule_set_read_only" | "rule_set_has_children" => {
                    serde_json::json!({"key":"user.local"})
                }
                "rule_set_identity" => serde_json::json!({"key":"user.local", "field":"parent"}),
                "rule_validation_failed" => {
                    serde_json::json!({"diagnostics":[], "truncated":false})
                }
                "version_conflict" => {
                    serde_json::json!({"expected_version":6, "current_version":7})
                }
                "selfreg_stale" => serde_json::json!({"current_version":7}),
                _ => serde_json::json!({}),
            };
            wire["code"] = serde_json::json!(name);
            let kind: ErrorKind = serde_json::from_value(wire.clone()).expect("known error kind");
            assert_eq!(kind.code(), name);
            assert_eq!(
                serde_json::to_value(kind).expect("sendable kind"),
                wire,
                "{name} wire round trip",
            );
        }
    }

    #[test]
    fn structured_error_fields_are_required_and_flat() {
        let range = ProtoRange::new(
            quartz_schema::ProtoVersion(1),
            quartz_schema::ProtoVersion(3),
        )
        .expect("range");
        let mismatch = ProtocolError::new(ErrorKind::ProtoMismatch {
            supported: range,
            core_version: quartz_schema::CoreVersion("test-core".into()),
        });
        let wire = serde_json::json!({"code":"proto_mismatch","supported":{"min":1,"max":3},"core_version":"test-core"});
        assert_eq!(serde_json::to_value(&mismatch).expect("serialize"), wire);
        assert_eq!(
            serde_json::from_value::<ProtocolError>(wire).expect("deserialize"),
            mismatch
        );
        assert!(
            serde_json::from_value::<ProtocolError>(
                serde_json::json!({"code":"proto_mismatch", "supported":{"min":1,"max":3}})
            )
            .is_err(),
            "core_version is required before protocol release"
        );
        let stale = ProtocolError::new(ErrorKind::RuleSetStale {
            key: "user.local".into(),
            current_version: RuleSetVersion(7),
        });
        let wire =
            serde_json::json!({"code":"rule_set_stale","key":"user.local","current_version":7});
        assert_eq!(serde_json::to_value(&stale).expect("serialize"), wire);
        assert_eq!(
            serde_json::from_value::<ProtocolError>(wire).expect("deserialize"),
            stale
        );
        for code in ["proto_mismatch", "rule_set_stale"] {
            assert!(
                serde_json::from_value::<ProtocolError>(serde_json::json!({"code":code})).is_err()
            );
        }
        let unknown: ProtocolError = serde_json::from_value(
            serde_json::json!({"code":"future_error","new_field":{},"msg":"diagnostic"}),
        )
        .expect("future error");
        assert_eq!(unknown.kind.code(), "unknown");
        assert_eq!(unknown.msg.as_deref(), Some("diagnostic"));
        assert!(serde_json::to_value(&unknown).is_err());
    }
}
