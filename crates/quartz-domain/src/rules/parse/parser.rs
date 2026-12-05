use super::{Check, ParseContext, ParseRuleSetError, Required, source::parse_source};
use crate::rules::{
    diagnostic::DiagnosticCode,
    model::{
        Content, Disable, EntryPosition, Override, PrecedentBinding, Rule, RuleKind, RuleOrigin,
        RuleSet, SetHeader,
    },
};
use quartz_types::{BUILTIN_RULE_SET_KEY_PREFIX, RULE_FORMAT_VERSION, is_valid_rule_set_key};
use serde_json::Value;
use std::collections::BTreeSet;

impl RuleSet {
    /// Parses and validates every independent entry, returning all semantic diagnostics.
    ///
    /// # Errors
    /// Returns [`ParseRuleSetError`] containing all located diagnostics for invalid syntax, keys, references, or conditions.
    pub fn parse(
        file: &str,
        source: &str,
        context: ParseContext<'_>,
    ) -> Result<Self, ParseRuleSetError> {
        let (root, locations) = parse_source(file, source)?;
        // Diagnostics use the source file label until a set key is available.
        let key = root
            .pointer("/set/key")
            .and_then(Value::as_str)
            .unwrap_or(file)
            .to_owned();
        let mut check = Check {
            context,
            key,
            locations,
            diagnostics: Vec::new(),
        };
        let header = check.header(&root);
        let content = check.content(&root, header.kind);
        let mut diagnostics = check.diagnostics.into_iter();
        if let Some(first) = diagnostics.next() {
            Err(ParseRuleSetError::new(first, diagnostics))
        } else {
            Ok(RuleSet {
                header,
                content,
                locations: check.locations,
            })
        }
    }
}

impl Check<'_> {
    fn header(&mut self, root: &Value) -> SetHeader {
        self.keys(root, "", &["format", "set", "rule", "override", "disable"]);
        if root.get("format").and_then(Value::as_str) != Some(RULE_FORMAT_VERSION) {
            self.error(
                DiagnosticCode::Format,
                "format",
                format!("expected format = \"{RULE_FORMAT_VERSION}\""),
            );
        }
        // Missing headers enter the non-table diagnostic path while other fields are checked.
        let header = root.get("set").unwrap_or(&Value::Null);
        self.keys(
            header,
            "set",
            &["key", "kind", "name", "parent", "description", "precedent"],
        );
        let key = self.required_string(header, "key", "set");
        if key.as_deref().is_none_or(|key| {
            !is_valid_rule_set_key(key)
                || (self.context.origin == RuleOrigin::User
                    && key.starts_with(BUILTIN_RULE_SET_KEY_PREFIX))
        }) {
            self.error(
                DiagnosticCode::Set,
                "set.key",
                "invalid or reserved rule-set key",
            );
        }
        let kind = self
            .required_string(header, "kind", "set")
            .as_deref()
            .and_then(RuleKind::parse);
        // Classification grammar collects the remaining diagnostics when the kind is invalid.
        let kind = kind.unwrap_or_else(|| {
            self.error(DiagnosticCode::Set, "set.kind", "unknown rule kind");
            RuleKind::Classification
        });
        let name = self.required_string(header, "name", "set");
        let parent = self.string(header, "parent", "set", Required::No);
        let description = self.string(header, "description", "set", Required::No);
        let precedent = match header.get("precedent") {
            Some(value) => match serde_json::from_value::<PrecedentBinding>(value.clone()) {
                Ok(binding) => Some(binding),
                Err(_) => {
                    self.error(
                        DiagnosticCode::Ref,
                        "set.precedent",
                        "invalid chain and generation binding",
                    );
                    None
                }
            },
            None => None,
        };
        if (kind == RuleKind::Precedent) != precedent.is_some() {
            self.error(
                DiagnosticCode::Ref,
                "set.precedent",
                "only precedent sets require a chain generation binding",
            );
        }
        if kind == RuleKind::Precedent
            && (parent.is_some() || root.get("override").is_some() || root.get("disable").is_some())
        {
            self.error(
                DiagnosticCode::Conflict,
                "set",
                "precedent rules cannot inherit, override or disable entries",
            );
        }
        SetHeader {
            key: key.unwrap_or_default(),
            kind,
            name: name.unwrap_or_default(),
            parent,
            description,
            precedent,
        }
    }
    fn content(&mut self, root: &Value, kind: RuleKind) -> Content {
        let mut content = Content::default();
        let mut ids = BTreeSet::new();
        let mut targets = BTreeSet::new();
        for section in ["rule", "override", "disable"] {
            let Some(entries) = root.get(section) else {
                continue;
            };
            let Some(entries) = entries.as_array() else {
                self.error(DiagnosticCode::Key, section, "expected an array of tables");
                continue;
            };
            for (index, entry) in entries.iter().enumerate() {
                let path = format!("{section}[{index}]");
                if section == "disable" {
                    self.disable_entry(entry, &path, &mut targets, &mut content);
                    continue;
                }
                if let Some((target, rule)) =
                    self.rule_entry(entry, &path, kind, section, &mut ids, &mut targets)
                {
                    if let Some(target) = target {
                        content.r#override.push(Override { target, rule });
                    } else {
                        content.rule.push(rule);
                    }
                }
            }
        }
        let mut order: Vec<_> =
            content
                .rule
                .iter()
                .enumerate()
                .map(|(i, _)| (format!("rule[{i}].id"), EntryPosition::Rule(i)))
                .chain(
                    content.r#override.iter().enumerate().map(|(i, _)| {
                        (format!("override[{i}].target"), EntryPosition::Override(i))
                    }),
                )
                .chain(
                    content
                        .disable
                        .iter()
                        .enumerate()
                        .map(|(i, _)| (format!("disable[{i}].target"), EntryPosition::Disable(i))),
                )
                .collect();
        order.sort_by_key(|(path, _)| {
            self.locations
                .get(path)
                .map_or(0, |location| location.bytes.start)
        });
        content.order = order.into_iter().map(|(_, position)| position).collect();
        for (index, position) in content.order.iter().enumerate() {
            if content.entry_fields(*position).to_string().len() > crate::rules::MAX_ENTRY_BYTES {
                self.error(
                    DiagnosticCode::Value,
                    &format!("entry[{index}]"),
                    "encoded rule entry exceeds 128 KiB",
                );
            }
        }
        content
    }
    fn disable_entry(
        &mut self,
        entry: &Value,
        path: &str,
        targets: &mut BTreeSet<String>,
        content: &mut Content,
    ) {
        self.keys(entry, path, &["target", "reason"]);
        let target = self.required_string(entry, "target", path);
        match &target {
            Some(target) => {
                self.target(target, path);
                if !targets.insert(target.clone()) {
                    self.error(
                        DiagnosticCode::Conflict,
                        &format!("{path}.target"),
                        "target is modified more than once in this rule set",
                    );
                }
            }
            None => self.invalid_target(path),
        }
        let reason = self.string(entry, "reason", path, Required::No);
        if let Some(target) = target {
            content.disable.push(Disable { target, reason });
        }
    }
    fn rule_entry(
        &mut self,
        entry: &Value,
        path: &str,
        kind: RuleKind,
        section: &str,
        ids: &mut BTreeSet<Option<String>>,
        targets: &mut BTreeSet<String>,
    ) -> Option<(Option<String>, Rule)> {
        let target = if section == "override" {
            self.required_string(entry, "target", path)
        } else {
            None
        };
        if let Some(target) = &target {
            self.target(target, path);
        }
        if let Some(target) = &target
            && !targets.insert(target.clone())
        {
            self.error(
                DiagnosticCode::Conflict,
                &format!("{path}.target"),
                "target is modified more than once in this rule set",
            );
        }
        let id = if section == "rule" {
            self.required_string(entry, "id", path)
        } else {
            target
                .as_deref()
                .and_then(|t| t.split_once('/'))
                .map(|(_, id)| id.to_owned())
        };
        if section == "rule"
            && id.as_deref().is_none_or(|id| {
                id.is_empty()
                    || !id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            })
        {
            self.error(
                DiagnosticCode::Value,
                &format!("{path}.id"),
                "invalid rule identifier",
            );
        }
        // Missing and empty IDs share an incomplete-ID marker for duplicate diagnostics.
        if section == "rule" && !ids.insert(id.as_ref().filter(|id| !id.is_empty()).cloned()) {
            self.error(
                DiagnosticCode::Dup,
                &format!("{path}.id"),
                "duplicate rule identifier",
            );
        }
        let rule = self.rule(entry, path, kind, id, section)?;
        Some((target, rule))
    }
}
