use super::{ImageStage, StageAddress};
use crate::address::{AddressError, AddressRange, FileOffset, VirtualAddress};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Contiguous range bound to one image address space.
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
#[serde(tag = "stage", content = "range", rename_all = "snake_case")]
#[wire(view = StageRangeView)]
#[wire_source(error = StageRangeSourceError, constructed, buffered_error = StageRangeBufferedSourceError)]
pub enum StageRange {
    /// Range of offsets in the file image.
    FileImage(AddressRange<FileOffset>),
    /// Range of virtual addresses in the runtime image.
    RuntimeImage(AddressRange<VirtualAddress>),
}

impl StageRange {
    /// Range starting at a stage-qualified address.
    ///
    /// # Errors
    ///
    /// [`AddressError::RangeEndOverflow`] when the exclusive end exceeds the address space.
    pub fn new(start: StageAddress, length: u64) -> Result<Self, AddressError> {
        match start {
            StageAddress::FileImage(offset) => AddressRange::builder()
                .start(offset)
                .length(length)
                .build()
                .map(Self::FileImage),
            StageAddress::RuntimeImage(address) => AddressRange::builder()
                .start(address)
                .length(length)
                .build()
                .map(Self::RuntimeImage),
        }
    }

    /// Image stage containing the range.
    #[must_use]
    pub const fn stage(self) -> ImageStage {
        match self {
            Self::FileImage(_) => ImageStage::FileImage,
            Self::RuntimeImage(_) => ImageStage::RuntimeImage,
        }
    }

    /// First position, retaining its address-space identity.
    #[must_use]
    pub const fn start(self) -> StageAddress {
        match self {
            Self::FileImage(range) => StageAddress::FileImage(range.start()),
            Self::RuntimeImage(range) => StageAddress::RuntimeImage(range.start()),
        }
    }

    /// Number of bytes in the range.
    #[must_use]
    pub const fn length(self) -> u64 {
        match self {
            Self::FileImage(range) => range.length(),
            Self::RuntimeImage(range) => range.length(),
        }
    }

    /// Exclusive end position within the range's address space.
    #[must_use]
    pub fn end_exclusive(self) -> u64 {
        match self {
            Self::FileImage(range) => range.end_exclusive(),
            Self::RuntimeImage(range) => range.end_exclusive(),
        }
    }

    /// Whether the address belongs to this range and its image stage.
    #[must_use]
    pub fn contains(self, address: StageAddress) -> bool {
        match (self, address) {
            (Self::FileImage(range), StageAddress::FileImage(address)) => range.contains(address),
            (Self::RuntimeImage(range), StageAddress::RuntimeImage(address)) => {
                range.contains(address)
            }
            (Self::FileImage(_), StageAddress::RuntimeImage(_))
            | (Self::RuntimeImage(_), StageAddress::FileImage(_)) => false,
        }
    }

    /// Whether two nonempty ranges share a position in the same image stage.
    #[must_use]
    pub fn overlaps(self, other: Self) -> bool {
        match (self, other) {
            (Self::FileImage(left), Self::FileImage(right)) => left.overlaps(&right),
            (Self::RuntimeImage(left), Self::RuntimeImage(right)) => left.overlaps(&right),
            (Self::FileImage(_), Self::RuntimeImage(_))
            | (Self::RuntimeImage(_), Self::FileImage(_)) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn construction_preserves_stage_and_refuses_overflow() {
        for start in [
            StageAddress::FileImage(FileOffset::new(0x1000)),
            StageAddress::RuntimeImage(VirtualAddress::new(0x1000)),
        ] {
            let range = StageRange::new(start, 16).unwrap();
            assert_eq!(range.start(), start);
            assert_eq!(range.length(), 16);
            assert!(StageRange::new(start, u64::MAX).is_err());
        }
    }

    #[test]
    fn equal_numeric_positions_in_different_stages_never_overlap_or_contain_each_other() {
        let file = StageRange::FileImage(
            AddressRange::builder()
                .start(FileOffset::new(0x1000))
                .length(16)
                .build()
                .unwrap(),
        );
        let runtime = StageRange::RuntimeImage(
            AddressRange::builder()
                .start(VirtualAddress::new(0x1000))
                .length(16)
                .build()
                .unwrap(),
        );
        assert!(!file.overlaps(runtime));
        assert!(!runtime.overlaps(file));
        assert!(!file.contains(runtime.start()));
        assert!(!runtime.contains(file.start()));
        assert_ne!(file.stage(), runtime.stage());
    }

    #[test]
    fn same_stage_membership_and_overlap_obey_half_open_ranges() {
        for ranges in [
            [
                StageRange::FileImage(
                    AddressRange::builder()
                        .start(FileOffset::new(0x1000))
                        .length(16)
                        .build()
                        .unwrap(),
                ),
                StageRange::FileImage(
                    AddressRange::builder()
                        .start(FileOffset::new(0x100f))
                        .length(1)
                        .build()
                        .unwrap(),
                ),
                StageRange::FileImage(
                    AddressRange::builder()
                        .start(FileOffset::new(0x1010))
                        .length(1)
                        .build()
                        .unwrap(),
                ),
                StageRange::FileImage(
                    AddressRange::builder()
                        .start(FileOffset::new(0x1001))
                        .length(0)
                        .build()
                        .unwrap(),
                ),
            ],
            [
                StageRange::RuntimeImage(
                    AddressRange::builder()
                        .start(VirtualAddress::new(0x1000))
                        .length(16)
                        .build()
                        .unwrap(),
                ),
                StageRange::RuntimeImage(
                    AddressRange::builder()
                        .start(VirtualAddress::new(0x100f))
                        .length(1)
                        .build()
                        .unwrap(),
                ),
                StageRange::RuntimeImage(
                    AddressRange::builder()
                        .start(VirtualAddress::new(0x1010))
                        .length(1)
                        .build()
                        .unwrap(),
                ),
                StageRange::RuntimeImage(
                    AddressRange::builder()
                        .start(VirtualAddress::new(0x1001))
                        .length(0)
                        .build()
                        .unwrap(),
                ),
            ],
        ] {
            let [whole, final_byte, following, empty] = ranges;
            assert_eq!(whole.length(), 16);
            assert_eq!(whole.end_exclusive(), 0x1010);
            assert!(whole.contains(whole.start()));
            assert!(whole.contains(final_byte.start()));
            assert!(!whole.contains(following.start()));
            assert!(whole.overlaps(final_byte));
            assert!(final_byte.overlaps(whole));
            assert!(!whole.overlaps(following));
            assert!(!whole.overlaps(empty));
        }
    }

    #[test]
    fn serialization_retains_stage_and_validates_range_overflow() {
        for range in [
            StageRange::FileImage(
                AddressRange::builder()
                    .start(FileOffset::new(1024))
                    .length(16)
                    .build()
                    .unwrap(),
            ),
            StageRange::RuntimeImage(
                AddressRange::builder()
                    .start(VirtualAddress::new(4096))
                    .length(32)
                    .build()
                    .unwrap(),
            ),
        ] {
            let json = serde_json::to_string(&range).unwrap();
            assert_eq!(serde_json::from_str::<StageRange>(&json).unwrap(), range);
        }
        let overflow =
            r#"{"stage":"runtime_image","range":{"start":"18446744073709551615","length":"1"}}"#;
        assert!(serde_json::from_str::<StageRange>(overflow).is_err());
    }
}
