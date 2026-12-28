use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

/// Byte quantity, serialized as a canonical unsigned decimal string.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, WireModel,
)]
#[serde(transparent)]
#[wire(view = ByteCountView)]
pub struct ByteCount(#[serde(with = "precision_decimal_integer::decimal_string")] u64);

impl ByteCount {
    /// A quantity of bytes, including zero.
    #[must_use]
    pub const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    /// Number of bytes represented by this quantity.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

crate::size::decimal_quantity_source::decimal_quantity_sources!(ByteCount, ByteCount::new);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn byte_counts_preserve_the_entire_unsigned_range_and_canonical_strings() {
        for bytes in [0, 1, u64::MAX] {
            let count = ByteCount::new(bytes);
            assert_eq!(count.get(), bytes);
            let json = serde_json::to_string(&count).unwrap();
            assert_eq!(json, format!("\"{bytes}\""));
            assert_eq!(serde_json::from_str::<ByteCount>(&json).unwrap(), count);
        }
        for invalid in [
            "0",
            "\"00\"",
            "\"+1\"",
            "\"-1\"",
            "\"18446744073709551616\"",
        ] {
            assert!(serde_json::from_str::<ByteCount>(invalid).is_err());
        }
        assert!(ByteCount::new(1) < ByteCount::new(2));
    }
}
