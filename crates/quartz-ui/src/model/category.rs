//! Categories: name, palette color and focus tendency.

use quartz_types::CategoryColor;
pub(crate) use quartz_types::{BuiltinCategory, CategoryTendency as Tendency};

/// Display name of a category.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum CategoryName {
    Builtin(BuiltinCategory),
    Uncategorized,
    /// User text shown as is.
    Custom(String),
}

/// Identifies a category within one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct CategoryId(u16);

impl CategoryId {
    /// Wraps a category id from the data source.
    #[must_use]
    pub(crate) const fn new(id: u16) -> Self {
        Self(id)
    }
}

/// A category with its color and tendency.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Category {
    pub(crate) id: CategoryId,
    pub(crate) name: CategoryName,
    pub(crate) color: CategoryColor,
    pub(crate) tendency: Tendency,
}

impl Category {
    /// A built-in category with its default color and tendency.
    #[must_use]
    #[cfg(any(test, feature = "preview"))]
    pub(crate) const fn builtin(id: CategoryId, kind: BuiltinCategory) -> Self {
        Self {
            id,
            name: CategoryName::Builtin(kind),
            color: kind.color(),
            tendency: kind.tendency(),
        }
    }

    #[must_use]
    pub(crate) const fn uncategorized(id: CategoryId) -> Self {
        Self {
            id,
            name: CategoryName::Uncategorized,
            color: CategoryColor::Neutral,
            tendency: Tendency::Neutral,
        }
    }

    /// A user category.
    #[must_use]
    #[cfg_attr(
        all(not(test), not(feature = "preview")),
        expect(dead_code, reason = "used by preview fixtures and their model tests")
    )]
    pub(crate) const fn custom(
        id: CategoryId,
        name: String,
        color: CategoryColor,
        tendency: Tendency,
    ) -> Self {
        Self {
            id,
            name: CategoryName::Custom(name),
            color,
            tendency,
        }
    }

    /// Whether this is the category of time no rule matched.
    #[must_use]
    #[cfg_attr(
        all(not(test), not(feature = "preview")),
        expect(dead_code, reason = "used by preview fixtures and their model tests")
    )]
    pub(crate) fn is_uncategorized(&self) -> bool {
        self.name == CategoryName::Uncategorized
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_types::PaletteSlot;

    #[test]
    fn builtin_categories_use_the_documented_defaults() {
        let development = Category::builtin(CategoryId::new(1), BuiltinCategory::Development);
        assert_eq!(
            development.color,
            CategoryColor::Palette(PaletteSlot::numbered(8))
        );
        assert_eq!(development.tendency, Tendency::Focus);
        let uncategorized = Category::uncategorized(CategoryId::new(2));
        assert_eq!(uncategorized.color, CategoryColor::Neutral);
        assert!(uncategorized.is_uncategorized());
        assert!(!development.is_uncategorized());
    }
}
