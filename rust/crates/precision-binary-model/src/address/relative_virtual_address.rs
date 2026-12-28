use std::fmt;

use serde::{Deserialize, Serialize};

use super::address_trait::Address;

/// Address relative to the load base of an image, a 32-bit position as in PE headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RelativeVirtualAddress(u32);

impl RelativeVirtualAddress {
    /// Relative address with the given 32-bit value.
    #[must_use]
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    /// The 32-bit value of the relative address.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl Address for RelativeVirtualAddress {
    fn to_u64(self) -> u64 {
        u64::from(self.0)
    }

    fn from_u64(value: u64) -> Option<Self> {
        u32::try_from(value).ok().map(Self)
    }
}

impl fmt::LowerHex for RelativeVirtualAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::LowerHex::fmt(&self.0, formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::{Address, RelativeVirtualAddress};

    #[test]
    fn a_value_beyond_32_bits_is_not_a_relative_address() {
        assert_eq!(
            RelativeVirtualAddress::from_u64(u64::from(u32::MAX) + 1),
            None
        );
    }

    #[test]
    fn the_largest_32_bit_value_is_a_relative_address() {
        assert_eq!(
            RelativeVirtualAddress::from_u64(u64::from(u32::MAX)),
            Some(RelativeVirtualAddress::new(u32::MAX))
        );
    }

    #[test]
    fn serialises_as_a_json_number() {
        let json = serde_json::to_string(&RelativeVirtualAddress::new(4096)).unwrap();
        assert_eq!(json, "4096");
    }
}
