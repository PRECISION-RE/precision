use std::fmt;

use serde::{Deserialize, Serialize};

use super::address_trait::Address;
use super::error::AddressError;
use super::relative_virtual_address::RelativeVirtualAddress;
use precision_decimal_integer::decimal_string;

/// Address in the runtime image of a binary.
///
/// Serialised as a canonical decimal string, since 64-bit values exceed the exact range of JSON numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VirtualAddress(#[serde(with = "decimal_string")] u64);

impl VirtualAddress {
    /// Address with the given 64-bit value.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// The 64-bit value of the address.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Address of `relative` in an image loaded at `image_base`.
    ///
    /// # Errors
    ///
    /// [`AddressError::AddressOverflow`] when the sum exceeds 64 bits.
    pub fn from_relative(
        image_base: Self,
        relative: RelativeVirtualAddress,
    ) -> Result<Self, AddressError> {
        image_base
            .0
            .checked_add(u64::from(relative.get()))
            .map(Self)
            .ok_or(AddressError::AddressOverflow {
                image_base: image_base.0,
                relative: relative.get(),
            })
    }

    /// Position of this address relative to `image_base`.
    ///
    /// # Errors
    ///
    /// [`AddressError::BelowImageBase`] when the address precedes the base,
    /// [`AddressError::RelativeAddressOutOfRange`] when the distance exceeds 32 bits.
    pub fn relative_to(self, image_base: Self) -> Result<RelativeVirtualAddress, AddressError> {
        let distance = self
            .0
            .checked_sub(image_base.0)
            .ok_or(AddressError::BelowImageBase {
                address: self.0,
                image_base: image_base.0,
            })?;
        u32::try_from(distance)
            .map(RelativeVirtualAddress::new)
            .map_err(|_| AddressError::RelativeAddressOutOfRange { distance })
    }
}

impl Address for VirtualAddress {
    fn to_u64(self) -> u64 {
        self.0
    }

    fn from_u64(value: u64) -> Option<Self> {
        Some(Self(value))
    }
}

impl fmt::LowerHex for VirtualAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::LowerHex::fmt(&self.0, formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::{AddressError, RelativeVirtualAddress, VirtualAddress};

    const IMAGE_BASE: u64 = 0x0040_0000;

    #[test]
    fn a_relative_address_resolves_against_the_image_base() {
        let address = VirtualAddress::from_relative(
            VirtualAddress::new(IMAGE_BASE),
            RelativeVirtualAddress::new(0x1000),
        );
        assert_eq!(address, Ok(VirtualAddress::new(0x0040_1000)));
    }

    #[test]
    fn resolving_beyond_64_bits_is_refused() {
        let address = VirtualAddress::from_relative(
            VirtualAddress::new(u64::MAX),
            RelativeVirtualAddress::new(1),
        );
        assert_eq!(
            address,
            Err(AddressError::AddressOverflow {
                image_base: u64::MAX,
                relative: 1
            })
        );
    }

    #[test]
    fn an_address_converts_back_to_its_relative_position() {
        let relative =
            VirtualAddress::new(0x0040_1000).relative_to(VirtualAddress::new(IMAGE_BASE));
        assert_eq!(relative, Ok(RelativeVirtualAddress::new(0x1000)));
    }

    #[test]
    fn an_address_below_the_base_has_no_relative_position() {
        let relative =
            VirtualAddress::new(IMAGE_BASE - 1).relative_to(VirtualAddress::new(IMAGE_BASE));
        assert_eq!(
            relative,
            Err(AddressError::BelowImageBase {
                address: IMAGE_BASE - 1,
                image_base: IMAGE_BASE
            })
        );
    }

    #[test]
    fn a_distance_beyond_32_bits_has_no_relative_position() {
        let distance = u64::from(u32::MAX) + 1;
        let relative = VirtualAddress::new(distance).relative_to(VirtualAddress::new(0));
        assert_eq!(
            relative,
            Err(AddressError::RelativeAddressOutOfRange { distance })
        );
    }

    #[test]
    fn serialises_as_a_canonical_decimal_string() {
        let json = serde_json::to_string(&VirtualAddress::new(u64::MAX)).unwrap();
        assert_eq!(json, "\"18446744073709551615\"");
    }

    #[test]
    fn deserialises_only_the_canonical_decimal_string() {
        let parsed: VirtualAddress = serde_json::from_str("\"4194304\"").unwrap();
        assert_eq!(parsed, VirtualAddress::new(IMAGE_BASE));
        assert!(serde_json::from_str::<VirtualAddress>("\"04194304\"").is_err());
        assert!(serde_json::from_str::<VirtualAddress>("4194304").is_err());
    }

    #[test]
    fn hexadecimal_presentation_is_available_for_messages() {
        assert_eq!(
            format!("{:#x}", VirtualAddress::new(IMAGE_BASE)),
            "0x400000"
        );
    }
}
