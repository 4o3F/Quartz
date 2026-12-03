//! Classification rules as the explain tree shows them (07 section 6).

#[cfg(any(test, feature = "preview"))]
pub(crate) use quartz_types::{RuleField, RuleOperator};

/// Identifies a rule within one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg(any(test, feature = "preview"))]
pub(crate) struct RuleId(u32);

#[cfg(any(test, feature = "preview"))]
impl RuleId {
    /// Wraps a rule id from the data source.
    #[must_use]
    pub(crate) const fn new(id: u32) -> Self {
        Self(id)
    }
}

/// One condition: a field, an operator and the expected value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg(any(test, feature = "preview"))]
pub(crate) struct RuleCondition {
    pub(crate) field: RuleField,
    pub(crate) operator: RuleOperator,
    pub(crate) value: String,
}

/// A classification rule.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg(any(test, feature = "preview"))]
pub(crate) struct Rule {
    pub(crate) id: RuleId,
    /// Key of the rule set that defines the rule, such as `builtin.classification`.
    pub(crate) rule_set: String,
    pub(crate) name: String,
    pub(crate) priority: u32,
    pub(crate) condition: RuleCondition,
}

/// Why a segment got its category: the rule and the field value it matched.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg(any(test, feature = "preview"))]
pub(crate) struct Explanation {
    pub(crate) rule: Rule,
    /// The value the segment had in the rule's field.
    pub(crate) actual: String,
}
