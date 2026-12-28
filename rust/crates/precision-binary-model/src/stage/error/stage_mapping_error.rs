use precision_wire_model_derive::{WireModel, WireSource};
use thiserror::Error;

use crate::address::{AddressRange, FileOffset, VirtualAddress};

/// Failure building a stage mapping or translating an address through one.
///
/// Value capability only: the mixed external shape never gains object capability.
///
/// ```compile_fail,E0277
/// fn requires_object<T: precision_wire_model::WireObject>(_: &T) {}
/// requires_object(&precision_binary_model::StageMappingError::EmptySegment);
/// ```
///
/// Internal newtype flattening through this enum needs object capability and is refused.
///
/// ```compile_fail,E0277
/// #[derive(serde::Serialize, precision_wire_model_derive::WireModel)]
/// #[serde(tag = "kind")]
/// #[wire(view = FlattenedStageView)]
/// enum Flattened {
///     Mapping(precision_binary_model::StageMappingError),
/// }
/// ```
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Error,
    serde::Serialize,
    serde::Deserialize,
    WireModel,
    WireSource,
)]
#[wire(view = StageMappingErrorView)]
#[wire_source(error = StageMappingSourceError, constructed, buffered_error = StageMappingBufferedSourceError)]
pub enum StageMappingError {
    /// A mapped segment covers no byte.
    #[error("a mapped segment must cover at least one byte")]
    EmptySegment,
    /// The two ranges of a segment cover a different number of bytes.
    #[error(
        "a mapped segment covers {file_length:#x} bytes in the file image but {runtime_length:#x} in the runtime image"
    )]
    SegmentLengthMismatch {
        /// Bytes covered in the file image.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        file_length: u64,
        /// Bytes covered in the runtime image.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        runtime_length: u64,
    },
    /// Two segments cover a common byte of the file image.
    #[error("segments overlap in the file image: {first:?} and {second:?}")]
    OverlappingFileRanges {
        /// Range of the segment that starts first.
        first: AddressRange<FileOffset>,
        /// Range of the segment that starts second.
        second: AddressRange<FileOffset>,
    },
    /// Two segments cover a common address of the runtime image.
    #[error("segments overlap in the runtime image: {first:?} and {second:?}")]
    OverlappingRuntimeRanges {
        /// Range of the segment that starts first.
        first: AddressRange<VirtualAddress>,
        /// Range of the segment that starts second.
        second: AddressRange<VirtualAddress>,
    },
    /// A file offset lies in no mapped segment.
    #[error("file offset {offset:#x} is outside the mapped ranges")]
    FileOffsetOutsideMappedRanges {
        /// Offset that has no runtime counterpart.
        offset: FileOffset,
    },
    /// A runtime address lies in no mapped segment.
    #[error("runtime address {address:#x} is outside the mapped ranges")]
    RuntimeAddressOutsideMappedRanges {
        /// Address that has no file counterpart.
        address: VirtualAddress,
    },
}
