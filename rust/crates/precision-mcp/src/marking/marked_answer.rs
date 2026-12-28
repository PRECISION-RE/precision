use std::collections::BTreeMap;

use precision_contract_projection::TextOrigin;

/// The text of a result as a client receives it, with the count of the marks it holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkedAnswer {
    pub(super) text: String,
    pub(super) counts: BTreeMap<TextOrigin, u64>,
}

impl MarkedAnswer {
    /// The text, each value the product did not write inside its mark.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text, taken out.
    #[must_use]
    pub fn into_text(self) -> String {
        self.text
    }

    /// How many values the text marks, by origin.
    #[must_use]
    pub const fn counts(&self) -> &BTreeMap<TextOrigin, u64> {
        &self.counts
    }
}
