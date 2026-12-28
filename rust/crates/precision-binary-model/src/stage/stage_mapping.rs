use std::convert::Infallible;

use super::error::StageMappingError;
use super::image_stage::ImageStage;
use super::mapped_segment::MappedSegment;
use super::stage_address::StageAddress;
use crate::address::{FileOffset, VirtualAddress};

/// Explicit mapping between the file image and the runtime image of a binary.
///
/// Only the bytes held by a mapped segment translate; zero-filled runtime memory and
/// file bytes that are never mapped have no counterpart.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct StageMapping {
    segments: Vec<MappedSegment>,
}

impl StageMapping {
    /// Mapping made of `segments`, kept in runtime address order.
    ///
    /// # Errors
    ///
    /// [`StageMappingError::OverlappingFileRanges`] or
    /// [`StageMappingError::OverlappingRuntimeRanges`] when two segments share a byte.
    pub fn new(mut segments: Vec<MappedSegment>) -> Result<Self, StageMappingError> {
        segments.sort_by_key(|segment| segment.file().start());
        for pair in segments.windows(2) {
            let [first, second] = pair else { continue };
            if first.file().overlaps(&second.file()) {
                return Err(StageMappingError::OverlappingFileRanges {
                    first: first.file(),
                    second: second.file(),
                });
            }
        }
        segments.sort_by_key(|segment| segment.runtime().start());
        for pair in segments.windows(2) {
            let [first, second] = pair else { continue };
            if first.runtime().overlaps(&second.runtime()) {
                return Err(StageMappingError::OverlappingRuntimeRanges {
                    first: first.runtime(),
                    second: second.runtime(),
                });
            }
        }
        Ok(Self { segments })
    }

    /// Segments in runtime address order.
    #[must_use]
    pub fn segments(&self) -> &[MappedSegment] {
        &self.segments
    }

    /// Runtime address of the byte at `offset` in the file image.
    ///
    /// # Errors
    ///
    /// [`StageMappingError::FileOffsetOutsideMappedRanges`] when no segment holds the offset.
    pub fn file_offset_to_runtime_address(
        &self,
        offset: FileOffset,
    ) -> Result<VirtualAddress, StageMappingError> {
        self.file_offset_to_runtime_address_checked(offset, || Ok::<_, Infallible>(()))
            .unwrap_or_else(|never| match never {})
            .ok_or(StageMappingError::FileOffsetOutsideMappedRanges { offset })
    }

    /// Translates a file offset, checking the caller's admission before each segment.
    ///
    /// An unmapped offset returns `None`.
    ///
    /// # Errors
    ///
    /// Returns the first checkpoint refusal.
    pub fn file_offset_to_runtime_address_checked<E>(
        &self,
        offset: FileOffset,
        mut checkpoint: impl FnMut() -> Result<(), E>,
    ) -> Result<Option<VirtualAddress>, E> {
        for segment in &self.segments {
            checkpoint()?;
            if let Some(address) = segment.file_offset_to_runtime_address(offset) {
                return Ok(Some(address));
            }
        }
        Ok(None)
    }

    /// File offset of the byte at `address` in the runtime image.
    ///
    /// # Errors
    ///
    /// [`StageMappingError::RuntimeAddressOutsideMappedRanges`] when no segment holds the address.
    pub fn runtime_address_to_file_offset(
        &self,
        address: VirtualAddress,
    ) -> Result<FileOffset, StageMappingError> {
        self.runtime_address_to_file_offset_checked(address, || Ok::<_, Infallible>(()))
            .unwrap_or_else(|never| match never {})
            .ok_or(StageMappingError::RuntimeAddressOutsideMappedRanges { address })
    }

    /// Translates a runtime address, checking the caller's admission before each segment.
    ///
    /// An unmapped address returns `None`.
    ///
    /// # Errors
    ///
    /// Returns the first checkpoint refusal.
    pub fn runtime_address_to_file_offset_checked<E>(
        &self,
        address: VirtualAddress,
        mut checkpoint: impl FnMut() -> Result<(), E>,
    ) -> Result<Option<FileOffset>, E> {
        for segment in &self.segments {
            checkpoint()?;
            if let Some(offset) = segment.runtime_address_to_file_offset(address) {
                return Ok(Some(offset));
            }
        }
        Ok(None)
    }

    /// Address of the same byte in the `target` stage; an address already in `target` is returned as is.
    ///
    /// # Errors
    ///
    /// The error of the underlying lookup when a stage change finds no segment.
    pub fn translate(
        &self,
        address: StageAddress,
        target: ImageStage,
    ) -> Result<StageAddress, StageMappingError> {
        match (address, target) {
            (StageAddress::FileImage(_), ImageStage::FileImage)
            | (StageAddress::RuntimeImage(_), ImageStage::RuntimeImage) => Ok(address),
            (StageAddress::FileImage(offset), ImageStage::RuntimeImage) => self
                .file_offset_to_runtime_address(offset)
                .map(StageAddress::RuntimeImage),
            (StageAddress::RuntimeImage(runtime_address), ImageStage::FileImage) => self
                .runtime_address_to_file_offset(runtime_address)
                .map(StageAddress::FileImage),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{ImageStage, MappedSegment, StageAddress, StageMapping, StageMappingError};
    use crate::address::{AddressRange, FileOffset, VirtualAddress};

    const HEADERS_FILE_START: u64 = 0;
    const HEADERS_RUNTIME_START: u64 = 0x40_0000;
    const HEADERS_LENGTH: u64 = 0x400;
    const TEXT_FILE_START: u64 = 0x400;
    const TEXT_RUNTIME_START: u64 = 0x40_1000;
    const TEXT_LENGTH: u64 = 0x2000;
    const DATA_FILE_START: u64 = 0x2400;
    const DATA_RUNTIME_START: u64 = 0x40_4000;
    const DATA_RAW_LENGTH: u64 = 0x200;

    fn segment(file_start: u64, runtime_start: u64, length: u64) -> MappedSegment {
        MappedSegment::builder()
            .file(
                AddressRange::builder()
                    .start(FileOffset::new(file_start))
                    .length(length)
                    .build()
                    .unwrap(),
            )
            .runtime(
                AddressRange::builder()
                    .start(VirtualAddress::new(runtime_start))
                    .length(length)
                    .build()
                    .unwrap(),
            )
            .build()
            .unwrap()
    }

    fn image_like_mapping() -> StageMapping {
        StageMapping::new(vec![
            segment(HEADERS_FILE_START, HEADERS_RUNTIME_START, HEADERS_LENGTH),
            segment(TEXT_FILE_START, TEXT_RUNTIME_START, TEXT_LENGTH),
            segment(DATA_FILE_START, DATA_RUNTIME_START, DATA_RAW_LENGTH),
        ])
        .unwrap()
    }

    #[test]
    fn a_file_offset_translates_to_the_runtime_address_of_the_same_byte() {
        let mapping = image_like_mapping();
        assert_eq!(
            mapping.file_offset_to_runtime_address(FileOffset::new(TEXT_FILE_START + 0x10)),
            Ok(VirtualAddress::new(TEXT_RUNTIME_START + 0x10))
        );
    }

    #[test]
    fn a_runtime_address_translates_to_the_file_offset_of_the_same_byte() {
        let mapping = image_like_mapping();
        assert_eq!(
            mapping.runtime_address_to_file_offset(VirtualAddress::new(DATA_RUNTIME_START + 0x1ff)),
            Ok(FileOffset::new(DATA_FILE_START + 0x1ff))
        );
    }

    #[test]
    fn checked_translation_stops_before_inspecting_the_next_segment() {
        let mapping = image_like_mapping();
        let refuse_after_headers = || {
            let mut checkpoints = 0;
            move || {
                checkpoints += 1;
                if checkpoints > 1 {
                    Err("stopped")
                } else {
                    Ok(())
                }
            }
        };
        assert_eq!(
            mapping.file_offset_to_runtime_address_checked(
                FileOffset::new(TEXT_FILE_START),
                refuse_after_headers(),
            ),
            Err("stopped")
        );
        assert_eq!(
            mapping.runtime_address_to_file_offset_checked(
                VirtualAddress::new(TEXT_RUNTIME_START),
                refuse_after_headers(),
            ),
            Err("stopped")
        );
    }

    #[test]
    fn a_runtime_address_in_the_zero_filled_tail_of_a_section_has_no_file_offset() {
        let mapping = image_like_mapping();
        let tail = VirtualAddress::new(DATA_RUNTIME_START + DATA_RAW_LENGTH);
        assert_eq!(
            mapping.runtime_address_to_file_offset(tail),
            Err(StageMappingError::RuntimeAddressOutsideMappedRanges { address: tail })
        );
    }

    #[test]
    fn a_file_offset_beyond_every_segment_has_no_runtime_address() {
        let mapping = image_like_mapping();
        let overlay = FileOffset::new(DATA_FILE_START + DATA_RAW_LENGTH);
        assert_eq!(
            mapping.file_offset_to_runtime_address(overlay),
            Err(StageMappingError::FileOffsetOutsideMappedRanges { offset: overlay })
        );
    }

    #[test]
    fn a_runtime_address_in_the_gap_between_segments_has_no_file_offset() {
        let mapping = image_like_mapping();
        let gap = VirtualAddress::new(HEADERS_RUNTIME_START + HEADERS_LENGTH);
        assert!(mapping.runtime_address_to_file_offset(gap).is_err());
    }

    #[test]
    fn translating_into_the_stage_an_address_already_has_returns_it_unchanged() {
        let mapping = image_like_mapping();
        let outside = StageAddress::FileImage(FileOffset::new(u64::MAX));
        assert_eq!(
            mapping.translate(outside, ImageStage::FileImage),
            Ok(outside)
        );
    }

    #[test]
    fn translating_changes_the_stage_of_a_mapped_address() {
        let mapping = image_like_mapping();
        let translated = mapping.translate(
            StageAddress::FileImage(FileOffset::new(TEXT_FILE_START)),
            ImageStage::RuntimeImage,
        );
        assert_eq!(
            translated,
            Ok(StageAddress::RuntimeImage(VirtualAddress::new(
                TEXT_RUNTIME_START
            )))
        );
    }

    #[test]
    fn translating_an_unmapped_address_into_another_stage_is_refused() {
        let mapping = image_like_mapping();
        let unmapped = FileOffset::new(DATA_FILE_START + DATA_RAW_LENGTH);
        assert_eq!(
            mapping.translate(StageAddress::FileImage(unmapped), ImageStage::RuntimeImage),
            Err(StageMappingError::FileOffsetOutsideMappedRanges { offset: unmapped })
        );
    }

    #[test]
    fn segments_overlapping_in_the_file_image_are_refused() {
        let first = segment(0x400, 0x40_1000, 0x200);
        let second = segment(0x500, 0x40_3000, 0x200);
        assert_eq!(
            StageMapping::new(vec![second, first]),
            Err(StageMappingError::OverlappingFileRanges {
                first: first.file(),
                second: second.file(),
            })
        );
    }

    #[test]
    fn segments_overlapping_in_the_runtime_image_are_refused() {
        let first = segment(0x400, 0x40_1000, 0x200);
        let second = segment(0x800, 0x40_1100, 0x200);
        assert_eq!(
            StageMapping::new(vec![second, first]),
            Err(StageMappingError::OverlappingRuntimeRanges {
                first: first.runtime(),
                second: second.runtime(),
            })
        );
    }

    #[test]
    fn segments_are_reported_in_runtime_address_order() {
        let mapping = StageMapping::new(vec![
            segment(0x800, 0x40_3000, 0x100),
            segment(0x400, 0x40_1000, 0x100),
        ])
        .unwrap();
        let runtime_starts: Vec<_> = mapping
            .segments()
            .iter()
            .map(|segment| segment.runtime().start())
            .collect();
        assert_eq!(
            runtime_starts,
            vec![
                VirtualAddress::new(0x40_1000),
                VirtualAddress::new(0x40_3000)
            ]
        );
    }

    fn arbitrary_mapping() -> impl Strategy<Value = StageMapping> {
        const MAX_SEGMENTS: usize = 8;
        const MAX_STEP: u64 = 0x1000;
        prop::collection::vec((0..MAX_STEP, 0..MAX_STEP, 1..MAX_STEP), 1..=MAX_SEGMENTS).prop_map(
            |steps| {
                let (mut file_cursor, mut runtime_cursor) = (0_u64, 0x40_0000_u64);
                let mut segments = Vec::new();
                for (file_gap, runtime_gap, length) in steps {
                    file_cursor += file_gap;
                    runtime_cursor += runtime_gap;
                    segments.push(segment(file_cursor, runtime_cursor, length));
                    file_cursor += length;
                    runtime_cursor += length;
                }
                StageMapping::new(segments).unwrap()
            },
        )
    }

    proptest! {
        #[test]
        fn translating_to_the_other_stage_and_back_returns_the_original_byte(
            mapping in arbitrary_mapping(),
            segment_seed in any::<usize>(),
            byte_seed in any::<u64>(),
        ) {
            let segments = mapping.segments();
            let chosen = segments.get(segment_seed % segments.len()).unwrap();
            let offset = chosen.file().position_at(byte_seed % chosen.file().length()).unwrap();
            let runtime = mapping.file_offset_to_runtime_address(offset).unwrap();
            prop_assert_eq!(mapping.runtime_address_to_file_offset(runtime), Ok(offset));
        }
    }
}
