use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Position of an entry in the journal; the first entry is 1, so that 0 can mean "none yet".
///
/// Written as a decimal string, since the canonical records carry 64-bit values as strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sequence(u64);

impl Sequence {
    /// The position before the first entry.
    pub const NONE: Self = Self(0);

    /// The position `value`.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The following position, `None` when the numbers are exhausted.
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }

    /// The key of the position in a table: big-endian, so that keys order like positions.
    #[must_use]
    pub const fn key(self) -> [u8; size_of::<u64>()] {
        self.0.to_be_bytes()
    }

    /// The position a key spells, `None` for a key of another length.
    #[must_use]
    pub fn from_key(key: &[u8]) -> Option<Self> {
        <[u8; size_of::<u64>()]>::try_from(key)
            .ok()
            .map(|bytes| Self(u64::from_be_bytes(bytes)))
    }
}

impl fmt::Display for Sequence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl Serialize for Sequence {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Sequence {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let value: u64 = text.parse().map_err(serde::de::Error::custom)?;
        if value.to_string() == text {
            Ok(Self(value))
        } else {
            Err(serde::de::Error::custom(
                "a sequence number is a decimal number without sign or leading zeros",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Sequence;

    #[test]
    fn keys_order_like_sequence_numbers() {
        assert!(Sequence::new(255).key() < Sequence::new(256).key());
        assert!(Sequence::new(1).key() < Sequence::new(u64::MAX).key());
    }

    #[test]
    fn a_key_spells_its_sequence_back() {
        let sequence = Sequence::new(0x0102_0304_0506_0708);
        assert_eq!(Sequence::from_key(&sequence.key()), Some(sequence));
        assert_eq!(Sequence::from_key(&[1, 2, 3]), None);
    }

    #[test]
    fn the_last_number_has_no_successor() {
        assert_eq!(Sequence::new(1).next(), Some(Sequence::new(2)));
        assert_eq!(Sequence::new(u64::MAX).next(), None);
    }

    #[test]
    fn it_is_written_as_a_decimal_string_and_read_back() {
        let json = serde_json::to_string(&Sequence::new(18_446_744_073_709_551_615)).unwrap();
        assert_eq!(json, "\"18446744073709551615\"");
        assert_eq!(
            serde_json::from_str::<Sequence>(&json).unwrap(),
            Sequence::new(u64::MAX)
        );
    }

    #[test]
    fn spellings_other_than_the_canonical_decimal_are_refused() {
        for text in ["\"+5\"", "\"05\"", "\"-1\"", "\"5.0\"", "\"\"", "5"] {
            assert!(serde_json::from_str::<Sequence>(text).is_err(), "{text}");
        }
    }
}
