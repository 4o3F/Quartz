//! Translation from storage failures to the stable IPC error contract.

use quartz_data::{
    error::{DataError, DataErrorKind},
    query::RunQueryError,
};
use quartz_protocol::{ErrorKind, ProtocolError};

pub(crate) fn data_kind(kind: DataErrorKind) -> ErrorKind {
    match kind {
        DataErrorKind::BadRequest => ErrorKind::BadRequest,
        DataErrorKind::Forbidden => ErrorKind::Forbidden,
        DataErrorKind::InvalidRange => ErrorKind::InvalidRange,
        DataErrorKind::StaleDocumentRef => ErrorKind::StaleDocumentRef,
        DataErrorKind::PageTooLarge => ErrorKind::PageTooLarge,
        DataErrorKind::CategoryNotFound => ErrorKind::CategoryNotFound,
        DataErrorKind::Internal => ErrorKind::Internal,
        DataErrorKind::VersionExhausted => ErrorKind::VersionExhausted,
        DataErrorKind::Busy => ErrorKind::Busy,
        DataErrorKind::RuleSetStale {
            key,
            current_version,
        } => ErrorKind::RuleSetStale {
            key,
            current_version,
        },
        DataErrorKind::RuleSetNotFound { key } => ErrorKind::RuleSetNotFound { key },
        DataErrorKind::RuleSetReadOnly { key } => ErrorKind::RuleSetReadOnly { key },
        DataErrorKind::RuleSetHasChildren { key } => ErrorKind::RuleSetHasChildren { key },
        DataErrorKind::RuleSetIdentity { key, field } => ErrorKind::RuleSetIdentity { key, field },
        DataErrorKind::RuleValidationFailed {
            diagnostics,
            truncated,
        } => ErrorKind::RuleValidationFailed {
            diagnostics,
            truncated,
        },
    }
}

pub(crate) fn data_error(error: DataError) -> ProtocolError {
    ProtocolError {
        kind: data_kind(error.kind),
        msg: error.msg,
    }
}
pub(crate) fn query_error(error: &RunQueryError) -> ProtocolError {
    ProtocolError::new(data_kind(error.kind()))
}

pub(crate) fn selfreg_read_error(
    error: quartz_data::store::selfreg::read::SelfregReadError<ProtocolError>,
) -> ProtocolError {
    use quartz_data::store::selfreg::read::SelfregReadError;
    match error {
        SelfregReadError::Operation { error } => error,
        SelfregReadError::Unavailable => ProtocolError::new(ErrorKind::Busy),
        SelfregReadError::Storage => ProtocolError::new(ErrorKind::Internal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_schema::{RuleSetVersion, rules::RuleSetIdentityField};

    #[test]
    fn storage_failure_mapping_preserves_codes_fields_and_diagnostics() {
        let cases = [
            (DataErrorKind::BadRequest, ErrorKind::BadRequest),
            (DataErrorKind::Forbidden, ErrorKind::Forbidden),
            (DataErrorKind::InvalidRange, ErrorKind::InvalidRange),
            (DataErrorKind::StaleDocumentRef, ErrorKind::StaleDocumentRef),
            (DataErrorKind::PageTooLarge, ErrorKind::PageTooLarge),
            (DataErrorKind::CategoryNotFound, ErrorKind::CategoryNotFound),
            (DataErrorKind::Internal, ErrorKind::Internal),
            (DataErrorKind::VersionExhausted, ErrorKind::VersionExhausted),
            (DataErrorKind::Busy, ErrorKind::Busy),
            (
                DataErrorKind::RuleSetStale {
                    key: "user.test".into(),
                    current_version: RuleSetVersion(7),
                },
                ErrorKind::RuleSetStale {
                    key: "user.test".into(),
                    current_version: RuleSetVersion(7),
                },
            ),
            (
                DataErrorKind::RuleSetNotFound {
                    key: "user.test".into(),
                },
                ErrorKind::RuleSetNotFound {
                    key: "user.test".into(),
                },
            ),
            (
                DataErrorKind::RuleSetReadOnly {
                    key: "builtin.test".into(),
                },
                ErrorKind::RuleSetReadOnly {
                    key: "builtin.test".into(),
                },
            ),
            (
                DataErrorKind::RuleSetHasChildren {
                    key: "user.test".into(),
                },
                ErrorKind::RuleSetHasChildren {
                    key: "user.test".into(),
                },
            ),
            (
                DataErrorKind::RuleSetIdentity {
                    key: "user.test".into(),
                    field: RuleSetIdentityField::Parent,
                },
                ErrorKind::RuleSetIdentity {
                    key: "user.test".into(),
                    field: RuleSetIdentityField::Parent,
                },
            ),
            (
                DataErrorKind::RuleValidationFailed {
                    diagnostics: vec![],
                    truncated: true,
                },
                ErrorKind::RuleValidationFailed {
                    diagnostics: vec![],
                    truncated: true,
                },
            ),
        ];
        for (kind, expected) in cases {
            let actual = data_error(DataError {
                kind,
                msg: Some("static diagnostic".into()),
            });
            let expected = ProtocolError {
                kind: expected,
                msg: Some("static diagnostic".into()),
            };
            assert_eq!(actual, expected);
            assert_eq!(
                serde_json::to_vec(&actual).expect("mapped error JSON"),
                serde_json::to_vec(&expected).expect("expected error JSON")
            );
        }
    }

    #[test]
    fn query_failures_keep_their_existing_error_codes() {
        for (error, expected) in [
            (RunQueryError::InvalidRange, ErrorKind::InvalidRange),
            (RunQueryError::InvalidDetailRange, ErrorKind::BadRequest),
            (
                RunQueryError::InvalidUnclassifiedRequest,
                ErrorKind::BadRequest,
            ),
            (RunQueryError::InvalidRangeRequest, ErrorKind::BadRequest),
            (RunQueryError::InvalidFactsRequest, ErrorKind::BadRequest),
            (RunQueryError::InvalidDocumentRef, ErrorKind::BadRequest),
            (RunQueryError::StaleDocumentRef, ErrorKind::StaleDocumentRef),
            (RunQueryError::PageTooLarge, ErrorKind::PageTooLarge),
            (RunQueryError::ReadFirstWeekdayError, ErrorKind::Internal),
            (RunQueryError::InvalidDayOffset, ErrorKind::Internal),
            (RunQueryError::ReaderUnavailable, ErrorKind::Internal),
            (RunQueryError::AdvanceQueryError, ErrorKind::Internal),
            (RunQueryError::InvalidRuleEntry, ErrorKind::Internal),
            (
                RunQueryError::RejectQueryError {
                    error: DataError::new(DataErrorKind::Busy),
                },
                ErrorKind::Busy,
            ),
        ] {
            assert_eq!(query_error(&error), ProtocolError::new(expected));
        }
    }

    #[test]
    fn query_source_failures_keep_their_existing_error_codes() {
        use quartz_data::{query::pipeline::DeriveSegmentsError, store::ReadQueryError};
        let zone_error =
            || jiff::tz::TimeZone::get("Invalid/InjectedFailure").expect_err("invalid time zone");
        let errors = [
            (
                RunQueryError::Calendar {
                    source: zone_error(),
                },
                ErrorKind::InvalidRange,
            ),
            (
                RunQueryError::ReadSystemTimeZoneError {
                    source: zone_error(),
                },
                ErrorKind::Internal,
            ),
            (
                RunQueryError::EncodeTimeZoneError {
                    source: zone_error(),
                },
                ErrorKind::Internal,
            ),
            (
                RunQueryError::Cleanup {
                    source: ReadQueryError::InvalidFacts,
                },
                ErrorKind::Internal,
            ),
            (
                RunQueryError::RecoverReader {
                    source: ReadQueryError::ReaderUnavailable,
                    cleanup: Box::new(RunQueryError::ReaderUnavailable),
                },
                ErrorKind::Internal,
            ),
            (
                RunQueryError::Read {
                    source: ReadQueryError::InvalidSettings,
                },
                ErrorKind::Internal,
            ),
            (
                RunQueryError::Derive {
                    source: DeriveSegmentsError::MissingClock,
                },
                ErrorKind::Internal,
            ),
            (
                RunQueryError::Derive {
                    source: DeriveSegmentsError::InvalidSpan,
                },
                ErrorKind::Internal,
            ),
            (
                RunQueryError::Encode {
                    source: serde_json::from_str::<serde_json::Value>("{")
                        .expect_err("invalid JSON"),
                },
                ErrorKind::Internal,
            ),
        ];
        for (error, expected) in errors {
            assert_eq!(query_error(&error), ProtocolError::new(expected));
        }
    }

    #[test]
    fn selfreg_reads_preserve_application_errors_and_reader_failure_codes() {
        use quartz_data::store::selfreg::read::SelfregReadError;
        for kind in [
            ErrorKind::BadRequest,
            ErrorKind::SelfregDisabled,
            ErrorKind::PageTooLarge,
        ] {
            let original = ProtocolError::new(kind);
            assert_eq!(
                selfreg_read_error(SelfregReadError::Operation {
                    error: original.clone()
                }),
                original
            );
        }
        assert_eq!(
            selfreg_read_error(SelfregReadError::Unavailable).kind,
            ErrorKind::Busy
        );
        assert_eq!(
            selfreg_read_error(SelfregReadError::Storage).kind,
            ErrorKind::Internal
        );
    }
}
