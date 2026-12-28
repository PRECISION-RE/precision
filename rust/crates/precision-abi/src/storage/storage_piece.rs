use super::StorageLocation;
use precision_binary_model::BitCount;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Mapping from a value's bit offset to one contiguous physical location.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    bon::Builder,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = StoragePieceView)]
#[wire_source(error = StoragePieceSourceError, constructed, buffered_error = StoragePieceBufferedSourceError)]
pub struct StoragePiece {
    value_offset: BitCount,
    location: StorageLocation,
}

impl StoragePiece {
    /// First mapped value bit, numbered from its least-significant end.
    #[must_use]
    pub const fn value_offset(self) -> BitCount {
        self.value_offset
    }
    /// Physical location of the mapped bits.
    #[must_use]
    pub const fn location(self) -> StorageLocation {
        self.location
    }
    pub(super) fn joined(self, next: Self) -> Option<Self> {
        if self
            .value_offset
            .get()
            .checked_add(self.location.size().get())?
            != next.value_offset.get()
        {
            return None;
        }
        Some(Self {
            location: self.location.joined(next.location)?,
            ..self
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::ByteDisplacement;
    #[test]
    fn piece_keeps_the_value_coordinate_separate_from_stack_displacement() {
        let location = StorageLocation::Stack {
            location: super::super::StackLocation::builder()
                .offset(ByteDisplacement::new(4))
                .size(BitCount::new(32))
                .build()
                .unwrap(),
        };
        let piece = StoragePiece::builder()
            .value_offset(BitCount::new(64))
            .location(location)
            .build();
        assert_eq!(piece.value_offset(), BitCount::new(64));
        assert_eq!(piece.location(), location);
        assert_eq!(
            serde_json::from_str::<StoragePiece>(&serde_json::to_string(&piece).unwrap()).unwrap(),
            piece
        );
    }
}
