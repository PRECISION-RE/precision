use bon::Builder;

use crate::field::AttributionField;

/// Immutable attribution field and borrowed text value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Builder)]
pub struct AttributionEntryView<'a> {
    field: AttributionField,
    value: &'a str,
}

impl<'a> AttributionEntryView<'a> {
    /// Field represented by this entry.
    #[must_use]
    pub const fn field(&self) -> AttributionField {
        self.field
    }

    /// Text borrowed from the attribution or a fixed domain name.
    #[must_use]
    pub const fn value(&self) -> &'a str {
        self.value
    }
}
