use super::error::StageMappingError;
use crate::address::{AddressRange, FileOffset, VirtualAddress};

/// Bytes present in both images: a non-empty file range and the runtime range holding the same bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
pub struct MappedSegment {
    file: AddressRange<FileOffset>,
    runtime: AddressRange<VirtualAddress>,
}

#[bon::bon]
impl MappedSegment {
    /// Segment mapping `file` onto `runtime`, byte for byte.
    ///
    /// # Errors
    ///
    /// [`StageMappingError::EmptySegment`] when the ranges are empty,
    /// [`StageMappingError::SegmentLengthMismatch`] when they differ in length.
    #[builder(finish_fn = build)]
    pub fn new(
        file: AddressRange<FileOffset>,
        runtime: AddressRange<VirtualAddress>,
    ) -> Result<Self, StageMappingError> {
        if file.length() != runtime.length() {
            return Err(StageMappingError::SegmentLengthMismatch {
                file_length: file.length(),
                runtime_length: runtime.length(),
            });
        }
        if file.length() == 0 {
            return Err(StageMappingError::EmptySegment);
        }
        Ok(Self { file, runtime })
    }

    /// Range in the file image.
    #[must_use]
    pub const fn file(&self) -> AddressRange<FileOffset> {
        self.file
    }

    /// Range in the runtime image.
    #[must_use]
    pub const fn runtime(&self) -> AddressRange<VirtualAddress> {
        self.runtime
    }

    /// Runtime address of a byte in this segment.
    #[must_use]
    pub fn file_offset_to_runtime_address(&self, offset: FileOffset) -> Option<VirtualAddress> {
        self.runtime.position_at(self.file.offset_of(offset)?)
    }

    /// File offset of a byte in this segment.
    #[must_use]
    pub fn runtime_address_to_file_offset(&self, address: VirtualAddress) -> Option<FileOffset> {
        self.file.position_at(self.runtime.offset_of(address)?)
    }
}

#[cfg(test)]
mod tests {
    use super::{MappedSegment, StageMappingError};
    use crate::address::{AddressRange, FileOffset, VirtualAddress};

    fn file_range(start: u64, length: u64) -> AddressRange<FileOffset> {
        AddressRange::builder()
            .start(FileOffset::new(start))
            .length(length)
            .build()
            .unwrap()
    }

    fn runtime_range(start: u64, length: u64) -> AddressRange<VirtualAddress> {
        AddressRange::builder()
            .start(VirtualAddress::new(start))
            .length(length)
            .build()
            .unwrap()
    }

    #[test]
    fn ranges_of_equal_non_zero_length_make_a_segment() {
        assert!(
            MappedSegment::builder()
                .file(file_range(0x400, 0x200))
                .runtime(runtime_range(0x40_1000, 0x200))
                .build()
                .is_ok()
        );
    }

    #[test]
    fn ranges_of_different_lengths_are_refused_with_both_lengths() {
        assert_eq!(
            MappedSegment::builder()
                .file(file_range(0x400, 0x200))
                .runtime(runtime_range(0x40_1000, 0x300))
                .build(),
            Err(StageMappingError::SegmentLengthMismatch {
                file_length: 0x200,
                runtime_length: 0x300
            })
        );
    }

    #[test]
    fn empty_ranges_are_refused() {
        assert_eq!(
            MappedSegment::builder()
                .file(file_range(0x400, 0))
                .runtime(runtime_range(0x40_1000, 0))
                .build(),
            Err(StageMappingError::EmptySegment)
        );
    }
}
