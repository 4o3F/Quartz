//! Privacy-aware field projection and normalized observation snapshots.

use super::extract::Extraction;
use crate::rules::{Field, WebPageKind};
use crate::{domain_name::DomainName, text::NfcText};
use std::collections::BTreeMap;

/// An observation with typed field names, NFC text, and a validated IDNA domain.
#[derive(Clone, Default)]
pub struct FieldSnapshot {
    /// Present non-domain fields as NFC text; absent map entries represent unavailable fields.
    pub text: BTreeMap<Field, NfcText>,
    /// Validated IDNA domain used for `web.domain`, independently of the text map.
    pub domain: Option<DomainName>,
}
impl std::fmt::Debug for FieldSnapshot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FieldSnapshot")
            .field("text_fields", &self.text.keys().collect::<Vec<_>>())
            .field("domain", &self.domain.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}
impl FieldSnapshot {
    /// Projects only requested foreground fields, including permitted extraction outputs.
    #[must_use]
    pub fn from_foreground(
        row: &crate::facts::Foreground,
        required: impl IntoIterator<Item = Field>,
        extraction: Option<&Extraction>,
    ) -> Self {
        Self::from_foreground_with_domain(row, required, extraction, None)
    }
    /// Projects requested foreground and domain fields, deriving `web.kind = website` when present.
    #[must_use]
    pub fn from_foreground_with_domain(
        row: &crate::facts::Foreground,
        required: impl IntoIterator<Item = Field>,
        extraction: Option<&Extraction>,
        domain: Option<&DomainName>,
    ) -> Self {
        Self::from_foreground_with_web(
            row,
            required,
            extraction,
            domain,
            domain.map(|_| WebPageKind::Website),
        )
    }
    /// Projects requested foreground, domain, and browser page-kind fields.
    #[must_use]
    pub fn from_foreground_with_web(
        row: &crate::facts::Foreground,
        required: impl IntoIterator<Item = Field>,
        extraction: Option<&Extraction>,
        domain: Option<&DomainName>,
        web_kind: Option<WebPageKind>,
    ) -> Self {
        let mut snapshot = Self::default();
        let values = ForegroundFields {
            row,
            extraction,
            domain,
            web_kind,
        };
        for field in required {
            if field == Field::Domain {
                snapshot.domain = values.domain().cloned();
            } else if let Some(FieldText::Nfc(value) | FieldText::Raw(value)) = values.text(field) {
                snapshot.text.insert(field, NfcText::new(value));
            }
        }
        snapshot
    }
    pub(super) fn value(&self, field: Field) -> Option<&str> {
        if field == Field::Domain {
            self.domain.as_ref().map(DomainName::as_ascii)
        } else {
            self.text.get(&field).map(NfcText::as_str)
        }
    }
}
/// Both fast classification and explanations cache each field's bounded comparison forms.
pub(super) enum FieldText<'text> {
    Nfc(&'text str),
    Raw(&'text str),
}
pub(super) trait ReadFields {
    fn text(&self, field: Field) -> Option<FieldText<'_>>;
    fn domain(&self) -> Option<&DomainName>;
}
impl ReadFields for FieldSnapshot {
    fn text(&self, field: Field) -> Option<FieldText<'_>> {
        self.value(field).map(FieldText::Nfc)
    }
    fn domain(&self) -> Option<&DomainName> {
        self.domain.as_ref()
    }
}
pub(super) struct ForegroundFields<'row> {
    pub(super) row: &'row crate::facts::Foreground,
    pub(super) extraction: Option<&'row Extraction>,
    pub(super) domain: Option<&'row DomainName>,
    pub(super) web_kind: Option<WebPageKind>,
}
impl ReadFields for ForegroundFields<'_> {
    fn text(&self, field: Field) -> Option<FieldText<'_>> {
        let row = self.row;
        if row.capture_level() == crate::facts::CaptureLevel::Excluded {
            return None;
        }
        let extraction = self.extraction.filter(|_| {
            row.capture_level() == crate::facts::CaptureLevel::Full
                && row.visible_app().is_some()
                && row.visible_title().is_some()
        });
        let value = match field {
            Field::IdentityKey => row.visible_app().map(|app| app.identity_key.as_str()),
            Field::ExeName => row.visible_app().and_then(|app| app.exe_name.as_deref()),
            Field::DisplayName => row.visible_app().map(|app| app.display_name.as_str()),
            Field::WindowClass => row.visible_window_class(),
            Field::RawTitle => row.visible_title(),
            Field::NormalizedTitle => {
                extraction.and_then(|value| value.normalized_title.as_deref())
            }
            Field::Document => extraction.and_then(|value| value.document.as_deref()),
            Field::Project => extraction.and_then(|value| value.project.as_deref()),
            Field::Profile => extraction.and_then(|value| value.profile.as_deref()),
            Field::Domain => self.domain().map(DomainName::as_ascii),
            Field::WebKind => self
                .web_kind
                .filter(|_| self.row.is_retained_window())
                .map(WebPageKind::as_str),
            Field::TabTitle
            | Field::BrowserProfile
            | Field::Category
            | Field::Tendency
            | Field::Activity => None,
        };
        value.map(FieldText::Raw)
    }
    fn domain(&self) -> Option<&DomainName> {
        self.domain.filter(|_| self.row.is_retained_window())
    }
}
