use bon::Builder;

use crate::BoundUnit;

/// Stable names, units, defaults and help owned by one resource bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
#[builder(const)]
pub struct ResourceBoundMetadata {
    name: &'static str,
    unit: BoundUnit,
    default_limit: u64,
    description: &'static str,
    catalog_name: &'static str,
}

impl ResourceBoundMetadata {
    /// Canonical configuration and wire name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// Unit shared by the capacity and measured usage.
    #[must_use]
    pub const fn unit(self) -> BoundUnit {
        self.unit
    }

    /// Built-in capacity in this resource's unit.
    #[must_use]
    pub const fn default_limit(self) -> u64 {
        self.default_limit
    }

    /// Help text describing the bounded resource.
    #[must_use]
    pub const fn description(self) -> &'static str {
        self.description
    }

    /// Persisted full-configuration member spelling.
    #[must_use]
    pub const fn catalog_name(self) -> &'static str {
        self.catalog_name
    }
}
