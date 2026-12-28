use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

/// Bit quantity, serialized as a canonical unsigned decimal string.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, WireModel,
)]
#[serde(transparent)]
#[wire(view = BitCountView)]
pub struct BitCount(#[serde(with = "precision_decimal_integer::decimal_string")] u64);

impl BitCount {
    /// Quantity of bits, including zero.
    #[must_use]
    pub const fn new(bits: u64) -> Self {
        Self(bits)
    }

    /// Number of bits represented by this quantity.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

crate::size::decimal_quantity_source::decimal_quantity_sources!(BitCount, BitCount::new);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bit_quantities_preserve_full_range_and_canonical_text() {
        for value in [0, 1, u64::MAX] {
            let count = BitCount::new(value);
            assert_eq!(count.get(), value);
            let text = serde_json::to_string(&count).unwrap();
            assert_eq!(text, format!("\"{value}\""));
            assert_eq!(serde_json::from_str::<BitCount>(&text).unwrap(), count);
        }
        for invalid in [
            "0",
            "\"00\"",
            "\"-1\"",
            "\"+1\"",
            "\"18446744073709551616\"",
        ] {
            assert!(serde_json::from_str::<BitCount>(invalid).is_err());
        }
    }
}
