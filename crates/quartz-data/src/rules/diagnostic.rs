//! One encoded-byte budget shared by mutation failures and validation replies.
use crate::budget::JsonBytes;
use crate::error::{DataError, DataErrorKind};
use quartz_domain::rules as domain;
use quartz_schema as wire;

/// Structured `reason` the UI localizes for webpage fields classification rules cannot read yet.
const UNSUPPORTED_IN_CLASSIFICATION: &str = "unsupported_in_classification";

pub(super) struct Diagnostics;
enum DiagnosticLocations<'keys> {
    Text,
    Submitted(&'keys [domain::RuleSetKey]),
}
impl Diagnostics {
    pub(super) fn error(
        diagnostics: &[domain::Diagnostic],
        max_response_bytes: usize,
    ) -> DataError {
        Self::bounded(diagnostics, DiagnosticLocations::Text, max_response_bytes)
    }
    pub(super) fn tree(
        diagnostics: &[domain::Diagnostic],
        keys: &[domain::RuleSetKey],
        max_response_bytes: usize,
    ) -> DataError {
        Self::bounded(
            diagnostics,
            DiagnosticLocations::Submitted(keys),
            max_response_bytes,
        )
    }
    fn bounded(
        diagnostics: &[domain::Diagnostic],
        locations: DiagnosticLocations<'_>,
        max_response_bytes: usize,
    ) -> DataError {
        let mut remaining = max_response_bytes.saturating_sub(
            b"{\"code\":\"rule_validation_failed\",\"diagnostics\":[],\"truncated\":false}".len(),
        );
        let mut items = Vec::new();
        for diagnostic in diagnostics.iter().take(wire::rules::MAX_RULE_DIAGNOSTICS) {
            let item = wire::rules::RuleDiagnostic {
                code: diagnostic.code.as_str().into(),
                path: diagnostic.path.clone(),
                location: (diagnostic.location.has_source_span()
                    && match locations {
                        DiagnosticLocations::Text => true,
                        DiagnosticLocations::Submitted(keys) => {
                            keys.iter().any(|key| key.as_str() == diagnostic.set_key)
                        }
                    })
                .then_some(wire::rules::RuleDiagnosticLocation {
                    line: diagnostic.location.line,
                    column: diagnostic.location.column,
                }),
                params: if diagnostic.message == domain::UNSUPPORTED_CLASSIFICATION_FIELD {
                    std::collections::BTreeMap::from([(
                        "reason".to_owned(),
                        UNSUPPORTED_IN_CLASSIFICATION.to_owned(),
                    )])
                } else {
                    Default::default()
                },
            };
            let separator_bytes = usize::from(!items.is_empty());
            let item_bytes =
                JsonBytes::measure(&item).expect("rule diagnostic is JSON-safe") + separator_bytes;
            if item_bytes > remaining {
                break;
            }
            remaining -= item_bytes;
            items.push(item);
        }
        let truncated = items.len() < diagnostics.len();
        DataError::new(DataErrorKind::RuleValidationFailed {
            diagnostics: items,
            truncated,
        })
    }
}
