use crate::field::AttributionField;

/// One field of an attribution with its value rendered as text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AttributionEntry {
    field: AttributionField,
    value: String,
}

impl AttributionEntry {
    /// Entry holding `value` for `field`.
    #[must_use]
    pub fn new(field: AttributionField, value: impl Into<String>) -> Self {
        Self {
            field,
            value: value.into(),
        }
    }

    /// Field the entry holds.
    #[must_use]
    pub const fn field(&self) -> AttributionField {
        self.field
    }

    /// Value of the field as text.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }
}
