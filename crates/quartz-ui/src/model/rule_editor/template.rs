//! Rule keys, parent choices and TOML template serialization.

use quartz_schema as wire;
use quartz_types::{RULE_FORMAT_VERSION, is_valid_rule_set_key};
use snafu::Snafu;

use crate::model::rules::RuleTree;

/// Required prefix for all user-authored rule-set keys (`docs/rules/rule-format.md` §1).
const USER_KEY_PREFIX: &str = "user.";
/// Initial editable key prefix shown when creating a brand-new user rule set.
pub(super) const DEFAULT_NEW_SET_KEY: &str = "user.";
/// Prefix used when proposing a child rule-set key to override or disable a built-in rule.
const DEFAULT_OVERRIDE_KEY_PREFIX: &str = "user.override-";
/// Prefix used when proposing a classification rule-set key from an unclassified entity.
const DEFAULT_CLASSIFY_KEY_PREFIX: &str = "user.classify-";
/// Fallback slug if a rule or entity identifier has no lowercase ASCII characters.
const FALLBACK_OVERRIDE_SLUG: &str = "rule";
/// Fallback slug if an unclassified entity has no lowercase ASCII characters.
const FALLBACK_CLASSIFY_SLUG: &str = "item";
/// Default user classification set seeded next to the builtin family (rule-format.md).
const DEFAULT_USER_CLASSIFICATION_SET: &str = "user.local.classification";
/// Fallback display name in generated `[set]` headers when no slug is available yet.
const DEFAULT_RULE_SET_NAME: &str = "Custom rules";
/// Upper bound on numeric suffix attempts when deduplicating a suggested child key.
const MAX_KEY_DEDUP_ATTEMPTS: u32 = 999;

/// Client-side validation failure for a newly created user rule-set key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
pub(crate) enum ValidateRuleSetKeyError {
    #[snafu(display("rule-set key cannot be empty"))]
    Empty,
    #[snafu(display("user rule-set key must start with user."))]
    MissingUserPrefix,
    #[snafu(display("user rule-set key must include a non-empty slug after user."))]
    MissingSlug,
    #[snafu(display("rule-set key contains unsupported characters"))]
    InvalidCharacters,
    #[snafu(display("a rule set with this key already exists"))]
    AlreadyExists,
}

/// Validates a new user rule-set key against `quartz-rules/1` naming rules and the loaded tree.
///
/// # Errors
/// Returns [`ValidateRuleSetKeyError`] if the key is empty, lacks the `user.` prefix or slug,
/// contains unsupported characters, or collides with an active key in `tree`.
pub(crate) fn validate_new_set_key(
    raw: &str,
    tree: Option<&RuleTree>,
) -> Result<String, ValidateRuleSetKeyError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ValidateRuleSetKeyError::Empty);
    }
    let Some(slug) = trimmed.strip_prefix(USER_KEY_PREFIX) else {
        return Err(ValidateRuleSetKeyError::MissingUserPrefix);
    };
    if slug.is_empty() {
        return Err(ValidateRuleSetKeyError::MissingSlug);
    }
    if !is_valid_rule_set_key(trimmed) {
        return Err(ValidateRuleSetKeyError::InvalidCharacters);
    }
    if tree.is_some_and(|loaded| loaded.find(trimmed).is_some()) {
        return Err(ValidateRuleSetKeyError::AlreadyExists);
    }
    Ok(trimmed.to_owned())
}

/// One valid parent candidate offered in the "New rule set" parent picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParentOption {
    pub(crate) key: String,
    pub(crate) depth: usize,
    pub(crate) source: wire::rules::RuleSetSource,
}

/// Returns every node in `tree` that belongs to `kind` in preorder traversal.
#[must_use]
pub(crate) fn valid_parents_for_kind(
    tree: &RuleTree,
    kind: wire::rules::AuthoredRuleKind,
) -> Vec<ParentOption> {
    tree.flatten()
        .into_iter()
        .filter(|row| row.node.kind == kind)
        .map(|row| ParentOption {
            key: row.node.key.clone(),
            depth: row.depth,
            source: row.node.source,
        })
        .collect()
}

/// Chooses the default parent for a new set of `kind`: the first built-in set of that family.
#[must_use]
pub(super) fn default_parent_for_kind(
    tree: Option<&RuleTree>,
    kind: wire::rules::AuthoredRuleKind,
) -> Option<String> {
    let loaded = tree?;
    let options = valid_parents_for_kind(loaded, kind);
    options
        .iter()
        .find(|option| option.source == wire::rules::RuleSetSource::Builtin)
        .or_else(|| options.first())
        .map(|option| option.key.clone())
}

/// One `when` condition prefilled into a classification rule template from an unclassified entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrefilledCondition {
    pub(crate) field: &'static str,
    pub(crate) op: &'static str,
    pub(crate) value: String,
}

/// Entity-derived fields used to prefill a new classification rule set from the unclassified queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClassificationRulePrefill {
    pub(crate) slug_hint: String,
    pub(crate) rule_label: String,
    pub(crate) conditions: Vec<PrefilledCondition>,
}

/// Source used to regenerate the template in create mode while [`super::TemplateSync::Auto`] is active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CreateTemplateSource {
    Default,
    OverrideTarget(String),
    PrefilledClassification(ClassificationRulePrefill),
}

/// Suggests a unique `user.*` key for a child set overriding or disabling `rule_id`.
#[must_use]
pub(crate) fn suggested_child_key(rule_id: &str, tree: Option<&RuleTree>) -> String {
    suggested_user_key(
        DEFAULT_OVERRIDE_KEY_PREFIX,
        rule_id,
        FALLBACK_OVERRIDE_SLUG,
        tree,
    )
}

/// Suggests a unique `user.*` key for a new classification set created from an unclassified entity.
#[must_use]
pub(crate) fn suggested_classification_key(slug_hint: &str, tree: Option<&RuleTree>) -> String {
    suggested_user_key(
        DEFAULT_CLASSIFY_KEY_PREFIX,
        slug_hint,
        FALLBACK_CLASSIFY_SLUG,
        tree,
    )
}

pub(super) fn suggested_user_key(
    prefix: &str,
    hint: &str,
    fallback_slug: &str,
    tree: Option<&RuleTree>,
) -> String {
    let candidate = format!("{prefix}{}", slugify(hint, fallback_slug));
    if tree.is_none_or(|loaded| loaded.find(&candidate).is_none()) {
        return candidate;
    }
    for suffix in 2..=MAX_KEY_DEDUP_ATTEMPTS {
        let numbered = format!("{candidate}-{suffix}");
        if tree.is_none_or(|loaded| loaded.find(&numbered).is_none()) {
            return numbered;
        }
    }
    candidate
}

/// Lowercase ASCII slug of `hint` joined by dashes, or `fallback` when nothing remains.
fn slugify(hint: &str, fallback: &str) -> String {
    let mut slug = String::new();
    let mut last_was_dash = false;
    for ch in hint.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() || lower == '_' || lower == '-' {
            slug.push(lower);
            last_was_dash = lower == '-';
        } else if !last_was_dash && !slug.is_empty() {
            slug.push('-');
            last_was_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// User classification sets a prefilled rule can be appended to, in tree order.
#[must_use]
pub(crate) fn classification_append_targets(tree: Option<&RuleTree>) -> Vec<String> {
    tree.map_or_else(Vec::new, |loaded| {
        valid_parents_for_kind(loaded, wire::rules::AuthoredRuleKind::Classification)
            .into_iter()
            .filter(|option| option.source == wire::rules::RuleSetSource::User)
            .map(|option| option.key)
            .collect()
    })
}

/// Default set for appending a prefilled rule: the last set appended to, then the default user
/// classification set, then the first user classification set; `None` creates a new set.
#[must_use]
pub(crate) fn default_append_target(
    tree: Option<&RuleTree>,
    last_target: Option<&str>,
) -> Option<String> {
    let targets = classification_append_targets(tree);
    [last_target, Some(DEFAULT_USER_CLASSIFICATION_SET)]
        .into_iter()
        .flatten()
        .find_map(|preferred| targets.iter().find(|key| *key == preferred).cloned())
        .or_else(|| targets.into_iter().next())
}

/// Appends a `[[rule]]` matching an unclassified entity to an existing set's text, giving it an
/// identifier no other entry in that text uses.
#[must_use]
pub(crate) fn append_prefilled_classification_rule(
    existing: &str,
    prefill: &ClassificationRulePrefill,
) -> String {
    let used = entry_ids(existing);
    let base = format!(
        "match-{}",
        slugify(&prefill.slug_hint, FALLBACK_CLASSIFY_SLUG)
    );
    let id = std::iter::once(base.clone())
        .chain((2..=MAX_KEY_DEDUP_ATTEMPTS).map(|suffix| format!("{base}-{suffix}")))
        .find(|candidate| !used.contains(candidate))
        .unwrap_or(base);
    let mut text = existing.trim_end().to_owned();
    text.push_str("\n\n");
    text.push_str(&prefilled_classification_rule(&id, prefill));
    text
}

/// Every `id` of a `[[rule]]`, `[[override]]` or `[[disable]]` entry in parseable rule text.
fn entry_ids(text: &str) -> std::collections::BTreeSet<String> {
    let Ok(table) = text.parse::<toml::Table>() else {
        return std::collections::BTreeSet::new();
    };
    ["rule", "override", "disable"]
        .into_iter()
        .filter_map(|section| table.get(section)?.as_array())
        .flatten()
        .filter_map(|entry| entry.get("id")?.as_str().map(str::to_owned))
        .collect()
}

/// Builds a `quartz-rules/1` classification template matching an unclassified entity with
/// `category` left empty for the user to pick.
#[must_use]
pub(crate) fn prefilled_classification_template(
    key: &str,
    parent: Option<&str>,
    prefill: &ClassificationRulePrefill,
) -> String {
    let display_name = display_name_for_key(key);
    let mut text = format_set_header(
        key,
        wire::rules::AuthoredRuleKind::Classification,
        &display_name,
        parent,
    );
    text.push('\n');
    text.push_str(&prefilled_classification_rule("match-entity", prefill));
    text
}

/// One `[[rule]]` block matching an unclassified entity with `category` left empty.
fn prefilled_classification_rule(id: &str, prefill: &ClassificationRulePrefill) -> String {
    let escaped_id = toml_basic_string(id);
    let escaped_label = toml_basic_string(&prefill.rule_label);
    let mut text = format!(
        "[[rule]]\n\
         id = {escaped_id}\n\
         label = {escaped_label}\n\
         # Pick a category (e.g. builtin:development, builtin:learning, builtin:communication, builtin:entertainment, builtin:system, or a custom category name)\n\
         category = \"\"\n\
         priority = 50\n\
         match = \"all\"\n\
         when = [\n"
    );
    for condition in &prefill.conditions {
        let escaped_field = toml_basic_string(condition.field);
        let escaped_op = toml_basic_string(condition.op);
        let escaped_value = toml_basic_string(&condition.value);
        text.push_str(&format!(
            "  {{ field = {escaped_field}, op = {escaped_op}, value = {escaped_value} }},\n"
        ));
    }
    text.push_str("]\n");
    text
}

/// Builds a minimal valid `quartz-rules/1` template for a new user rule set of `kind`.
#[must_use]
pub(crate) fn template_for_kind(
    key: &str,
    kind: wire::rules::AuthoredRuleKind,
    parent: Option<&str>,
) -> String {
    let display_name = display_name_for_key(key);
    let mut text = format_set_header(key, kind, &display_name, parent);
    match kind {
        wire::rules::AuthoredRuleKind::PolicyCheck => {
            text.push_str("\n[[rule]]\nid = \"example-check\"\nlabel = \"First activity before 09:00\"\npredicate = { kind = \"active_time\", edge = \"first\", comparison = \"before\", time = \"09:00\" }\n");
        }

        wire::rules::AuthoredRuleKind::Classification => {
            text.push_str(
                "\n[[rule]]\n\
                 id = \"example-rule\"\n\
                 label = \"Example classification rule\"\n\
                 category = \"builtin:development\"\n\
                 priority = 50\n\
                 match = \"all\"\n\
                 when = [\n\
                   { field = \"app.exe_name\", op = \"equals\", value = \"example.exe\" },\n\
                   # { field = \"web.domain\", op = \"domain_suffix\", value = \"github.com\" },\n\
                 ]\n",
            );
        }
        wire::rules::AuthoredRuleKind::Extraction => {
            text.push_str(
                "\n[[rule]]\n\
                 id = \"example-extraction\"\n\
                 label = \"Example extraction rule\"\n\
                 priority = 50\n\
                 app = [\n\
                   { field = \"app.exe_name\", op = \"equals\", value = \"example.exe\" },\n\
                 ]\n\
                 pattern = '^(?P<document>.+?) - Example$'\n",
            );
        }
        wire::rules::AuthoredRuleKind::Privacy => {
            text.push_str(
                "\n[[rule]]\n\
                 id = \"example-privacy\"\n\
                 label = \"Example privacy rule\"\n\
                 match = \"all\"\n\
                 when = [\n\
                   { field = \"app.exe_name\", op = \"equals\", value = \"example.exe\" },\n\
                 ]\n\
                 preset = \"title_hidden\"\n",
            );
        }
    }
    text
}

/// Builds a valid `quartz-rules/1` child-set template that disables a built-in rule and includes a
/// commented `[[override]]` skeleton tailored to `kind`.
#[must_use]
pub(crate) fn override_child_template(
    key: &str,
    kind: wire::rules::AuthoredRuleKind,
    parent: &str,
    target: &str,
) -> String {
    let display_name = display_name_for_key(key);
    let mut text = format_set_header(key, kind, &display_name, Some(parent));
    let escaped_target = toml_basic_string(target);
    text.push_str(&format!(
        "\n[[disable]]\n\
         target = {escaped_target}\n\
         reason = \"Disabled in user child rule set\"\n\n\
         # To replace the built-in rule instead of disabling it, remove [[disable]] above\n\
         # and uncomment the [[override]] block below:\n\
         # [[override]]\n\
         # target = {escaped_target}\n"
    ));
    match kind {
        wire::rules::AuthoredRuleKind::PolicyCheck => text.push_str("# label = \"Custom policy check\"\n# predicate = { kind = \"active_time\", edge = \"first\", comparison = \"before\", time = \"09:00\" }\n"),

        wire::rules::AuthoredRuleKind::Classification => {
            text.push_str(
                "# label = \"Custom override\"\n\
                 # category = \"builtin:development\"\n\
                 # priority = 50\n\
                 # match = \"all\"\n\
                 # when = [\n\
                 #   { field = \"app.exe_name\", op = \"equals\", value = \"example.exe\" },\n\
                 # ]\n",
            );
        }
        wire::rules::AuthoredRuleKind::Extraction => {
            text.push_str(
                "# label = \"Custom extraction override\"\n\
                 # priority = 50\n\
                 # app = [\n\
                 #   { field = \"app.exe_name\", op = \"equals\", value = \"example.exe\" },\n\
                 # ]\n\
                 # pattern = '^(?P<document>.+?) - Example$'\n",
            );
        }
        wire::rules::AuthoredRuleKind::Privacy => {
            text.push_str(
                "# label = \"Custom privacy override\"\n\
                 # match = \"all\"\n\
                 # when = [\n\
                 #   { field = \"app.exe_name\", op = \"equals\", value = \"example.exe\" },\n\
                 # ]\n\
                 # preset = \"title_hidden\"\n",
            );
        }
    }
    text
}

/// Computes the half-open `[start_date, end_date)` range covering the last 7 logical days up to
/// and including `today`.
pub(super) fn rebuild_create_template(
    key: &str,
    kind: wire::rules::AuthoredRuleKind,
    parent: Option<&str>,
    source: &CreateTemplateSource,
) -> String {
    match source {
        CreateTemplateSource::OverrideTarget(target) => {
            if let Some(parent_key) = parent {
                override_child_template(key, kind, parent_key, target)
            } else {
                template_for_kind(key, kind, parent)
            }
        }
        CreateTemplateSource::PrefilledClassification(prefill)
            if kind == wire::rules::AuthoredRuleKind::Classification =>
        {
            prefilled_classification_template(key, parent, prefill)
        }
        CreateTemplateSource::Default | CreateTemplateSource::PrefilledClassification(_) => {
            template_for_kind(key, kind, parent)
        }
    }
}

pub(super) fn format_set_header(
    key: &str,
    kind: wire::rules::AuthoredRuleKind,
    name: &str,
    parent: Option<&str>,
) -> String {
    let mut header = format!(
        "format = {format}\n\n\
         [set]\n\
         key = {key}\n\
         kind = {kind}\n\
         name = {name}\n",
        format = toml_basic_string(RULE_FORMAT_VERSION),
        key = toml_basic_string(key),
        kind = toml_basic_string(rule_kind_wire_str(kind)),
        name = toml_basic_string(name),
    );
    if let Some(parent_key) = parent {
        header.push_str(&format!("parent = {}\n", toml_basic_string(parent_key)));
    }
    header
}

pub(super) fn display_name_for_key(key: &str) -> String {
    match key.strip_prefix(USER_KEY_PREFIX).map(str::trim) {
        Some(slug) if !slug.is_empty() => slug.to_owned(),
        _ => DEFAULT_RULE_SET_NAME.to_owned(),
    }
}

pub(super) const fn rule_kind_wire_str(kind: wire::rules::AuthoredRuleKind) -> &'static str {
    match kind {
        wire::rules::AuthoredRuleKind::Classification => "classification",
        wire::rules::AuthoredRuleKind::Extraction => "extraction",
        wire::rules::AuthoredRuleKind::Privacy => "privacy",
        wire::rules::AuthoredRuleKind::PolicyCheck => "policy_check",
    }
}

pub(super) fn toml_basic_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len().saturating_add(2));
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}
