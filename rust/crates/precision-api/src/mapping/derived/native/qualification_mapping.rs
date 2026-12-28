use super::super::super::{
    decode_failure_mapping::DecodeFailureMapping, stage_mapping::StageMapping,
};
use precision_binary_model::{StageAddress, StageMappingError};
use precision_contract::precision::analysis::v1 as wire;
use precision_contract::precision::location::v1::StagedRange;
use precision_static_analysis::NativeQualificationRefusal;

#[cfg(test)]
mod tests;

/// Original native qualification and every typed per-instruction refusal.
pub(crate) struct NativeQualificationMapping;

impl NativeQualificationMapping {
    pub(crate) fn refusal(
        refusal: &NativeQualificationRefusal,
    ) -> wire::NativeQualificationRefusal {
        use wire::native_qualification_refusal::Cause;
        let cause = match refusal {
            NativeQualificationRefusal::UnprovenRoot { address } => {
                Cause::UnprovenRoot(address.get())
            }
            NativeQualificationRefusal::Decode { address, source } => {
                Cause::Decode(Box::new(wire::NativeDecodeRefusal {
                    address: address.get(),
                    source: DecodeFailureMapping::of(*source).into(),
                    ..Default::default()
                }))
            }
            NativeQualificationRefusal::Mapping { address, source } => {
                Cause::Mapping(Box::new(wire::NativeMappingRefusal {
                    address: address.get(),
                    source: Self::mapping_failure(*source).into(),
                    ..Default::default()
                }))
            }
            NativeQualificationRefusal::InvalidLength {
                address,
                length,
                available,
            } => Cause::InvalidLength(Box::new(wire::NativeInvalidLength {
                address: address.get(),
                length: u32::from(*length),
                available: *available as u64,
                ..Default::default()
            })),
            NativeQualificationRefusal::AddressOverflow { address, length } => {
                Cause::AddressOverflow(Box::new(wire::NativeAddressOverflow {
                    address: address.get(),
                    length: u32::from(*length),
                    ..Default::default()
                }))
            }
            NativeQualificationRefusal::PresentationOnly { address } => {
                Cause::PresentationOnly(address.get())
            }
            NativeQualificationRefusal::Immediate { address, target } => {
                Cause::Immediate(Box::new(wire::NativeImmediateRefusal {
                    address: address.get(),
                    target: target.get(),
                    ..Default::default()
                }))
            }
            NativeQualificationRefusal::NotExecutable { address } => {
                Cause::NotExecutable(address.get())
            }
            NativeQualificationRefusal::Noncontiguous {
                address,
                first,
                last,
                length,
            } => Cause::Noncontiguous(Box::new(wire::NativeNoncontiguousRefusal {
                address: address.get(),
                first: first.get(),
                last: last.get(),
                length: u32::from(*length),
                ..Default::default()
            })),
            NativeQualificationRefusal::BackingUnavailable {
                address,
                file_offset,
                length,
            } => {
                Cause::BackingUnavailable(Box::new(Self::backing(*address, *file_offset, *length)))
            }
            NativeQualificationRefusal::BackingMismatch {
                address,
                file_offset,
                length,
            } => Cause::BackingMismatch(Box::new(Self::backing(*address, *file_offset, *length))),
        };
        wire::NativeQualificationRefusal {
            cause: Some(cause),
            ..Default::default()
        }
    }

    fn backing(
        address: precision_binary_model::VirtualAddress,
        file_offset: precision_binary_model::FileOffset,
        length: u8,
    ) -> wire::NativeBackingRefusal {
        wire::NativeBackingRefusal {
            address: address.get(),
            file_offset: file_offset.get(),
            length: u32::from(length),
            ..Default::default()
        }
    }

    fn mapping_failure(source: StageMappingError) -> wire::NativeMappingFailure {
        use wire::native_mapping_failure::Cause;
        let cause = match source {
            StageMappingError::EmptySegment => Cause::EmptySegment(true),
            StageMappingError::SegmentLengthMismatch {
                file_length,
                runtime_length,
            } => Cause::SegmentLengthMismatch(Box::new(wire::NativeSegmentLengthMismatch {
                file_length,
                runtime_length,
                ..Default::default()
            })),
            StageMappingError::OverlappingFileRanges { first, second } => {
                Cause::OverlappingFileRanges(Box::new(wire::NativeOverlappingRanges {
                    first: Self::range(StageAddress::FileImage(first.start()), first.length())
                        .into(),
                    second: Self::range(StageAddress::FileImage(second.start()), second.length())
                        .into(),
                    ..Default::default()
                }))
            }
            StageMappingError::OverlappingRuntimeRanges { first, second } => {
                Cause::OverlappingRuntimeRanges(Box::new(wire::NativeOverlappingRanges {
                    first: Self::range(StageAddress::RuntimeImage(first.start()), first.length())
                        .into(),
                    second: Self::range(
                        StageAddress::RuntimeImage(second.start()),
                        second.length(),
                    )
                    .into(),
                    ..Default::default()
                }))
            }
            StageMappingError::FileOffsetOutsideMappedRanges { offset } => {
                Cause::FileOffsetOutsideMappedRanges(offset.get())
            }
            StageMappingError::RuntimeAddressOutsideMappedRanges { address } => {
                Cause::RuntimeAddressOutsideMappedRanges(address.get())
            }
        };
        wire::NativeMappingFailure {
            cause: Some(cause),
            ..Default::default()
        }
    }

    fn range(start: StageAddress, length: u64) -> StagedRange {
        StagedRange {
            start: StageMapping::address(start).into(),
            length,
            ..Default::default()
        }
    }
}
