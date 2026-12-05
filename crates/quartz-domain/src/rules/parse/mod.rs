use super::{
    diagnostic::{Diagnostic, SourceLocation},
    model::RuleOrigin,
};
use std::collections::BTreeMap;

mod diagnostics;
mod grammar;
mod parser;
mod references;
mod source;
mod validate;

pub use diagnostics::ParseRuleSetError;
pub use references::{ReferenceCatalog, ResolveCategoryReferenceError};

/// Maximum conditions in one all/any/none group (quartz-rules/1).
pub(super) const MAX_CONDITIONS: usize = 32;

/// Import authority and known references; user files cannot grant themselves builtin authority.
#[derive(Debug, Clone, Copy)]
pub struct ParseContext<'a> {
    /// Import authority controlling reserved keys and builtin-only metadata.
    pub origin: RuleOrigin,
    /// Existing references against which category values are validated and resolved.
    pub references: &'a ReferenceCatalog,
}

#[derive(Clone, Copy)]
enum Required {
    Yes,
    No,
}
struct Check<'a> {
    context: ParseContext<'a>,
    key: String,
    locations: BTreeMap<String, SourceLocation>,
    diagnostics: Vec<Diagnostic>,
}
