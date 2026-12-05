//! Category references in classification rules: the copyable reference for each category and local
//! hints for `E-RULE-REF` category diagnostics.
//!
//! Diagnostics never carry rule source text, so the hint reads the referenced value from the local
//! editor buffer at the diagnostic's line.

use quartz_schema as wire;

use crate::model::{CategoryItem, CategoryOrigin};

/// One category the rule text can reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CategoryChoice {
    /// Localized display name.
    pub(crate) label: String,
    /// Text to write as `category = "<reference>"`.
    pub(crate) reference: String,
}

/// Builds copyable references for `items`, labelled by `label`.
///
/// Built-in categories use `builtin:<key>`, which survives renames and needs no translation. User
/// categories use their name when it is unique, else their UUID.
pub(crate) fn category_choices<'a>(
    items: impl IntoIterator<Item = &'a CategoryItem> + Clone,
    mut label: impl FnMut(&CategoryItem) -> String,
) -> Vec<CategoryChoice> {
    items
        .clone()
        .into_iter()
        .map(|item| {
            let reference = match item.origin {
                CategoryOrigin::Builtin(builtin) => format!("builtin:{}", builtin.key()),
                CategoryOrigin::User => match item.custom_name.as_deref() {
                    Some(name) if name_count(items.clone(), name) == 1 => name.to_owned(),
                    _ => item.uuid.as_str().to_owned(),
                },
            };
            CategoryChoice {
                label: label(item),
                reference,
            }
        })
        .collect()
}

fn name_count<'a>(items: impl IntoIterator<Item = &'a CategoryItem>, name: &str) -> usize {
    items
        .into_iter()
        .filter(|item| item.custom_name.as_deref() == Some(name))
        .count()
}

/// Why a classification rule's `category` reference failed to resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CategoryProblem {
    /// No category has this reference; `suggestion` is the reference the author likely meant.
    Missing {
        value: String,
        suggestion: Option<String>,
    },
    /// Several categories share this name.
    Ambiguous { value: String },
}

/// Explains an `E-RULE-REF` diagnostic on a `category` key, or `None` for any other diagnostic or
/// when the referenced value cannot be read from `text`.
pub(crate) fn category_problem<'a>(
    text: &str,
    diagnostic: &wire::rules::RuleDiagnostic,
    items: impl IntoIterator<Item = &'a CategoryItem> + Clone,
    choices: &[CategoryChoice],
) -> Option<CategoryProblem> {
    if diagnostic.code != "E-RULE-REF" || !diagnostic.path.ends_with(".category") {
        return None;
    }
    let line = diagnostic.location.as_ref()?.line.checked_sub(1)?;
    let value = category_value(text.lines().nth(line)?)?;
    if name_count(items, &value) > 1 {
        return Some(CategoryProblem::Ambiguous { value });
    }
    let suggestion = suggest(&value, choices);
    Some(CategoryProblem::Missing { value, suggestion })
}

/// Reads the string value of a `category = "…"` line.
fn category_value(line: &str) -> Option<String> {
    let rest = line.trim_start().strip_prefix("category")?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let body = &rest[quote.len_utf8()..];
    Some(body[..body.find(quote)?].to_owned())
}

/// Finds the reference matching `value` by label, reference or bare built-in key, ignoring case.
fn suggest(value: &str, choices: &[CategoryChoice]) -> Option<String> {
    let wanted = value.trim();
    if wanted.is_empty() {
        return None;
    }
    let bare = wanted
        .strip_prefix("builtin:")
        .or_else(|| wanted.strip_prefix("BUILTIN:"))
        .unwrap_or(wanted);
    choices
        .iter()
        .find(|choice| {
            choice.label.trim().to_lowercase() == wanted.to_lowercase()
                || choice.reference.eq_ignore_ascii_case(wanted)
                || choice
                    .reference
                    .strip_prefix("builtin:")
                    .is_some_and(|key| key.eq_ignore_ascii_case(bare))
        })
        .map(|choice| choice.reference.clone())
        .filter(|reference| reference != value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BuiltinCategory, CategoryColor, CategoryName, Tendency};

    fn item(uuid: &str, origin: CategoryOrigin, name: Option<&str>) -> CategoryItem {
        CategoryItem {
            uuid: uuid.parse().expect("canonical test UUID"),
            parent_uuid: None,
            origin,
            custom_name: name.map(str::to_owned),
            display_name: match (origin, name) {
                (_, Some(name)) => CategoryName::Custom(name.to_owned()),
                (CategoryOrigin::Builtin(builtin), None) => CategoryName::Builtin(builtin),
                (CategoryOrigin::User, None) => CategoryName::Custom(String::new()),
            },
            color: CategoryColor::Neutral,
            tendency: Tendency::Neutral,
            archive_state: crate::model::categories::CategoryArchiveState::Active,
            depth: 0,
        }
    }

    const DEV: &str = "00000000-0000-4000-8000-000000000001";
    const READ: &str = "00000000-0000-4000-8000-000000000002";
    const A: &str = "00000000-0000-4000-8000-000000000003";
    const B: &str = "00000000-0000-4000-8000-000000000004";

    fn catalog() -> Vec<CategoryItem> {
        vec![
            item(
                DEV,
                CategoryOrigin::Builtin(BuiltinCategory::Development),
                None,
            ),
            item(READ, CategoryOrigin::User, Some("阅读")),
            item(A, CategoryOrigin::User, Some("项目")),
            item(B, CategoryOrigin::User, Some("项目")),
        ]
    }

    fn choices(items: &[CategoryItem]) -> Vec<CategoryChoice> {
        category_choices(items, |item| match &item.display_name {
            CategoryName::Custom(name) => name.clone(),
            _ => "开发".to_owned(),
        })
    }

    fn diagnostic(line: usize) -> wire::rules::RuleDiagnostic {
        wire::rules::RuleDiagnostic {
            code: "E-RULE-REF".into(),
            path: "rules[0].category".into(),
            location: Some(wire::rules::RuleDiagnosticLocation { line, column: 1 }),
            params: Default::default(),
        }
    }

    #[test]
    fn choices_use_builtin_keys_unique_names_and_uuids_for_duplicates() {
        let items = catalog();
        let references: Vec<_> = choices(&items)
            .into_iter()
            .map(|choice| choice.reference)
            .collect();
        assert_eq!(
            references,
            ["builtin:development", "阅读", A, B].map(str::to_owned)
        );
    }

    #[test]
    fn missing_category_suggests_the_builtin_reference_for_a_localized_name_or_bare_key() {
        let items = catalog();
        let choices = choices(&items);
        for (written, expected) in [
            ("开发", Some("builtin:development")),
            ("Development", Some("builtin:development")),
            ("builtin:Development", Some("builtin:development")),
            ("写作", None),
        ] {
            let text = format!("[[rules]]\ncategory = \"{written}\"\n");
            assert_eq!(
                category_problem(&text, &diagnostic(2), &items, &choices),
                Some(CategoryProblem::Missing {
                    value: written.to_owned(),
                    suggestion: expected.map(str::to_owned),
                }),
                "{written}"
            );
        }
    }

    #[test]
    fn duplicate_names_are_reported_as_ambiguous() {
        let items = catalog();
        let text = "[[rules]]\n  category = '项目'  # note\n";
        assert_eq!(
            category_problem(text, &diagnostic(2), &items, &choices(&items)),
            Some(CategoryProblem::Ambiguous {
                value: "项目".to_owned()
            })
        );
    }

    #[test]
    fn other_diagnostics_and_unreadable_lines_have_no_category_hint() {
        let items = catalog();
        let choices = choices(&items);
        let mut other = diagnostic(1);
        other.code = "E-RULE-FIELD".into();
        assert!(category_problem("category = \"x\"", &other, &items, &choices).is_none());
        assert!(category_problem("name = \"x\"", &diagnostic(1), &items, &choices).is_none());
        assert!(category_problem("category = \"x\"", &diagnostic(5), &items, &choices).is_none());
    }
}
