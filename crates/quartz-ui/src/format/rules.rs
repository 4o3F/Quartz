//! Rule conditions, diagnostics and preview display text.

use quartz_i18n::LanguageExt as _;

use super::categories::CategoryFormat;
use super::{Arg, Formatter, Msg};
#[cfg(any(test, feature = "preview"))]
use crate::model::RuleCondition;
use crate::model::{
    CategoryCatalog, ConditionItem, ConditionPolarity, DiagnosticCodeKind, EntryConditionSummary,
    PrivacyEffectSummary, ResolvedCategory, RuleEntryLabel, UnclassifiedEntityLabel,
};

/// Localized rule summaries, validation diagnostics and preview results.
pub(crate) trait RulesFormat {
    /// A rule condition as rule text, such as `app.exe_name equals "code.exe"`.
    #[must_use]
    #[cfg(any(test, feature = "preview"))]
    fn rule_condition(&self, condition: &RuleCondition) -> String;

    /// Display label of a rule-set entry in the current interface language.
    #[must_use]
    fn rule_entry_label(&self, label: &RuleEntryLabel) -> String;

    /// Display label of an unclassified queue entity, using localized text for hidden entities.
    #[must_use]
    fn unclassified_entity_label(&self, label: &UnclassifiedEntityLabel) -> String;

    /// Localizes built-in identities while retaining user-supplied names.
    fn rule_set_name(&self, key: &str, name: &str) -> String;

    /// Names the target of an override; unknown targets retain their exact identity.
    fn rule_target_name(&self, target: &str) -> String;

    /// Returns a readable field, its raw identifier, and the operator for a condition row.
    fn readable_rule_condition(&self, item: &ConditionItem) -> (String, String, String);

    /// Summarizes a rule entry's matching conditions and effect for display in the detail list.
    #[must_use]
    fn entry_condition_summary(
        &self,
        summary: &EntryConditionSummary,
        categories: Option<&CategoryCatalog>,
    ) -> String;

    /// Formats a validation diagnostic by its stable code; unknown codes display the code and any
    /// server-supplied path/params so they are never silently dropped.
    #[must_use]
    fn rule_diagnostic_message(&self, diagnostic: &quartz_schema::rules::RuleDiagnostic) -> String;

    /// Formats a protocol category reference from `rules.preview` totals or samples.
    #[must_use]
    fn preview_category_ref(&self, category: &quartz_schema::query::CategoryRef) -> String;

    /// Formats one side of a `rules.preview` sample while strictly respecting privacy redactions.
    #[must_use]
    fn preview_output(&self, output: &quartz_schema::rules::RulePreviewOutput) -> String;
}

impl RulesFormat for Formatter {
    #[cfg(any(test, feature = "preview"))]
    fn rule_condition(&self, condition: &RuleCondition) -> String {
        self.text_with(
            Msg::DetailsCondition,
            &[
                Arg::Field.with(condition.field.as_str()),
                Arg::Operator.with(condition.operator.as_str()),
                Arg::Value.with(&format!("{:?}", condition.value)),
            ],
        )
    }

    fn rule_entry_label(&self, label: &RuleEntryLabel) -> String {
        match label {
            RuleEntryLabel::Text(text) => text.clone(),
            RuleEntryLabel::Key(key) => self
                .language()
                .translate(quartz_i18n::MessageKey::new(key))
                .into_owned(),
            RuleEntryLabel::Identifier(id) => id.clone(),
            RuleEntryLabel::Unnamed => self.text(Msg::RulesEntryUnnamed),
        }
    }

    fn unclassified_entity_label(&self, label: &UnclassifiedEntityLabel) -> String {
        match label {
            UnclassifiedEntityLabel::Visible(text) => text.clone(),
            UnclassifiedEntityLabel::LocalFile => self.text(Msg::WebsitesLocalFile),
            UnclassifiedEntityLabel::HiddenApp => self.text(Msg::RulesUnclassifiedHiddenApp),
            UnclassifiedEntityLabel::HiddenDocument => {
                self.text(Msg::RulesUnclassifiedHiddenDocument)
            }
        }
    }

    fn rule_set_name(&self, key: &str, name: &str) -> String {
        match key {
            "builtin.classification" => self.text(Msg::RulesBuiltinClassification),
            "builtin.extraction" => self.text(Msg::RulesBuiltinExtraction),
            "builtin.privacy" => self.text(Msg::RulesBuiltinPrivacy),
            _ => name.to_owned(),
        }
    }

    fn rule_target_name(&self, target: &str) -> String {
        if target == "builtin.classification/notes-app" {
            self.text_with(Msg::RulesBuiltinTarget, &[Arg::Name.with("Notes apps")])
        } else {
            target.to_owned()
        }
    }

    fn readable_rule_condition(&self, item: &ConditionItem) -> (String, String, String) {
        use quartz_schema::{RuleField, RuleOperator};
        let raw = item.field.as_str().to_owned();
        let field = match item.field {
            RuleField::Domain => self.text(Msg::RulesFieldDomain),
            RuleField::WebKind => self.text(Msg::RulesFieldWebKind),
            RuleField::ExeName => self.text(Msg::RulesFieldApp),
            _ => raw.clone(),
        };
        let op = self.text(match item.op {
            RuleOperator::Equals => Msg::RulesOpEquals,
            RuleOperator::Contains => Msg::RulesOpContains,
            RuleOperator::StartsWith => Msg::RulesOpStarts,
            RuleOperator::EndsWith => Msg::RulesOpEnds,
            RuleOperator::DomainSuffix => Msg::RulesOpDomainSuffix,
            RuleOperator::Regex => Msg::RulesOpRegex,
        });
        let op = if item.polarity == ConditionPolarity::Negated {
            self.text_with(Msg::RulesEntryNotCondition, &[Arg::Condition.with(&op)])
        } else {
            op
        };
        (field, raw, op)
    }

    fn entry_condition_summary(
        &self,
        summary: &EntryConditionSummary,
        categories: Option<&CategoryCatalog>,
    ) -> String {
        match summary {
            EntryConditionSummary::DisableTarget { target, reason } => {
                let base = self.text_with(Msg::RulesEntryDisables, &[Arg::Value.with(target)]);
                match reason {
                    Some(reason) => format!("{base} · {reason}"),
                    None => base,
                }
            }
            EntryConditionSummary::Conditions {
                combinator,
                items,
                privacy,
            } => {
                let mut parts = Vec::new();
                if !items.is_empty() {
                    let joined = items
                        .iter()
                        .map(|item| protocol_condition(self, item, categories))
                        .collect::<Vec<_>>()
                        .join("; ");
                    let msg = match combinator {
                        quartz_schema::rules::RuleMatch::All => Msg::RulesEntryMatchAll,
                        quartz_schema::rules::RuleMatch::Any => Msg::RulesEntryMatchAny,
                    };
                    parts.push(self.text_with(msg, &[Arg::Condition.with(&joined)]));
                }
                if let Some(effect) = privacy {
                    parts.push(privacy_effect(self, effect));
                }
                if parts.is_empty() {
                    self.text(Msg::RulesEntryNoConditions)
                } else {
                    parts.join(" · ")
                }
            }
            EntryConditionSummary::Extraction {
                app_conditions,
                pattern,
            } => {
                let mut parts = Vec::new();
                if !app_conditions.is_empty() {
                    let joined = app_conditions
                        .iter()
                        .map(|item| protocol_condition(self, item, categories))
                        .collect::<Vec<_>>()
                        .join("; ");
                    parts.push(
                        self.text_with(Msg::RulesEntryMatchAll, &[Arg::Condition.with(&joined)]),
                    );
                }
                if let Some(pattern) = pattern {
                    parts.push(self.text_with(
                        Msg::RulesEntryExtractionPattern,
                        &[Arg::Value.with(pattern)],
                    ));
                }
                if parts.is_empty() {
                    self.text(Msg::RulesEntryNoConditions)
                } else {
                    parts.join(" · ")
                }
            }
            EntryConditionSummary::Empty => self.text(Msg::RulesEntryNoConditions),
        }
    }

    fn rule_diagnostic_message(&self, diagnostic: &quartz_schema::rules::RuleDiagnostic) -> String {
        if diagnostic.code == "E-RULE-FIELD"
            && diagnostic
                .params
                .get("reason")
                .is_some_and(|reason| reason == "unsupported_in_classification")
        {
            return self.text(Msg::RulesDiagFieldUnsupportedClassification);
        }
        if diagnostic.code == "E-RULE-FIELD"
            && diagnostic
                .params
                .get("field")
                .is_some_and(|field| field == "web.domian")
        {
            return self.text_with(
                Msg::RulesDiagFieldSuggestion,
                &[Arg::Field.with("web.domian")],
            );
        }
        if diagnostic.code == "E-RULE-SET"
            && diagnostic
                .params
                .get("reason")
                .is_some_and(|reason| reason == "key_changed")
        {
            let key = diagnostic.params.get("key").map_or("", String::as_str);
            return self.text_with(Msg::RulesDiagKeyChanged, &[Arg::Value.with(key)]);
        }
        let params_text = format_diagnostic_params(&diagnostic.params);
        let msg = match DiagnosticCodeKind::parse(&diagnostic.code) {
            DiagnosticCodeKind::Format => Msg::RulesDiagFormat,
            DiagnosticCodeKind::Key => Msg::RulesDiagKey,
            DiagnosticCodeKind::Set => Msg::RulesDiagSet,
            DiagnosticCodeKind::Parent => Msg::RulesDiagParent,
            DiagnosticCodeKind::Target => Msg::RulesDiagTarget,
            DiagnosticCodeKind::Conflict => Msg::RulesDiagConflict,
            DiagnosticCodeKind::Field => Msg::RulesDiagField,
            DiagnosticCodeKind::Op => Msg::RulesDiagOp,
            DiagnosticCodeKind::Value => Msg::RulesDiagValue,
            DiagnosticCodeKind::Regex => Msg::RulesDiagRegex,
            DiagnosticCodeKind::Ref => Msg::RulesDiagRef,
            DiagnosticCodeKind::Dup => Msg::RulesDiagDup,
            DiagnosticCodeKind::Unknown => {
                let mut detail_parts = Vec::new();
                if !diagnostic.path.is_empty() {
                    detail_parts.push(diagnostic.path.clone());
                }
                if !params_text.is_empty() {
                    detail_parts.push(params_text);
                }
                let detail = if detail_parts.is_empty() {
                    diagnostic.code.clone()
                } else {
                    detail_parts.join(" · ")
                };
                return self.text_with(
                    Msg::RulesDiagUnknown,
                    &[Arg::Code.with(&diagnostic.code), Arg::Value.with(&detail)],
                );
            }
        };
        let base = self.text(msg);
        if params_text.is_empty() {
            base
        } else {
            format!("{base} ({params_text})")
        }
    }

    fn preview_category_ref(&self, category: &quartz_schema::query::CategoryRef) -> String {
        match category {
            quartz_schema::query::CategoryRef::Unclassified => {
                self.text(Msg::CategoryUncategorized)
            }
            quartz_schema::query::CategoryRef::Classified { category } => {
                if let Some(name) = category.name.as_deref().map(str::trim)
                    && !name.is_empty()
                {
                    return name.to_owned();
                }
                match category.builtin_key {
                    Some(quartz_schema::BuiltinCategory::Development) => {
                        self.text(Msg::CategoryDevelopment)
                    }
                    Some(quartz_schema::BuiltinCategory::Learning) => {
                        self.text(Msg::CategoryLearning)
                    }
                    Some(quartz_schema::BuiltinCategory::Communication) => {
                        self.text(Msg::CategoryCommunication)
                    }
                    Some(quartz_schema::BuiltinCategory::Entertainment) => {
                        self.text(Msg::CategoryEntertainment)
                    }
                    Some(quartz_schema::BuiltinCategory::System) => self.text(Msg::CategorySystem),
                    None => self.text(Msg::CategoryUncategorized),
                }
            }
        }
    }

    fn preview_output(&self, output: &quartz_schema::rules::RulePreviewOutput) -> String {
        match output {
            quartz_schema::rules::RulePreviewOutput::Classification { category } => {
                self.preview_category_ref(category)
            }
            quartz_schema::rules::RulePreviewOutput::Extraction { extraction } => {
                let mut parts = Vec::new();
                if let Some(document) = extraction.document.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("doc={document}"));
                }
                if let Some(project) = extraction.project.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("project={project}"));
                }
                if let Some(profile) = extraction.profile.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("profile={profile}"));
                }
                if let Some(title) = extraction
                    .normalized_title
                    .as_deref()
                    .filter(|s| !s.is_empty())
                {
                    parts.push(format!("title={title}"));
                }
                if parts.is_empty() {
                    self.text(Msg::RulesPreviewSampleHiddenOrEmpty)
                } else {
                    parts.join(" · ")
                }
            }
            quartz_schema::rules::RulePreviewOutput::Privacy {
                app,
                window_title,
                web,
            } => format!(
                "app={}, title={}, web={}",
                rule_action_str(*app),
                rule_action_str(*window_title),
                rule_web_action_str(*web),
            ),
        }
    }
}

/// Formats one protocol condition with optional negation, resolving category UUID values
/// against `categories` when the condition targets `category`.
#[must_use]
fn protocol_condition(
    formatter: &Formatter,
    item: &ConditionItem,
    categories: Option<&CategoryCatalog>,
) -> String {
    let formatted_value = if item.field == quartz_schema::RuleField::Category {
        let resolved = item
            .value
            .parse::<quartz_schema::Uuid>()
            .ok()
            .and_then(|uuid| categories.map(|catalog| catalog.resolve(&uuid)))
            .unwrap_or(ResolvedCategory::Missing);
        match resolved {
            ResolvedCategory::Active { name, .. } => {
                format!("{:?}", formatter.category_name(&name))
            }
            ResolvedCategory::Missing => formatter.text(Msg::RulesEntryCategoryMissing),
        }
    } else {
        format!("{:?}", item.value)
    };
    let base = formatter.text_with(
        Msg::DetailsCondition,
        &[
            Arg::Field.with(item.field.as_str()),
            Arg::Operator.with(item.op.as_str()),
            Arg::Value.with(&formatted_value),
        ],
    );
    match item.polarity {
        ConditionPolarity::Positive => base,
        ConditionPolarity::Negated => {
            formatter.text_with(Msg::RulesEntryNotCondition, &[Arg::Condition.with(&base)])
        }
    }
}

fn privacy_effect(formatter: &Formatter, effect: &PrivacyEffectSummary) -> String {
    let mut fields = Vec::new();
    if let Some(app) = effect.app {
        fields.push(format!("app={}", rule_action_str(app)));
    }
    if let Some(title) = effect.window_title {
        fields.push(format!("title={}", rule_action_str(title)));
    }
    if let Some(web) = effect.web {
        fields.push(format!("web={}", rule_web_action_str(web)));
    }
    let joined = fields.join(", ");
    formatter.text_with(Msg::RulesEntryPrivacyEffect, &[Arg::Value.with(&joined)])
}

const fn rule_action_str(action: quartz_schema::rules::RuleAction) -> &'static str {
    match action {
        quartz_schema::rules::RuleAction::Keep => "keep",
        quartz_schema::rules::RuleAction::Drop => "drop",
    }
}

const fn rule_web_action_str(action: quartz_schema::rules::RuleWebAction) -> &'static str {
    match action {
        quartz_schema::rules::RuleWebAction::Full => "full",
        quartz_schema::rules::RuleWebAction::DomainOnly => "domain_only",
        quartz_schema::rules::RuleWebAction::None => "none",
    }
}

fn format_diagnostic_params(params: &std::collections::BTreeMap<String, String>) -> String {
    params
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RuleField, RuleOperator, Tendency};
    use quartz_i18n::Language;

    const ZH: Formatter = Formatter::new(Language::SimplifiedChinese);
    const EN: Formatter = Formatter::new(Language::English);

    #[test]
    fn rule_conditions_quote_and_escape_the_value() {
        let condition = RuleCondition {
            field: RuleField::ExeName,
            operator: RuleOperator::Equals,
            value: r#"a "b".exe"#.to_owned(),
        };
        assert_eq!(
            EN.rule_condition(&condition),
            r#"app.exe_name equals "a \"b\".exe""#
        );
    }

    #[test]
    fn rule_entry_labels_and_condition_summaries_format_in_each_language() {
        assert_eq!(
            EN.rule_entry_label(&RuleEntryLabel::Key("privacy.label.private_window".into())),
            "Private window"
        );
        assert_eq!(
            ZH.rule_entry_label(&RuleEntryLabel::Key("privacy.label.private_window".into())),
            "无痕窗口"
        );
        assert_eq!(
            EN.rule_entry_label(&RuleEntryLabel::Unnamed),
            "Unnamed rule"
        );

        let cond = EntryConditionSummary::Conditions {
            combinator: quartz_schema::rules::RuleMatch::All,
            items: vec![ConditionItem {
                field: quartz_schema::RuleField::ExeName,
                op: quartz_schema::RuleOperator::Equals,
                value: "code.exe".into(),
                polarity: ConditionPolarity::Negated,
            }],
            privacy: Some(PrivacyEffectSummary {
                app: Some(quartz_schema::rules::RuleAction::Keep),
                window_title: Some(quartz_schema::rules::RuleAction::Drop),
                web: Some(quartz_schema::rules::RuleWebAction::DomainOnly),
            }),
        };
        let rendered = EN.entry_condition_summary(&cond, None);
        assert!(rendered.contains("NOT app.exe_name equals \"code.exe\""));
        assert!(rendered.contains("title=drop"));
        assert!(rendered.contains("web=domain_only"));

        let disable = EntryConditionSummary::DisableTarget {
            target: "builtin.classification/wechat".into(),
            reason: Some("Handled elsewhere".into()),
        };
        assert_eq!(
            EN.entry_condition_summary(&disable, None),
            "Disables builtin.classification/wechat · Handled elsewhere"
        );
        assert_eq!(EN.tendency(Tendency::Focus), "Focus");
        assert_eq!(ZH.tendency(Tendency::Distraction), "分心");

        let unknown_cat_cond = EntryConditionSummary::Conditions {
            combinator: quartz_schema::rules::RuleMatch::All,
            items: vec![ConditionItem {
                field: quartz_schema::RuleField::Category,
                op: quartz_schema::RuleOperator::Equals,
                value: "00000000-0000-4000-8000-000000000999".into(),
                polarity: ConditionPolarity::Positive,
            }],
            privacy: None,
        };
        let rendered_missing = EN.entry_condition_summary(&unknown_cat_cond, None);
        assert!(rendered_missing.contains("Missing category"));
        assert!(!rendered_missing.contains("00000000-0000-4000-8000-000000000999"));

        let catalog =
            CategoryCatalog::from_protocol(quartz_schema::categories::CategoriesListResponse {
                entities: vec![quartz_schema::categories::EditableCategory {
                    uuid: "00000000-0000-4000-8000-000000000001"
                        .parse()
                        .expect("UUID"),
                    builtin_key: Some(quartz_schema::BuiltinCategory::Development),
                    parent_uuid: None,
                    name: None,
                    color: "cat.8".parse().expect("valid category color"),
                    tendency: quartz_schema::CategoryTendency::Focus,
                    sort_order: 0,
                    archived: false,
                }],
                versions: quartz_schema::query::QueryVersions("categories.v1:1".into()),
                truncated: false,
            })
            .expect("catalog");
        let active_cat_cond = EntryConditionSummary::Conditions {
            combinator: quartz_schema::rules::RuleMatch::All,
            items: vec![ConditionItem {
                field: quartz_schema::RuleField::Category,
                op: quartz_schema::RuleOperator::Equals,
                value: "00000000-0000-4000-8000-000000000001".into(),
                polarity: ConditionPolarity::Positive,
            }],
            privacy: None,
        };
        let rendered_active = ZH.entry_condition_summary(&active_cat_cond, Some(&catalog));
        assert!(rendered_active.contains("开发"));
        assert!(!rendered_active.contains("00000000-0000-4000-8000-000000000001"));
    }

    #[test]
    fn built_in_rule_set_and_override_names_follow_the_interface_language() {
        for (key, zh, en) in [
            (
                "builtin.classification",
                "内置分类",
                "Built-in classification",
            ),
            ("builtin.extraction", "内置提取", "Built-in extraction"),
            ("builtin.privacy", "内置隐私", "Built-in privacy"),
        ] {
            assert_eq!(ZH.rule_set_name(key, en), zh);
            assert_eq!(EN.rule_set_name(key, en), en);
        }
        assert_eq!(
            ZH.rule_set_name("user.study-sites", "Study sites"),
            "Study sites"
        );
        assert_eq!(
            ZH.rule_target_name("builtin.classification/notes-app"),
            "内置 Notes apps"
        );
        assert_eq!(
            EN.rule_target_name("builtin.classification/notes-app"),
            "Built-in Notes apps"
        );
        assert_eq!(
            ZH.rule_target_name("user.custom/unknown"),
            "user.custom/unknown"
        );
    }

    #[test]
    fn rule_diagnostics_and_preview_outputs_format_known_unknown_and_hidden_cases() {
        let known = quartz_schema::rules::RuleDiagnostic {
            code: "E-RULE-FIELD".to_owned(),
            path: "rule[0].when[0].field".to_owned(),
            location: None,
            params: Default::default(),
        };
        assert!(!ZH.rule_diagnostic_message(&known).is_empty());
        assert!(!EN.rule_diagnostic_message(&known).is_empty());
        let mut typo = known.clone();
        typo.params.insert("field".into(), "web.domian".into());
        assert_eq!(
            ZH.rule_diagnostic_message(&typo),
            "字段未知：web.domian。是否想写 web.domain？"
        );
        assert!(
            EN.rule_diagnostic_message(&typo)
                .contains("Did you mean web.domain?")
        );
        let condition = ConditionItem {
            field: quartz_schema::RuleField::Domain,
            op: quartz_schema::RuleOperator::DomainSuffix,
            value: "docs.example".into(),
            polarity: ConditionPolarity::Positive,
        };
        assert_eq!(
            ZH.readable_rule_condition(&condition),
            (
                "网站域名".into(),
                "web.domain".into(),
                "匹配域名及子域名".into()
            )
        );
        assert_eq!(
            EN.readable_rule_condition(&condition),
            (
                "Website domain".into(),
                "web.domain".into(),
                "matches domain".into()
            )
        );
        let ends_with = ConditionItem {
            op: quartz_schema::RuleOperator::EndsWith,
            ..condition
        };
        assert_eq!(ZH.readable_rule_condition(&ends_with).2, "以…结尾");
        assert_eq!(EN.readable_rule_condition(&ends_with).2, "ends with");

        let mut params = std::collections::BTreeMap::new();
        params.insert("detail".to_owned(), "custom_server_hint".to_owned());
        let unknown = quartz_schema::rules::RuleDiagnostic {
            code: "E-RULE-FUTURE".to_owned(),
            path: "rule[0]".to_owned(),
            location: None,
            params,
        };
        let rendered_unknown = EN.rule_diagnostic_message(&unknown);
        assert!(rendered_unknown.contains("E-RULE-FUTURE"));
        assert!(rendered_unknown.contains("custom_server_hint"));

        let hidden_extraction = quartz_schema::rules::RulePreviewOutput::Extraction {
            extraction: quartz_schema::query::TitleExtraction::default(),
        };
        assert_eq!(
            EN.preview_output(&hidden_extraction),
            EN.text(Msg::RulesPreviewSampleHiddenOrEmpty)
        );
        let privacy = quartz_schema::rules::RulePreviewOutput::Privacy {
            app: quartz_schema::rules::RuleAction::Keep,
            window_title: quartz_schema::rules::RuleAction::Drop,
            web: quartz_schema::rules::RuleWebAction::DomainOnly,
        };
        assert_eq!(
            EN.preview_output(&privacy),
            "app=keep, title=drop, web=domain_only"
        );
    }

    #[test]
    fn unsupported_classification_fields_have_localized_diagnostics() {
        let mut diagnostic = quartz_schema::rules::RuleDiagnostic {
            code: "E-RULE-FIELD".into(),
            path: "rule[0].when[0].field".into(),
            location: None,
            params: std::collections::BTreeMap::from([(
                "reason".into(),
                "unsupported_in_classification".into(),
            )]),
        };
        assert_eq!(
            ZH.rule_diagnostic_message(&diagnostic),
            "分类规则暂不支持该字段，请改用 web.domain。"
        );
        assert_eq!(
            EN.rule_diagnostic_message(&diagnostic),
            "Classification rules cannot use this field yet; use web.domain instead."
        );
        diagnostic.params.clear();
        assert!(
            EN.rule_diagnostic_message(&diagnostic)
                .starts_with(&EN.text(Msg::RulesDiagField))
        );
    }

    #[test]
    fn changed_set_keys_explain_that_the_key_is_fixed() {
        let diagnostic = quartz_schema::rules::RuleDiagnostic {
            code: "E-RULE-SET".into(),
            path: "set.key".into(),
            location: None,
            params: std::collections::BTreeMap::from([
                ("reason".into(), "key_changed".into()),
                ("key".into(), "user.classify-overwatch".into()),
            ]),
        };
        assert!(
            ZH.rule_diagnostic_message(&diagnostic)
                .contains("“user.classify-overwatch”")
        );
        assert!(
            EN.rule_diagnostic_message(&diagnostic)
                .contains("“user.classify-overwatch”")
        );
    }

    #[test]
    fn unclassified_entity_labels_localize_hidden_entities() {
        assert_eq!(
            EN.unclassified_entity_label(&UnclassifiedEntityLabel::Visible("Editor".to_owned())),
            "Editor"
        );
        assert_eq!(
            ZH.unclassified_entity_label(&UnclassifiedEntityLabel::HiddenApp),
            ZH.text(Msg::RulesUnclassifiedHiddenApp)
        );
        assert_eq!(
            EN.unclassified_entity_label(&UnclassifiedEntityLabel::HiddenDocument),
            EN.text(Msg::RulesUnclassifiedHiddenDocument)
        );
    }
}
