use std::fmt;

use serde::{Deserialize, Serialize};

use super::address_trait::Address;
use precision_decimal_integer::decimal_string;

/// Offset of a byte in the file image of a binary.
///
/// Serialised as a canonical decimal string, since 64-bit values exceed the exact range of JSON numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FileOffset(#[serde(with = "decimal_string")] u64);

impl FileOffset {
    /// Offset with the given 64-bit value.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// The 64-bit value of the offset.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl Address for FileOffset {
    fn to_u64(self) -> u64 {
        self.0
    }

    fn from_u64(value: u64) -> Option<Self> {
        Some(Self(value))
    }
}

impl fmt::LowerHex for FileOffset {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::LowerHex::fmt(&self.0, formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::FileOffset;

    #[test]
    fn serialises_as_a_canonical_decimal_string() {
        let json = serde_json::to_string(&FileOffset::new(1024)).unwrap();
        assert_eq!(json, "\"1024\"");
    }

    #[test]
    fn deserialises_only_the_canonical_decimal_string() {
        let parsed: FileOffset = serde_json::from_str("\"1024\"").unwrap();
        assert_eq!(parsed, FileOffset::new(1024));
        assert!(serde_json::from_str::<FileOffset>("\"+1024\"").is_err());
        assert!(serde_json::from_str::<FileOffset>("1024").is_err());
    }
}
