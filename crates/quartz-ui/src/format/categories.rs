//! Category labels and focus tendencies.

use super::{Formatter, Msg};
use crate::model::{BuiltinCategory, CategoryName, Tendency};

/// Localized category names and tendencies.
pub(crate) trait CategoryFormat {
    /// Display name of a category; user names are shown as typed.
    #[must_use]
    fn category_name(&self, name: &CategoryName) -> String;

    /// Localized label for a category's focus tendency.
    #[must_use]
    fn tendency(&self, tendency: Tendency) -> String;
}

impl CategoryFormat for Formatter {
    fn category_name(&self, name: &CategoryName) -> String {
        let msg = match name {
            CategoryName::Custom(text) => return text.clone(),
            CategoryName::Builtin(BuiltinCategory::Development) => Msg::CategoryDevelopment,
            CategoryName::Builtin(BuiltinCategory::Learning) => Msg::CategoryLearning,
            CategoryName::Builtin(BuiltinCategory::Communication) => Msg::CategoryCommunication,
            CategoryName::Builtin(BuiltinCategory::Entertainment) => Msg::CategoryEntertainment,
            CategoryName::Builtin(BuiltinCategory::System) => Msg::CategorySystem,
            CategoryName::Uncategorized => Msg::CategoryUncategorized,
        };
        self.text(msg)
    }

    fn tendency(&self, tendency: Tendency) -> String {
        self.text(match tendency {
            Tendency::Focus => Msg::RulesCategoriesTendencyFocus,
            Tendency::Neutral => Msg::RulesCategoriesTendencyNeutral,
            Tendency::Distraction => Msg::RulesCategoriesTendencyDistraction,
        })
    }
}
