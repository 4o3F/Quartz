use snafu::Snafu;
use std::collections::{BTreeMap, BTreeSet};

/// Stable identifiers and display names resolved independently at rule admission.
#[derive(Debug, Clone, Default)]
pub struct ReferenceCatalog {
    identifiers: BTreeMap<String, String>,
    names: BTreeMap<String, BTreeSet<String>>,
}
/// A category reference is absent or its display name identifies multiple categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum ResolveCategoryReferenceError {
    /// The referenced identifier or display name does not exist.
    #[snafu(display("category does not exist"))]
    Missing,
    /// More than one category has this display name.
    #[snafu(display("category name is ambiguous"))]
    Ambiguous,
}
impl ReferenceCatalog {
    /// Adds one category without allowing its display name to shadow an identifier.
    pub fn insert_category(&mut self, uuid: &str, builtin_key: Option<&str>, name: Option<&str>) {
        self.identifiers
            .insert(uuid.to_ascii_lowercase(), uuid.to_owned());
        if let Some(key) = builtin_key {
            self.identifiers
                .insert(format!("builtin:{key}"), uuid.to_owned());
        }
        if let Some(name) = name {
            self.names
                .entry(name.to_owned())
                .or_default()
                .insert(uuid.to_owned());
        }
    }
    /// Resolves identifiers directly and display names only when their match is unique.
    ///
    /// # Errors
    /// Returns a typed missing or ambiguous reference error.
    pub fn resolve_category(&self, reference: &str) -> Result<&str, ResolveCategoryReferenceError> {
        if let Some(identifier) = crate::categories::CategoryIdentifier::parse(reference) {
            return self
                .identifiers
                .get(&identifier.key())
                .map(String::as_str)
                .ok_or(ResolveCategoryReferenceError::Missing);
        }
        let matches = self
            .names
            .get(reference)
            .ok_or(ResolveCategoryReferenceError::Missing)?;
        if matches.len() != 1 {
            return Err(ResolveCategoryReferenceError::Ambiguous);
        }
        matches
            .first()
            .map(String::as_str)
            .ok_or(ResolveCategoryReferenceError::Missing)
    }
}
