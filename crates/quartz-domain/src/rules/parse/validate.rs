use super::{Check, MAX_CONDITIONS, Required, ResolveCategoryReferenceError};
use crate::rules::{
    diagnostic::DiagnosticCode,
    model::{
        CaseSensitivity, Condition, Field, MAX_TEXT_UTF16, Operator, REGEX_SIZE_LIMIT, RuleKind,
        field_allows, normalize_domain_value,
    },
};
use quartz_types::is_valid_rule_set_key;
use regex::RegexBuilder;
use serde_json::Value;

impl Check<'_> {
    pub(super) fn target(&mut self, target: &str, path: &str) {
        if !target.split_once('/').is_some_and(|(set, id)| {
            is_valid_rule_set_key(set)
                && !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        }) {
            self.invalid_target(path);
        }
    }
    pub(super) fn invalid_target(&mut self, path: &str) {
        self.error(
            DiagnosticCode::Target,
            &format!("{path}.target"),
            "expected a target in set-key/rule-id format",
        );
    }
    pub(super) fn category(&mut self, reference: &str, path: &str) -> Option<String> {
        match self.context.references.resolve_category(reference) {
            Ok(uuid) => Some(uuid.to_owned()),
            Err(error) => {
                self.error(
                    DiagnosticCode::Ref,
                    path,
                    match error {
                        ResolveCategoryReferenceError::Missing => "category does not exist",
                        ResolveCategoryReferenceError::Ambiguous => {
                            "category name is ambiguous; use a UUID or builtin reference"
                        }
                    },
                );
                None
            }
        }
    }
    /// Records missing or mistyped fields and returns None so other fields can still be checked.
    pub(super) fn required_string(
        &mut self,
        table: &Value,
        key: &str,
        path: &str,
    ) -> Option<String> {
        self.string(table, key, path, Required::Yes)
    }
    pub(super) fn string(
        &mut self,
        table: &Value,
        key: &str,
        path: &str,
        required: Required,
    ) -> Option<String> {
        let path = format!("{path}.{key}");
        match table.get(key) {
            None if matches!(required, Required::No) => None,
            None => {
                self.error(DiagnosticCode::Key, &path, "missing required key");
                None
            }
            Some(Value::String(value)) => {
                if value.is_empty() {
                    self.error(DiagnosticCode::Value, &path, "value must not be empty");
                }
                if key == "value" && value.encode_utf16().count() > MAX_TEXT_UTF16 {
                    self.error(
                        DiagnosticCode::Value,
                        &path,
                        "condition value exceeds 4096 UTF-16 units",
                    );
                }
                Some(value.clone())
            }
            Some(_) => {
                self.error(DiagnosticCode::Value, &path, "expected a string");
                None
            }
        }
    }
    pub(super) fn boolean(&mut self, table: &Value, key: &str, path: &str) -> bool {
        match table.get(key) {
            None => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => {
                self.error(
                    DiagnosticCode::Value,
                    &format!("{path}.{key}"),
                    "expected a boolean",
                );
                false
            }
        }
    }
    pub(super) fn regex(&mut self, pattern: &str, path: &str, kind: RuleKind) {
        match RegexBuilder::new(pattern)
            .size_limit(REGEX_SIZE_LIMIT)
            .dfa_size_limit(REGEX_SIZE_LIMIT)
            .build()
        {
            Err(error) => self.error(DiagnosticCode::Regex, path, error.to_string()),
            Ok(regex) if kind == RuleKind::Extraction => {
                for name in regex.capture_names().flatten() {
                    if !["document", "project", "profile", "dirty"].contains(&name) {
                        self.error(
                            DiagnosticCode::Regex,
                            path,
                            format!("unknown extraction capture {name:?}"),
                        );
                    }
                }
            }
            Ok(_) => {}
        }
    }
    pub(super) fn conditions(
        &mut self,
        table: &Value,
        key: &str,
        path: &str,
        kind: RuleKind,
    ) -> Vec<Condition> {
        let path = format!("{path}.{key}");
        let Some(entries) = table.get(key).and_then(Value::as_array) else {
            self.error(DiagnosticCode::Key, &path, "expected a condition array");
            return Vec::new();
        };
        if entries.is_empty() || entries.len() > MAX_CONDITIONS {
            self.error(
                DiagnosticCode::Value,
                &path,
                format!("expected 1 to {MAX_CONDITIONS} conditions"),
            );
        }
        let mut conditions = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let path = format!("{path}[{index}]");
            self.keys(
                entry,
                &path,
                &["field", "op", "value", "case_sensitive", "negate"],
            );
            let field = self
                .string(entry, "field", &path, Required::Yes)
                .and_then(|value| {
                    let field = Field::parse(&value);
                    if field.is_none_or(|f| !field_allows(f, kind)) {
                        let message = if kind == RuleKind::Classification
                            && matches!(field, Some(Field::TabTitle | Field::BrowserProfile))
                        {
                            crate::rules::UNSUPPORTED_CLASSIFICATION_FIELD
                        } else {
                            "unknown or unavailable field"
                        };
                        self.error(DiagnosticCode::Field, &format!("{path}.field"), message);
                    }
                    field
                });
            let op = self
                .string(entry, "op", &path, Required::Yes)
                .and_then(|value| {
                    let op = Operator::parse(&value);
                    if op.is_none() {
                        self.error(
                            DiagnosticCode::Op,
                            &format!("{path}.op"),
                            "unknown operator",
                        );
                    }
                    op
                });
            let mut value = self.string(entry, "value", &path, Required::Yes);
            let case = if self.boolean(entry, "case_sensitive", &path) {
                CaseSensitivity::Sensitive
            } else {
                CaseSensitivity::Folded
            };
            let negate = self.boolean(entry, "negate", &path);
            if let (Some(field), Some(op), Some(value)) = (field, op, value.as_mut()) {
                if (op == Operator::DomainSuffix && field != Field::Domain)
                    || (matches!(
                        field,
                        Field::WebKind | Field::Category | Field::Tendency | Field::Activity
                    ) && op != Operator::Equals)
                {
                    self.error(
                        DiagnosticCode::Op,
                        &format!("{path}.op"),
                        "operator is not valid for this field",
                    );
                }
                if op == Operator::Regex {
                    self.regex(value, &format!("{path}.value"), RuleKind::Classification);
                }
                if field == Field::Domain && op != Operator::Regex {
                    match normalize_domain_value(op, value) {
                        Ok(normalized) => *value = normalized,
                        Err(_) => self.error(
                            DiagnosticCode::Value,
                            &format!("{path}.value"),
                            "invalid domain name",
                        ),
                    }
                }
                if field == Field::WebKind && crate::rules::WebPageKind::parse(value).is_none()
                    || field == Field::Tendency
                        && !["focus", "neutral", "distraction"].contains(&value.as_str())
                    || field == Field::Activity
                        && !["active", "idle", "locked", "suspended", "no_foreground"]
                            .contains(&value.as_str())
                {
                    self.error(
                        DiagnosticCode::Value,
                        &format!("{path}.value"),
                        "unknown enum value",
                    );
                }
                if field == Field::Category {
                    match self.category(value, &format!("{path}.value")) {
                        Some(uuid) => *value = uuid,
                        None => continue,
                    }
                }
                conditions.push(Condition {
                    field,
                    op,
                    value: value.clone(),
                    case,
                    negate,
                });
            }
        }
        conditions
    }
}
