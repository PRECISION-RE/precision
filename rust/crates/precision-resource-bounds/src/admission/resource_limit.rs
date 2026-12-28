use serde::{Deserialize, Serialize};

/// Exact configured capacity serialized as decimal text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ResourceLimit(#[serde(with = "precision_decimal_integer::decimal_string")] u64);

impl ResourceLimit {
    /// Capacity in the unit of its resource bound.
    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }

    pub(super) const fn new(value: u64) -> Self {
        Self(value)
    }
}
