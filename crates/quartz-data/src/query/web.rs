//! Web-row dependencies for classification and website output.

use quartz_domain::rules::Field;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WebPurpose {
    ClassificationOnly,
    WebsiteOutput,
}

pub(super) fn needs_web_rows(
    required_fields: impl IntoIterator<Item = Field>,
    purpose: WebPurpose,
) -> bool {
    purpose == WebPurpose::WebsiteOutput
        || required_fields
            .into_iter()
            .any(|field| matches!(field, Field::Domain | Field::WebKind))
}
