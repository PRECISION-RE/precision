use serde::{Deserialize, Serialize};

/// Zero-based virtual method slot index, independent of its target address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VirtualMethodIndex(u32);

impl VirtualMethodIndex {
    /// Encoded slot index.
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// Numeric slot index.
    pub const fn get(self) -> u32 {
        self.0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "slot-index serialization assertions")]
mod tests {
    use super::*;

    #[test]
    fn slot_indices_preserve_the_full_unsigned_range() {
        for index in [0, 1, u32::MAX] {
            let value = VirtualMethodIndex::new(index);
            assert_eq!(value.get(), index);
            let json = serde_json::to_string(&value).unwrap();
            assert_eq!(
                serde_json::from_str::<VirtualMethodIndex>(&json).unwrap(),
                value
            );
        }
    }
}
