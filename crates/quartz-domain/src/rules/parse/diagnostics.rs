use super::Check;
use crate::rules::diagnostic::{Diagnostic, DiagnosticCode};
use serde_json::Value;
use snafu::Snafu;

/// A non-empty collection of located syntax or validation diagnostics for one rule file.
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
#[snafu(display("rule set has {} validation errors", diagnostics.len()))]
pub struct ParseRuleSetError {
    diagnostics: Vec<Diagnostic>,
}

impl ParseRuleSetError {
    pub(super) fn new(first: Diagnostic, remaining: impl IntoIterator<Item = Diagnostic>) -> Self {
        Self {
            diagnostics: std::iter::once(first).chain(remaining).collect(),
        }
    }

    /// Borrows every diagnostic in validation order; the slice always contains at least one.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Takes ownership of all diagnostics while preserving their validation order.
    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.diagnostics
    }
}

impl Check<'_> {
    pub(super) fn error(&mut self, code: DiagnosticCode, path: &str, message: impl Into<String>) {
        let mut ancestor = path.to_owned();
        let location = loop {
            if let Some(location) = self.locations.get(&ancestor) {
                break location.clone();
            }
            if let Some(index) = ancestor.rfind(['.', '[']) {
                ancestor.truncate(index);
            } else {
                ancestor.clear();
            }
        };
        self.diagnostics.push(Diagnostic {
            code,
            set_key: self.key.clone(),
            path: path.into(),
            location,
            message: message.into(),
        });
    }
    pub(super) fn keys(&mut self, value: &Value, path: &str, allowed: &[&str]) {
        let Some(table) = value.as_object() else {
            self.error(DiagnosticCode::Key, path, "expected a table");
            return;
        };
        for key in table.keys().filter(|key| !allowed.contains(&key.as_str())) {
            let child = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            self.error(DiagnosticCode::Key, &child, format!("unknown key {key:?}"));
            if let Some(span) = self.locations.get(&format!("{child}#key")) {
                self.diagnostics
                    .last_mut()
                    .expect("just added diagnostic")
                    .location = span.clone();
            }
        }
    }
}
