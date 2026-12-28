use super::{RegisterSlice, StackLocation};
use precision_binary_model::X86Register;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Physical location of one contiguous piece of a value.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = StorageLocationView)]
#[wire_source(error = StorageLocationSourceError, constructed, buffered_error = StorageLocationBufferedSourceError)]
pub enum StorageLocation {
    /// Slice within one register.
    Register {
        /// Validated register bits.
        slice: RegisterSlice,
    },
    /// Range on the entry stack.
    Stack {
        /// Validated stack range.
        location: StackLocation,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum StorageSpace {
    Register(X86Register),
    EntryStack,
}

impl StorageLocation {
    /// Number of bits at this location.
    #[must_use]
    pub const fn size(self) -> precision_binary_model::BitCount {
        match self {
            Self::Register { slice } => slice.size(),
            Self::Stack { location } => location.size(),
        }
    }
    pub(super) fn physical_range(self) -> (StorageSpace, i128, i128) {
        let (space, start) = match self {
            Self::Register { slice } => (
                StorageSpace::Register(slice.register()),
                i128::from(slice.offset().get()),
            ),
            Self::Stack { location } => (
                StorageSpace::EntryStack,
                i128::from(location.offset().get()) * super::constants::BITS_PER_BYTE,
            ),
        };
        (space, start, start + i128::from(self.size().get()))
    }
    pub(super) const fn prefix(self, size: precision_binary_model::BitCount) -> Self {
        match self {
            Self::Register { slice } => Self::Register {
                slice: slice.prefix(size),
            },
            Self::Stack { location } => Self::Stack {
                location: location.prefix(size),
            },
        }
    }

    pub(super) fn joined(self, next: Self) -> Option<Self> {
        match (self, next) {
            (Self::Register { slice }, Self::Register { slice: next }) => {
                slice.joined(next).map(|slice| Self::Register { slice })
            }
            (Self::Stack { location }, Self::Stack { location: next }) => location
                .joined(next)
                .map(|location| Self::Stack { location }),
            (Self::Register { .. }, Self::Stack { .. })
            | (Self::Stack { .. }, Self::Register { .. }) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::{BitCount, ByteDisplacement, X86Register32};
    #[test]
    fn register_and_entry_stack_spaces_keep_distinct_coordinates() {
        let register = StorageLocation::Register {
            slice: RegisterSlice::builder()
                .register(X86Register::General {
                    register: X86Register32::Eax,
                })
                .offset(BitCount::new(8))
                .size(BitCount::new(8))
                .build()
                .unwrap(),
        };
        let stack = StorageLocation::Stack {
            location: StackLocation::builder()
                .offset(ByteDisplacement::new(-4))
                .size(BitCount::new(32))
                .build()
                .unwrap(),
        };
        assert_eq!(register.size(), BitCount::new(8));
        assert_eq!(register.physical_range().1, 8);
        assert_eq!(stack.physical_range(), (StorageSpace::EntryStack, -32, 0));
        assert!(register.joined(stack).is_none());
        for location in [register, stack] {
            assert_eq!(
                serde_json::from_str::<StorageLocation>(&serde_json::to_string(&location).unwrap())
                    .unwrap(),
                location
            );
        }
    }
}
