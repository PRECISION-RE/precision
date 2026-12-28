use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

/// Element quantity, serialized as a canonical unsigned decimal string.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, WireModel,
)]
#[serde(transparent)]
#[wire(view = ElementCountView)]
pub struct ElementCount(#[serde(with = "precision_decimal_integer::decimal_string")] u64);

impl ElementCount {
    /// Number of elements, including an explicitly empty array.
    #[must_use]
    pub const fn new(count: u64) -> Self {
        Self(count)
    }

    /// Number of elements represented by this quantity.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

crate::size::decimal_quantity_source::decimal_quantity_sources!(ElementCount, ElementCount::new);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_keep_zero_and_full_range_without_noncanonical_spellings() {
        for count in [0, 1, u64::MAX] {
            let value = ElementCount::new(count);
            assert_eq!(value.get(), count);
            let text = serde_json::to_string(&value).unwrap();
            assert_eq!(text, format!("\"{count}\""));
            assert_eq!(serde_json::from_str::<ElementCount>(&text).unwrap(), value);
        }
        for invalid in [
            "0",
            "\"00\"",
            "\"+1\"",
            "\"-1\"",
            "\"18446744073709551616\"",
        ] {
            assert!(serde_json::from_str::<ElementCount>(invalid).is_err());
        }
    }
}
