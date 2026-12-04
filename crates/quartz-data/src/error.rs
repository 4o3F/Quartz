//! Storage and query failures interpreted by the calling application.

use quartz_schema::{
    RuleSetVersion,
    rules::{RuleDiagnostic, RuleSetIdentityField},
};

/// Failure classification with the fields needed to recover or refresh a read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataErrorKind {
    BadRequest,
    Forbidden,
    InvalidRange,
    StaleDocumentRef,
    PageTooLarge,
    CategoryNotFound,
    RuleSetStale {
        key: String,
        current_version: RuleSetVersion,
    },
    RuleSetNotFound {
        key: String,
    },
    RuleSetReadOnly {
        key: String,
    },
    RuleSetHasChildren {
        key: String,
    },
    RuleSetIdentity {
        key: String,
        field: RuleSetIdentityField,
    },
    RuleValidationFailed {
        diagnostics: Vec<RuleDiagnostic>,
        truncated: bool,
    },
    Internal,
    VersionExhausted,
    Busy,
}

/// A classified data operation failure with optional static diagnostic context.
#[derive(Debug, Clone, PartialEq, Eq, snafu::Snafu)]
#[snafu(display("data operation failed"))]
pub struct DataError {
    pub kind: DataErrorKind,
    pub msg: Option<String>,
}
impl DataError {
    pub fn new(kind: DataErrorKind) -> Self {
        Self { kind, msg: None }
    }
}
