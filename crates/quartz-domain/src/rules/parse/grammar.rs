use super::{Check, Required};
use crate::rules::{
    PrecedentCaps,
    diagnostic::DiagnosticCode,
    model::{
        Action, BuiltinMetadata, CategoryReference, MatchMode, PolicyPredicate, PrivacyAction,
        Rule, RuleBody, RuleKind, RuleOrigin, WebAction,
    },
};
use serde_json::Value;

/// Rule priority when the optional field is absent.
const DEFAULT_PRIORITY: u16 = 50;
/// Largest rule priority accepted by the published format.
const MAX_PRIORITY: u16 = 1000;

impl Check<'_> {
    fn rule_keys(&mut self, entry: &Value, path: &str, kind: RuleKind, section: &str) {
        let mut keys = vec!["label", "priority"];
        keys.push(if section == "rule" { "id" } else { "target" });
        match kind {
            RuleKind::Precedent => keys.extend(["match", "when", "caps"]),
            RuleKind::PolicyCheck => keys.extend(["match", "when", "predicate"]),
            RuleKind::Classification => keys.extend(["category", "match", "when"]),
            RuleKind::Extraction => keys.extend(["app", "pattern"]),
            RuleKind::Privacy => {
                keys.extend(["match", "when", "preset", "app", "window_title", "web"])
            }
        }
        if self.context.origin == RuleOrigin::Builtin {
            keys.extend(["detector", "languages", "verified", "label_key"]);
        }
        self.keys(entry, path, &keys);
    }
    fn builtin_metadata(
        &mut self,
        entry: &Value,
        path: &str,
        label_key: Option<String>,
    ) -> Option<BuiltinMetadata> {
        if self.context.origin == RuleOrigin::Builtin {
            let detector = self.string(entry, "detector", path, Required::No);
            let verified = entry
                .get("verified")
                .map(|_| self.boolean(entry, "verified", path));
            let mut languages = Vec::new();
            if let Some(value) = entry.get("languages") {
                if let Some(array) = value.as_array() {
                    for value in array {
                        if let Some(language) = value.as_str().filter(|s| !s.is_empty()) {
                            languages.push(language.into());
                        } else {
                            self.error(
                                DiagnosticCode::Value,
                                &format!("{path}.languages"),
                                "expected nonempty language strings",
                            );
                        }
                    }
                } else {
                    self.error(
                        DiagnosticCode::Value,
                        &format!("{path}.languages"),
                        "expected a language array",
                    );
                }
            }
            Some(BuiltinMetadata {
                detector,
                languages,
                verified,
                label_key,
            })
        } else {
            None
        }
    }
    fn priority(&mut self, entry: &Value, path: &str) -> u16 {
        match entry.get("priority") {
            None => DEFAULT_PRIORITY,
            Some(value) => match value
                .as_u64()
                .filter(|value| *value <= u64::from(MAX_PRIORITY))
            {
                Some(value) => u16::try_from(value).expect("checked priority range fits in u16"),
                None => {
                    self.error(
                        DiagnosticCode::Value,
                        &format!("{path}.priority"),
                        "priority must be an integer from 0 to 1000",
                    );
                    // The set is rejected; this value only permits collecting other diagnostics.
                    DEFAULT_PRIORITY
                }
            },
        }
    }
    fn match_mode(&mut self, entry: &Value, path: &str) -> MatchMode {
        self.string(entry, "match", path, Required::No)
            .map_or(MatchMode::All, |value| {
                // Invalid modes are diagnosed before checking the remaining rule fields.
                MatchMode::parse(&value).unwrap_or_else(|| {
                    self.error(
                        DiagnosticCode::Value,
                        &format!("{path}.match"),
                        "match must be all or any",
                    );
                    MatchMode::All
                })
            })
    }
    fn precedent_body(&mut self, entry: &Value, path: &str, mode: MatchMode) -> Option<RuleBody> {
        let caps = match entry.get("caps") {
            None => None,
            Some(value) => match serde_json::from_value::<PrecedentCaps>(value.clone()) {
                Ok(caps) if caps.is_valid() => (!caps.is_empty()).then_some(caps),
                _ => {
                    self.error(
                        DiagnosticCode::Value,
                        &format!("{path}.caps"),
                        "invalid precedent time caps",
                    );
                    return None;
                }
            },
        };
        Some(RuleBody::Precedent {
            mode,
            when: self.conditions(entry, "when", path, RuleKind::Precedent),
            caps,
        })
    }
    fn policy_check_body(
        &mut self,
        entry: &Value,
        path: &str,
        mode: MatchMode,
    ) -> Option<RuleBody> {
        let predicate = match entry
            .get("predicate")
            .cloned()
            .and_then(|value| serde_json::from_value::<PolicyPredicate>(value).ok())
        {
            Some(predicate) if predicate.validate().is_ok() => predicate,
            _ => {
                self.error(
                    DiagnosticCode::Value,
                    &format!("{path}.predicate"),
                    "invalid policy predicate",
                );
                return None;
            }
        };
        let when = if matches!(
            predicate,
            PolicyPredicate::ActiveTime { .. } | PolicyPredicate::ContinuousLimit { .. }
        ) && entry.get("when").is_none()
        {
            Vec::new()
        } else {
            self.conditions(entry, "when", path, RuleKind::PolicyCheck)
        };
        Some(RuleBody::PolicyCheck {
            predicate,
            mode,
            when,
        })
    }
    fn classification_body(
        &mut self,
        entry: &Value,
        path: &str,
        mode: MatchMode,
    ) -> Option<RuleBody> {
        let category = self.required_string(entry, "category", path);
        let uuid = match category {
            Some(category) => self.category(&category, &format!("{path}.category")),
            None => {
                self.error(
                    DiagnosticCode::Ref,
                    &format!("{path}.category"),
                    "category does not exist",
                );
                None
            }
        };
        let when = self.conditions(entry, "when", path, RuleKind::Classification);
        Some(RuleBody::Classification {
            category: CategoryReference {
                uuid: crate::categories::CategoryUuid(uuid?),
            },
            mode,
            when,
        })
    }
    fn extraction_body(&mut self, entry: &Value, path: &str) -> Option<RuleBody> {
        let app = self.conditions(entry, "app", path, RuleKind::Extraction);
        let pattern = self.required_string(entry, "pattern", path)?;
        self.regex(&pattern, &format!("{path}.pattern"), RuleKind::Extraction);
        Some(RuleBody::Extraction { app, pattern })
    }
    fn privacy_body(&mut self, entry: &Value, path: &str, mode: MatchMode) -> Option<RuleBody> {
        let when = self.conditions(entry, "when", path, RuleKind::Privacy);
        let mut action = PrivacyAction::default();
        if let Some(preset) = self.string(entry, "preset", path, Required::No) {
            if ["app", "window_title", "web"]
                .iter()
                .any(|key| entry.get(key).is_some())
            {
                self.error(
                    DiagnosticCode::Key,
                    &format!("{path}.preset"),
                    "preset cannot be combined with field actions",
                );
            }
            action = match preset.as_str() {
                "title_hidden" => PrivacyAction {
                    window_title: Action::Drop,
                    ..action
                },
                "private_window" => PrivacyAction {
                    window_title: Action::Drop,
                    web: WebAction::None,
                    ..action
                },
                "excluded" => PrivacyAction {
                    app: Action::Drop,
                    window_title: Action::Drop,
                    web: WebAction::None,
                },
                _ => {
                    self.error(
                        DiagnosticCode::Value,
                        &format!("{path}.preset"),
                        "unknown privacy preset",
                    );
                    action
                }
            };
        } else {
            if !["app", "window_title", "web"]
                .iter()
                .any(|key| entry.get(key).is_some())
            {
                self.error(
                    DiagnosticCode::Key,
                    path,
                    "privacy rule requires a preset or field action",
                );
            }
            for (key, destination) in [
                ("app", &mut action.app),
                ("window_title", &mut action.window_title),
            ] {
                if let Some(value) = self.string(entry, key, path, Required::No) {
                    if let Some(value) = Action::parse(&value) {
                        *destination = value;
                    } else {
                        self.error(
                            DiagnosticCode::Value,
                            &format!("{path}.{key}"),
                            "expected keep or drop",
                        );
                    }
                }
            }
            if let Some(value) = self.string(entry, "web", path, Required::No) {
                if let Some(value) = WebAction::parse(&value) {
                    action.web = value;
                } else {
                    self.error(
                        DiagnosticCode::Value,
                        &format!("{path}.web"),
                        "unknown web action",
                    );
                }
            }
        }
        Some(RuleBody::Privacy { action, mode, when })
    }
    pub(super) fn rule(
        &mut self,
        entry: &Value,
        path: &str,
        kind: RuleKind,
        id: Option<String>,
        section: &str,
    ) -> Option<Rule> {
        self.rule_keys(entry, path, kind, section);
        let label_key = if self.context.origin == RuleOrigin::Builtin {
            self.string(entry, "label_key", path, Required::No)
        } else {
            None
        };
        let label = self.string(
            entry,
            "label",
            path,
            if label_key.is_some() {
                Required::No
            } else {
                Required::Yes
            },
        );
        let builtin = self.builtin_metadata(entry, path, label_key);
        let priority = self.priority(entry, path);
        let mode = self.match_mode(entry, path);
        let body = match kind {
            RuleKind::Precedent => self.precedent_body(entry, path, mode),
            RuleKind::PolicyCheck => self.policy_check_body(entry, path, mode),
            RuleKind::Classification => self.classification_body(entry, path, mode),
            RuleKind::Extraction => self.extraction_body(entry, path),
            RuleKind::Privacy => self.privacy_body(entry, path, mode),
        }?;
        Some(Rule {
            id: id?,
            label,
            priority,
            builtin,
            body,
        })
    }
}
