use std::fmt;

/// Where, inside a field, a validation rule applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleScope {
    /// The field as a whole.
    Field,
    /// Each element of a repeated field.
    Items,
    /// Each key of a map field.
    MapKeys,
    /// Each value of a map field.
    MapValues,
}

impl RuleScope {
    /// Kebab-case name of the scope.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Field => "field",
            Self::Items => "items",
            Self::MapKeys => "map-keys",
            Self::MapValues => "map-values",
        }
    }
}

impl fmt::Display for RuleScope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
