//! Embedded translations shared by the core and user interface.

use std::borrow::Cow;

pub use quartz_types::{ParseLanguageError, UiLanguage as Language};

pub mod duration;

#[cfg(debug_assertions)]
mod pseudo;

mod translations {
    #[cfg(debug_assertions)]
    rust_i18n::i18n!("locales", fallback = "en", backend = super::pseudo::Backend);
    #[cfg(not(debug_assertions))]
    rust_i18n::i18n!("locales", fallback = "en");
}

use translations::{_rust_i18n_t, _rust_i18n_try_translate};

/// One named value inserted into a translated template without rescanning its contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageArgument<'value> {
    name: &'value str,
    value: &'value str,
}
impl<'value> MessageArgument<'value> {
    /// Borrows a placeholder name and its literal replacement text.
    #[must_use]
    pub const fn new(name: &'value str, value: &'value str) -> Self {
        Self { name, value }
    }
}

/// A catalog message identifier, borrowed without allocating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MessageKey<'key>(&'key str);
impl<'key> MessageKey<'key> {
    /// Borrows the identifier used by the embedded catalog and rust-i18n macros.
    #[must_use]
    pub const fn new(key: &'key str) -> Self {
        Self(key)
    }
    /// Returns the identifier at a translation backend boundary.
    #[must_use]
    pub const fn as_str(self) -> &'key str {
        self.0
    }
    /// Looks up this message using the global language.
    #[must_use]
    pub fn translate(self) -> Cow<'key, str> {
        rust_i18n::t!(self.0)
    }
    /// Looks up this message in a language without changing the global language.
    #[must_use]
    pub fn in_language(self, language: Language) -> Cow<'key, str> {
        rust_i18n::t!(self.0, locale = language.code())
    }
    /// Substitutes named placeholders in one pass, preserving placeholder-like argument text.
    #[must_use]
    pub fn format(self, language: Language, arguments: &[MessageArgument<'_>]) -> String {
        let template = self.in_language(language);
        let mut rest = template.as_ref();
        let mut output = String::with_capacity(rest.len());
        const PLACEHOLDER_PREFIX: &str = "%{";
        while let Some(start) = rest.find(PLACEHOLDER_PREFIX) {
            output.push_str(&rest[..start]);
            rest = &rest[start..];
            let Some(end) = rest.find('}') else { break };
            let name = &rest[PLACEHOLDER_PREFIX.len()..end];
            match arguments.iter().find(|argument| argument.name == name) {
                Some(argument) => output.push_str(argument.value),
                None => output.push_str(&rest[..=end]),
            }
            rest = &rest[end + 1..];
        }
        output.push_str(rest);
        output
    }
    /// Checks the language's own catalog without English fallback.
    #[must_use]
    pub fn is_in_catalog(self, language: Language) -> bool {
        translations::_rust_i18n_backend()
            .translate(language.code(), self.0)
            .is_some()
    }
}
impl std::fmt::Display for MessageKey<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}

/// Translation catalog operations for the shared interface language.
pub trait LanguageExt {
    /// Looks up a template in this language, falling back to English for missing messages.
    #[must_use]
    fn translate<'key>(self, key: MessageKey<'key>) -> Cow<'key, str>;
    /// Checks this language's own catalog without falling back to English.
    #[must_use]
    fn has_message(self, key: MessageKey<'_>) -> bool;
    /// Formats an unfinished-command diagnostic in this language.
    #[must_use]
    fn not_implemented(self, operation: &str) -> String;
    /// Sets the global language shared with other rust-i18n consumers.
    fn set_global(self);
}

impl LanguageExt for Language {
    fn translate<'key>(self, key: MessageKey<'key>) -> Cow<'key, str> {
        key.in_language(self)
    }

    fn has_message(self, key: MessageKey<'_>) -> bool {
        key.is_in_catalog(self)
    }

    fn not_implemented(self, operation: &str) -> String {
        rust_i18n::t!(
            "error.not_implemented",
            locale = self.code(),
            operation = operation
        )
        .into_owned()
    }

    fn set_global(self) {
        rust_i18n::set_locale(self.code());
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::{BTreeMap, BTreeSet},
        sync::Mutex,
    };

    // Backend initialization can touch the global locale as well as set_locale.
    pub(super) static LOCALE_TEST_LOCK: Mutex<()> = Mutex::new(());

    use super::translations::_rust_i18n_backend;
    use super::*;

    #[test]
    fn selfreg_toast_messages_exist_in_both_languages_with_matching_placeholders() {
        for key in [
            "toast.selfreg.violation.title",
            "toast.selfreg.violation.summary",
            "toast.selfreg.violation.duration",
            "selfreg.adjudicate.btn_fail",
            "selfreg.adjudicate.btn_allow_preview",
        ] {
            let key = MessageKey::new(key);
            for language in [Language::English, Language::SimplifiedChinese] {
                assert!(key.is_in_catalog(language), "{}: {key}", language.code());
            }
            assert_eq!(
                placeholders(&key.in_language(Language::English)),
                placeholders(&key.in_language(Language::SimplifiedChinese))
            );
        }
    }

    fn placeholders(text: &str) -> BTreeSet<&str> {
        let mut names = BTreeSet::new();
        let mut rest = text;
        while let Some((_, after)) = rest.split_once("%{") {
            let (name, remaining) = after
                .split_once('}')
                .expect("catalog placeholders have closing braces");
            assert!(!name.is_empty(), "empty placeholder in {text}");
            names.insert(name);
            rest = remaining;
        }
        names
    }

    #[test]
    fn message_arguments_compare_names_and_literal_values() {
        assert_eq!(
            MessageArgument::new("name", "value"),
            MessageArgument::new("name", "value")
        );
        assert_ne!(
            MessageArgument::new("name", "value"),
            MessageArgument::new("other", "value")
        );
        assert_ne!(
            MessageArgument::new("name", "value"),
            MessageArgument::new("name", "other")
        );
    }
    #[test]
    fn message_format_preserves_unclosed_and_unknown_placeholders() {
        let _locale = LOCALE_TEST_LOCK.lock().expect("locale lock");
        let arguments = [MessageArgument::new("known", "replacement")];
        assert_eq!(
            MessageKey::new("prefix %{known").format(Language::English, &arguments),
            "prefix %{known"
        );
        assert_eq!(
            MessageKey::new("%{unknown} %{known}").format(Language::English, &arguments),
            "%{unknown} replacement"
        );
        assert_eq!(
            MessageKey::new("%{").format(Language::English, &arguments),
            "%{"
        );
    }
    #[test]
    fn message_format_replaces_repeated_placeholders_without_rescanning_arguments() {
        let _locale = LOCALE_TEST_LOCK.lock().expect("locale lock");
        assert_eq!(
            MessageKey::new("%{name} / %{name} / %{duration}").format(
                Language::English,
                &[
                    MessageArgument::new("name", "literal %{duration}"),
                    MessageArgument::new("duration", "5m"),
                ]
            ),
            "literal %{duration} / literal %{duration} / 5m"
        );
        assert_eq!(
            MessageKey::new("today.legend_item").format(
                Language::English,
                &[
                    MessageArgument::new("name", "literal %{duration}"),
                    MessageArgument::new("duration", "5m"),
                ]
            ),
            "literal %{duration} 5m"
        );
    }
    #[test]
    fn capture_and_builtin_privacy_labels_resolve_in_both_catalogs() {
        let _locale = LOCALE_TEST_LOCK.lock().expect("locale test lock poisoned");
        let sources = [
            include_str!("../../quartz-domain/src/capture/privacy.rs"),
            include_str!("../../quartz-domain/src/rules/builtin-privacy.toml"),
        ];
        let backend = _rust_i18n_backend();
        for source in sources {
            for suffix in source.split("privacy.label.").skip(1) {
                let name: String = suffix
                    .chars()
                    .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                    .collect();
                let key = format!("privacy.label.{name}");
                for locale in ["en", "zh-CN"] {
                    let catalog = backend.messages_for_locale(locale).expect("locale catalog");
                    assert!(
                        catalog
                            .iter()
                            .any(|(candidate, value)| candidate == &key && !value.is_empty()),
                        "{locale}: {key}"
                    );
                }
            }
        }
    }

    #[test]
    fn builtin_extraction_labels_resolve_in_both_catalogs() {
        let _locale = LOCALE_TEST_LOCK.lock().expect("locale test lock poisoned");
        assert!(
            matches!(
                LOCALE_TEST_LOCK.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ),
            "catalog initialization must hold the shared locale lock"
        );
        let source = include_str!("../../quartz-domain/src/rules/builtin-extraction.toml");
        for line in source.lines() {
            let Some(key) = line.strip_prefix("label_key = \"") else {
                continue;
            };
            let key = MessageKey::new(key.strip_suffix('"').expect("quoted label key"));
            for language in [Language::English, Language::SimplifiedChinese] {
                assert!(language.has_message(key), "{language}: {key}");
                assert!(!language.translate(key).is_empty(), "{language}: {key}");
            }
        }
    }

    #[test]
    fn every_locale_has_every_key_and_matching_placeholders() {
        let _locale = LOCALE_TEST_LOCK.lock().expect("locale test lock poisoned");
        // Read the backend directly so fallback cannot hide missing keys.
        let backend = _rust_i18n_backend();
        let catalogs: BTreeMap<_, BTreeMap<_, _>> = backend
            .available_locales()
            .into_iter()
            .map(|locale| {
                let messages = backend
                    .messages_for_locale(&locale)
                    .expect("each advertised locale has an embedded catalog")
                    .into_iter()
                    .collect();
                (locale, messages)
            })
            .collect();
        assert!(catalogs.contains_key("en"), "missing English catalog");
        assert!(catalogs.contains_key("zh-CN"), "missing Chinese catalog");
        #[cfg(debug_assertions)]
        assert!(
            catalogs.contains_key("en-XA"),
            "missing debug pseudo-locale catalog"
        );
        let keys: BTreeSet<_> = catalogs
            .values()
            .flat_map(|catalog| catalog.keys())
            .collect();
        assert!(!keys.is_empty(), "translation catalogs have no keys");
        for (locale, catalog) in &catalogs {
            assert_eq!(
                catalog.keys().collect::<BTreeSet<_>>(),
                keys,
                "keys for {locale}"
            );
            for key in &keys {
                assert_eq!(
                    placeholders(&catalog[*key]),
                    placeholders(&catalogs["en"][*key]),
                    "{locale}: {key}"
                );
            }
        }
    }

    #[test]
    fn translations_and_english_fallback() {
        let _locale = LOCALE_TEST_LOCK.lock().expect("locale test lock poisoned");
        assert_eq!(
            rust_i18n::t!("tray.open", locale = "zh-CN"),
            "打开 Quartz",
            "Chinese tray action"
        );
        assert_eq!(
            rust_i18n::t!("tray.exit", locale = "en"),
            "Exit Quartz",
            "English tray action"
        );
        assert_eq!(
            rust_i18n::t!("app.name", locale = "fr"),
            "Quartz",
            "English fallback for French"
        );
        assert_eq!(
            rust_i18n::t!(
                "error.not_implemented",
                locale = "zh-CN",
                operation = "status"
            ),
            "尚未实现：status",
            "Chinese operation substitution"
        );
        assert_eq!(
            Language::English.not_implemented("rules check"),
            "not implemented yet: rules check",
            "English command diagnostic"
        );
    }

    #[test]
    fn global_locale_changes_translation_but_cli_errors_remain_english() {
        let _locale = LOCALE_TEST_LOCK.lock().expect("locale test lock poisoned");
        Language::SimplifiedChinese.set_global();
        assert_eq!(
            MessageKey::new("tray.open").translate(),
            "打开 Quartz",
            "global Chinese locale"
        );
        assert_eq!(
            Language::English.not_implemented("status"),
            "not implemented yet: status",
            "CLI diagnostic with Chinese global locale"
        );
        #[cfg(debug_assertions)]
        {
            Language::PseudoEnglish.set_global();
            assert!(
                MessageKey::new("tray.open").translate().starts_with('['),
                "pseudo-locale translation must have a start marker"
            );
        }
        Language::English.set_global();
        assert_eq!(
            MessageKey::new("tray.open").translate(),
            "Open Quartz",
            "global English locale"
        );
    }

    #[test]
    fn languages_parse_their_codes_and_translate_without_the_global_locale() {
        let _locale = LOCALE_TEST_LOCK.lock().expect("locale test lock poisoned");
        for language in Language::ALL {
            assert_eq!(language.code().parse::<Language>(), Ok(*language));
        }
        assert!("zh".parse::<Language>().is_err());
        assert!("fr".parse::<Language>().is_err());
        assert_eq!(
            MessageKey::new("tray.open").in_language(Language::SimplifiedChinese),
            "打开 Quartz"
        );
        assert_eq!(
            Language::SimplifiedChinese.translate(MessageKey::new("tray.open")),
            "打开 Quartz"
        );
        assert!(Language::SimplifiedChinese.has_message(MessageKey::new("tray.open")));
        assert!(!Language::SimplifiedChinese.has_message(MessageKey::new("no.such.key")));
        assert_eq!(
            Language::negotiate(&["fr", "zh-TW"]),
            Language::SimplifiedChinese
        );
    }

    #[test]
    fn preferred_languages_are_matched_in_order() {
        let _locale = LOCALE_TEST_LOCK.lock().expect("locale test lock poisoned");
        for (preferred, expected) in [
            (vec![], "en"),
            (vec!["fr"], "en"),
            (vec!["fr", "zh-TW", "en"], "zh-CN"),
            (vec!["en-US", "zh-CN"], "en"),
            (vec!["ZH-cn"], "zh-CN"),
        ] {
            assert_eq!(
                Language::negotiate(&preferred).code(),
                expected,
                "{preferred:?}"
            );
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn pseudo_locale_is_expanded_and_preserves_substitutions() {
        let _locale = LOCALE_TEST_LOCK.lock().expect("locale test lock poisoned");
        let backend = _rust_i18n_backend();
        for (key, english) in backend.messages_for_locale("en").expect("English catalog") {
            let pseudo = backend
                .translate("en-XA", &key)
                .expect("each English message has a generated pseudo translation");
            assert!(pseudo.starts_with('[') && pseudo.ends_with(']'), "{key}");
            assert!(
                pseudo.chars().count() >= english.chars().count() * 14 / 10,
                "{key}"
            );
            assert_eq!(placeholders(&pseudo), placeholders(&english), "{key}");
        }
        let message = rust_i18n::t!(
            "error.not_implemented",
            locale = "en-XA",
            operation = "status"
        );
        assert!(message.contains("status"), "missing operation in {message}");
        assert!(
            !message.contains("%{"),
            "unresolved placeholder in {message}"
        );
        assert_eq!(
            Language::negotiate(&["en-XA"]).code(),
            "en-XA",
            "explicit pseudo-locale selection"
        );
    }
}
